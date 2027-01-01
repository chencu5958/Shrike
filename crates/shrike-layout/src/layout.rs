//! Taffy-backed layout: JSON in, JSON out.
//!
//! Request: `{"w": px, "h": px, "n": [node, ...]}` where a node is
//! - `{"s": style, "c": [child index, ...]}` - a box, or
//! - `{"s": style, "t": "text", "fs": px, "fw": weight, "lh": px}` - a text leaf
//!   (optional: `"ls"` letter spacing in px, `"nw": true` one unwrapped line)
//!
//! Children come after their parent in the flat list. `s` holds the resolved
//! CSS values in camelCase (`flexDirection`, `justifyContent`, `margin:
//! [top, right, bottom, left]`, lengths as px numbers or `"50%"` strings).
//!
//! Response: `{"b": [[x, y, w, h], ...], "t": [null | [[line, width], ...], ...]}`
//! - `b` is indexed like `n` (x/y are absolute, in the root's space) and `t`
//! holds the wrapped lines of every text leaf at its final width.

use crate::font;
use shrike_common::json::{self, Json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use taffy::prelude::*;

/// A text leaf: what to lay out and how to measure it.
#[derive(Clone, Debug)]
pub struct Text {
    pub text: String,
    pub size: f32,
    pub weight: i32,
    pub line_height: f32,
    /// Extra advance after every character, in px (CSS `letter-spacing`).
    pub letter_spacing: f32,
    /// One line that never wraps (CSS `white-space: nowrap`): the box may be
    /// narrower than the text and the text is cut at draw time.
    pub nowrap: bool,
}

impl Text {
    /// Pixels `s` takes in this leaf's face.
    pub fn width(&self, s: &str) -> f32 {
        let style = font::Style::from_weight(self.weight);
        let mut w: f32 = s.chars().map(|c| font::advance(style, c as u32, self.size)).sum();
        if self.letter_spacing != 0.0 {
            w += self.letter_spacing * s.chars().count() as f32;
        }
        w
    }

    /// Greedy word wrap: break at spaces, split a word that is wider than the
    /// line by characters. `None` = one line per paragraph.
    ///
    /// Memoized per (text, size, weight, width): a layout pass asks for the
    /// same lines several times (every measure pass and again for the result),
    /// and a rebuild where only a few texts changed reuses the rest.
    pub fn wrap(&self, max_w: Option<f32>) -> Arc<Vec<(String, f32)>> {
        let max = max_w
            .filter(|w| w.is_finite() && *w > 0.0)
            .map(f32::to_bits)
            .unwrap_or(u32::MAX);
        let key = (
            self.text.clone(),
            self.size.to_bits(),
            self.weight,
            max,
            self.letter_spacing.to_bits(),
            self.nowrap,
        );
        if let Ok(map) = wrap_cache().lock() {
            if let Some(lines) = map.get(&key) {
                return lines.clone();
            }
        }
        let lines = Arc::new(self.wrap_uncached(max_w));
        if let Ok(mut map) = wrap_cache().lock() {
            if map.len() >= 4096 {
                map.clear();
            }
            map.insert(key, lines.clone());
        }
        lines
    }

    fn wrap_uncached(&self, max_w: Option<f32>) -> Vec<(String, f32)> {
        if self.nowrap {
            // One line whatever the width: the caller's box cuts it.
            return vec![(self.text.clone(), self.width(&self.text))];
        }
        let max = max_w.filter(|w| w.is_finite() && *w > 0.0);
        let space_w = self.width(" ");
        let mut lines: Vec<(String, f32)> = Vec::new();
        for paragraph in self.text.split('\n') {
            if paragraph.is_empty() {
                lines.push((String::new(), 0.0));
                continue;
            }
            let mut line = String::new();
            let mut line_w = 0.0f32;
            for word in paragraph.split(' ') {
                if word.is_empty() {
                    continue;
                }
                let word_w = self.width(word);
                let gap = if line.is_empty() { 0.0 } else { space_w };
                match max {
                    Some(max) if line_w + gap + word_w <= max => {
                        if gap > 0.0 {
                            line.push(' ');
                            line_w += gap;
                        }
                        line.push_str(word);
                        line_w += word_w;
                    }
                    Some(max) => {
                        if !line.is_empty() {
                            lines.push((std::mem::take(&mut line), line_w));
                            line_w = 0.0;
                        }
                        if word_w <= max {
                            line.push_str(word);
                            line_w = word_w;
                            continue;
                        }
                        // Wider than the line even on its own: break by characters.
                        for ch in word.chars() {
                            let mut buf = [0u8; 4];
                            let cw = self.width(ch.encode_utf8(&mut buf));
                            if !line.is_empty() && line_w + cw > max {
                                lines.push((std::mem::take(&mut line), line_w));
                                line_w = 0.0;
                            }
                            line.push(ch);
                            line_w += cw;
                        }
                    }
                    None => {
                        if gap > 0.0 {
                            line.push(' ');
                            line_w += gap;
                        }
                        line.push_str(word);
                        line_w += word_w;
                    }
                }
            }
            if !line.is_empty() {
                lines.push((line, line_w));
            }
        }
        if lines.is_empty() {
            lines.push((String::new(), 0.0));
        }
        lines
    }
}

type WrapKey = (String, u32, i32, u32, u32, bool);

fn wrap_cache() -> &'static Mutex<HashMap<WrapKey, Arc<Vec<(String, f32)>>>> {
    static CACHE: OnceLock<Mutex<HashMap<WrapKey, Arc<Vec<(String, f32)>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lay out one tree. Never panics: errors come back as `{"error": "..."}`.
pub fn layout(request: &str) -> String {
    match run(request) {
        Ok(s) => s,
        Err(e) => format!("{{\"error\":{}}}", quote(&e)),
    }
}

/// Width of `text` at `size` in the given UI weight (0 regular, 1 semibold,
/// 2 bold) - for callers that only need a measurement.
pub fn measure(text: &str, size: f32, weight: i32) -> f32 {
    Text {
        text: text.to_string(),
        size,
        weight,
        line_height: size * 1.3,
        letter_spacing: 0.0,
        nowrap: false,
    }
    .width(text)
}

fn run(request: &str) -> Result<String, String> {
    let root = json::parse(request)?;
    let w = num(root.get("w")).unwrap_or(0.0) as f32;
    let h = num(root.get("h")).unwrap_or(0.0) as f32;
    let nodes = match root.get("n") {
        Some(Json::Array(a)) => a,
        _ => return Err("missing \"n\"".into()),
    };
    if nodes.is_empty() {
        return Ok("{\"b\":[],\"t\":[]}".into());
    }

    let mut tree: TaffyTree<Text> = TaffyTree::new();
    // Exact (unrounded) boxes: the wrapped lines are computed at the final
    // width, and a rounded-down width would break a word that fit exactly.
    tree.disable_rounding();
    let mut ids: Vec<Option<NodeId>> = vec![None; nodes.len()];
    let mut texts: Vec<Option<Text>> = vec![None; nodes.len()];
    let mut parents: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate().rev() {
        let mut style = style_of(node.get("s"));
        if i == 0 {
            // The root is the screen: always the available size (border box).
            style.box_sizing = BoxSizing::BorderBox;
            style.size = Size {
                width: length(w),
                height: length(h),
            };
        }
        if let Some(t) = node.get("t").and_then(|v| v.as_str()) {
            let size = num(node.get("fs")).unwrap_or(14.0) as f32;
            let lh = num(node.get("lh")).unwrap_or(0.0) as f32;
            let text = Text {
                text: t.to_string(),
                size,
                weight: num(node.get("fw")).unwrap_or(0.0) as i32,
                line_height: if lh > 0.0 { lh } else { size * 1.3 },
                letter_spacing: num(node.get("ls")).unwrap_or(0.0) as f32,
                nowrap: matches!(node.get("nw"), Some(Json::Bool(true))),
            };
            let id = tree
                .new_leaf_with_context(style, text.clone())
                .map_err(|e| e.to_string())?;
            ids[i] = Some(id);
            texts[i] = Some(text);
        } else {
            let mut kids = Vec::new();
            if let Some(Json::Array(children)) = node.get("c") {
                for ci in children {
                    let ci = ci.as_f64().map(|v| v as usize).unwrap_or(usize::MAX);
                    if let Some(Some(id)) = ids.get(ci) {
                        kids.push(*id);
                        parents[ci] = Some(i);
                    }
                }
            }
            let id = tree
                .new_with_children(style, &kids)
                .map_err(|e| e.to_string())?;
            ids[i] = Some(id);
        }
    }
    let root_id = ids[0].ok_or("no root node")?;
    tree.compute_layout_with_measure(
        root_id,
        Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        },
        |known, available, _node, ctx, _style| {
            let Some(t) = ctx else { return Size::ZERO };
            if t.nowrap {
                // One line, as wide as the text but never wider than the
                // room there is: the box cuts it at draw time.
                let full = t.width(&t.text);
                let room = match available.width {
                    AvailableSpace::Definite(v) => v,
                    _ => full,
                };
                return Size {
                    width: known.width.unwrap_or(full.min(room).max(0.0)),
                    height: t.line_height,
                };
            }
            let max_w = match known.width {
                Some(v) => Some(v),
                None => match available.width {
                    AvailableSpace::Definite(v) => Some(v),
                    AvailableSpace::MinContent => Some(1.0),
                    AvailableSpace::MaxContent => None,
                },
            };
            let lines = t.wrap(max_w);
            let width = known
                .width
                .unwrap_or_else(|| lines.iter().map(|l| l.1).fold(0.0f32, f32::max));
            Size {
                width,
                height: lines.len() as f32 * t.line_height,
            }
        },
    )
    .map_err(|e| e.to_string())?;

    let mut out = String::from("{\"b\":[");
    let mut lines_out = String::from("],\"t\":[");
    for (i, id) in ids.iter().enumerate() {
        let Some(id) = id else { continue };
        let lay = tree.layout(*id).map_err(|e| e.to_string())?;
        let (mut x, mut y) = (lay.location.x, lay.location.y);
        let mut cur = parents[i];
        while let Some(p) = cur {
            if let Some(Some(pid)) = ids.get(p) {
                let pl = tree.layout(*pid).map_err(|e| e.to_string())?;
                x += pl.location.x;
                y += pl.location.y;
            }
            cur = parents.get(p).copied().flatten();
        }
        if i > 0 {
            out.push(',');
            lines_out.push(',');
        }
        out.push_str(&format!(
            "[{:.2},{:.2},{:.2},{:.2}]",
            x, y, lay.size.width, lay.size.height
        ));
        match &texts[i] {
            Some(t) => {
                lines_out.push('[');
                for (k, (line, width)) in t.wrap(Some(lay.size.width)).iter().enumerate() {
                    if k > 0 {
                        lines_out.push(',');
                    }
                    lines_out.push_str(&format!("[{},{:.2}]", quote(line), width));
                }
                lines_out.push(']');
            }
            None => lines_out.push_str("null"),
        }
    }
    out.push_str(&lines_out);
    out.push_str("]}");
    Ok(out)
}

// ---------------------------------------------------------------------------
// CSS value -> Taffy style
// ---------------------------------------------------------------------------

fn style_of(j: Option<&Json>) -> Style {
    let mut s = Style::default();
    // CSS default is content-box; Taffy defaults to border-box.
    s.box_sizing = BoxSizing::ContentBox;
    s.position = Position::Relative;
    let Some(j) = j else { return s };
    if let Some(v) = j.get("display").and_then(|v| v.as_str()) {
        s.display = match v {
            "flex" => Display::Flex,
            "grid" => Display::Grid,
            "none" => Display::None,
            "block" => Display::Block,
            _ => Display::Flex,
        };
    }
    if let Some(v) = j.get("boxSizing").and_then(|v| v.as_str()) {
        s.box_sizing = match v {
            "border-box" => BoxSizing::BorderBox,
            _ => BoxSizing::ContentBox,
        };
    }
    if let Some(v) = j.get("position").and_then(|v| v.as_str()) {
        s.position = match v {
            "absolute" | "fixed" => Position::Absolute,
            _ => Position::Relative,
        };
    }
    s.inset = Rect {
        top: lpa(j.get("top")),
        right: lpa(j.get("right")),
        bottom: lpa(j.get("bottom")),
        left: lpa(j.get("left")),
    };
    s.size = Size {
        width: dim(j.get("width")),
        height: dim(j.get("height")),
    };
    s.min_size = Size {
        width: dim(j.get("minWidth")),
        height: dim(j.get("minHeight")),
    };
    s.max_size = Size {
        width: dim(j.get("maxWidth")),
        height: dim(j.get("maxHeight")),
    };
    if let Some(v) = num(j.get("aspectRatio")) {
        if v > 0.0 {
            s.aspect_ratio = Some(v as f32);
        }
    }
    // CSS margin defaults to 0 (`auto` only when written).
    let margin = quad(j.get("margin"));
    s.margin = Rect {
        top: lpa_zero(margin[0]),
        right: lpa_zero(margin[1]),
        bottom: lpa_zero(margin[2]),
        left: lpa_zero(margin[3]),
    };
    let padding = quad(j.get("padding"));
    s.padding = Rect {
        top: lp(padding[0]),
        right: lp(padding[1]),
        bottom: lp(padding[2]),
        left: lp(padding[3]),
    };
    let border = quad(j.get("border"));
    s.border = Rect {
        top: lp(border[0]),
        right: lp(border[1]),
        bottom: lp(border[2]),
        left: lp(border[3]),
    };
    if let Some(v) = j.get("flexDirection").and_then(|v| v.as_str()) {
        s.flex_direction = match v {
            "column" => FlexDirection::Column,
            "row-reverse" => FlexDirection::RowReverse,
            "column-reverse" => FlexDirection::ColumnReverse,
            _ => FlexDirection::Row,
        };
    }
    if let Some(v) = j.get("flexWrap").and_then(|v| v.as_str()) {
        s.flex_wrap = match v {
            "wrap" => FlexWrap::Wrap,
            "wrap-reverse" => FlexWrap::WrapReverse,
            _ => FlexWrap::NoWrap,
        };
    }
    if let Some(v) = j.get("justifyContent").and_then(|v| v.as_str()) {
        s.justify_content = Some(match v {
            "flex-start" | "start" => JustifyContent::FlexStart,
            "flex-end" | "end" => JustifyContent::FlexEnd,
            "center" => JustifyContent::Center,
            "space-between" => JustifyContent::SpaceBetween,
            "space-around" => JustifyContent::SpaceAround,
            "space-evenly" => JustifyContent::SpaceEvenly,
            _ => JustifyContent::FlexStart,
        });
    }
    if let Some(v) = j.get("alignItems").and_then(|v| v.as_str()) {
        s.align_items = Some(align_items(v));
    }
    if let Some(v) = j.get("alignSelf").and_then(|v| v.as_str()) {
        s.align_self = match v {
            "flex-start" | "start" => Some(AlignSelf::FlexStart),
            "flex-end" | "end" => Some(AlignSelf::FlexEnd),
            "center" => Some(AlignSelf::Center),
            "stretch" => Some(AlignSelf::Stretch),
            "baseline" => Some(AlignSelf::Baseline),
            _ => None,
        };
    }
    s.gap = Size {
        width: lp(j.get("columnGap")),
        height: lp(j.get("rowGap")),
    };
    if let Some(v) = num(j.get("flexGrow")) {
        s.flex_grow = v as f32;
    }
    if let Some(v) = num(j.get("flexShrink")) {
        s.flex_shrink = v as f32;
    }
    s.flex_basis = dim(j.get("flexBasis"));
    if j.get("overflow").and_then(|v| v.as_str()) == Some("hidden") {
        s.overflow = taffy::Point {
            x: taffy::Overflow::Hidden,
            y: taffy::Overflow::Hidden,
        };
    }
    s
}

fn align_items(v: &str) -> AlignItems {
    match v {
        "flex-start" | "start" => AlignItems::FlexStart,
        "flex-end" | "end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "baseline" => AlignItems::Baseline,
        _ => AlignItems::Stretch,
    }
}

fn num(v: Option<&Json>) -> Option<f64> {
    v.and_then(|v| v.as_f64())
}

/// `[top, right, bottom, left]`; anything else = all four unset.
fn quad(v: Option<&Json>) -> [Option<&Json>; 4] {
    match v {
        Some(Json::Array(a)) if a.len() >= 4 => [Some(&a[0]), Some(&a[1]), Some(&a[2]), Some(&a[3])],
        _ => [None, None, None, None],
    }
}

/// Inset / `auto` default (top/right/bottom/left).
fn lpa(v: Option<&Json>) -> LengthPercentageAuto {
    match v {
        Some(Json::Number(n)) => length(*n as f32),
        Some(Json::Str(s)) if s == "auto" => auto(),
        Some(Json::Str(s)) => percent(pct(s)),
        _ => auto(),
    }
}

/// Margin default: 0 unless written.
fn lpa_zero(v: Option<&Json>) -> LengthPercentageAuto {
    match v {
        Some(Json::Number(n)) => length(*n as f32),
        Some(Json::Str(s)) if s == "auto" => auto(),
        Some(Json::Str(s)) => percent(pct(s)),
        _ => length(0.0_f32),
    }
}

fn lp(v: Option<&Json>) -> LengthPercentage {
    match v {
        Some(Json::Number(n)) => length(*n as f32),
        Some(Json::Str(s)) => percent(pct(s)),
        _ => length(0.0_f32),
    }
}

fn dim(v: Option<&Json>) -> Dimension {
    match v {
        Some(Json::Number(n)) => length(*n as f32),
        Some(Json::Str(s)) if s == "auto" => auto(),
        Some(Json::Str(s)) => percent(pct(s)),
        _ => auto(),
    }
}

fn pct(s: &str) -> f32 {
    s.trim_end_matches('%').trim().parse::<f32>().unwrap_or(0.0) / 100.0
}

/// JSON string literal with the escapes a wrapped line can need.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_of(resp: &str, i: usize) -> [f64; 4] {
        let j = json::parse(resp).unwrap();
        let b = j.get("b").unwrap();
        let Json::Array(list) = b else { panic!("no boxes") };
        let Json::Array(v) = &list[i] else { panic!("no box {i}") };
        [
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
            v[3].as_f64().unwrap(),
        ]
    }

    fn lines_of(resp: &str, i: usize) -> Vec<(String, f64)> {
        let j = json::parse(resp).unwrap();
        let t = j.get("t").unwrap();
        let Json::Array(list) = t else { panic!("no lines") };
        let Json::Array(lines) = &list[i] else { panic!("node {i} is not text") };
        lines
            .iter()
            .map(|l| {
                let Json::Array(pair) = l else { panic!("bad line") };
                (
                    pair[0].as_str().unwrap().to_string(),
                    pair[1].as_f64().unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn flex_row_with_gap_and_padding_places_children() {
        let req = r#"{"w": 400, "h": 300, "n": [
            {"s": {"display": "flex", "flexDirection": "row", "padding": [10, 20, 10, 20], "columnGap": 12}, "c": [1, 2]},
            {"s": {"width": 100, "height": 40}},
            {"s": {"flexGrow": 1, "height": 40}}
        ]}"#;
        let r = layout(req);
        assert_eq!(box_of(&r, 0), [0.0, 0.0, 400.0, 300.0]);
        assert_eq!(box_of(&r, 1), [20.0, 10.0, 100.0, 40.0]);
        // 400 - 40 padding - 100 - 12 gap = 248 left for the growing child.
        assert_eq!(box_of(&r, 2), [132.0, 10.0, 248.0, 40.0]);
    }

    #[test]
    fn border_box_versus_content_box() {
        let req = r#"{"w": 400, "h": 300, "n": [
            {"s": {"display": "flex"}, "c": [1, 2]},
            {"s": {"width": 100, "height": 20, "padding": [0, 10, 0, 10], "boxSizing": "border-box"}},
            {"s": {"width": 100, "height": 20, "padding": [0, 10, 0, 10]}}
        ]}"#;
        let r = layout(req);
        assert_eq!(box_of(&r, 1), [0.0, 0.0, 100.0, 20.0]);
        assert_eq!(box_of(&r, 2), [100.0, 0.0, 120.0, 20.0]);
    }

    #[test]
    fn absolute_position_and_percent_width() {
        let req = r#"{"w": 200, "h": 100, "n": [
            {"s": {"position": "relative"}, "c": [1]},
            {"s": {"position": "absolute", "right": 10, "bottom": 5, "width": "50%", "height": 20}}
        ]}"#;
        let r = layout(req);
        assert_eq!(box_of(&r, 1), [90.0, 75.0, 100.0, 20.0]);
    }

    #[test]
    fn text_wraps_at_words_and_reports_lines() {
        let req = r#"{"w": 120, "h": 100, "n": [
            {"s": {"display": "block"}, "c": [1]},
            {"s": {}, "t": "hello world again", "fs": 20, "lh": 26}
        ]}"#;
        let r = layout(req);
        let lines = lines_of(&r, 1);
        assert!(lines.len() >= 2, "{lines:?}");
        assert_eq!(lines[0].0, "hello world");
        assert_eq!(lines[1].0, "again");
        for (_, w) in &lines {
            assert!(*w <= 120.0, "line wider than the box: {w}");
        }
        assert_eq!(box_of(&r, 1)[3], lines.len() as f64 * 26.0);
    }

    #[test]
    fn a_word_wider_than_the_box_breaks_by_characters() {
        let req = r#"{"w": 60, "h": 100, "n": [
            {"s": {}, "c": [1]},
            {"s": {}, "t": "wwwwwwwwww", "fs": 20, "lh": 20}
        ]}"#;
        let r = layout(req);
        let lines = lines_of(&r, 1);
        assert!(lines.len() > 1, "{lines:?}");
        let joined: String = lines.iter().map(|l| l.0.clone()).collect();
        assert_eq!(joined, "wwwwwwwwww");
    }

    #[test]
    fn wrapped_lines_stay_in_flow_with_flex_grow() {
        // A text leaf in a flex column stretches to the column width and wraps there.
        let req = r#"{"w": 150, "h": 100, "n": [
            {"s": {"display": "flex", "flexDirection": "column"}, "c": [1]},
            {"s": {}, "t": "one two three four", "fs": 16, "lh": 20}
        ]}"#;
        let r = layout(req);
        let lines = lines_of(&r, 1);
        let joined: String = lines.iter().map(|l| l.0.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(joined, "one two three four");
        for (_, w) in &lines {
            assert!(*w <= 150.0, "line wider than the column: {w}");
        }
        assert_eq!(box_of(&r, 1)[2], 150.0, "the leaf stretches to the column");
    }

    #[test]
    fn nowrap_keeps_one_line_and_letter_spacing_widens_it() {
        let req = r#"{"w": 150, "h": 100, "n": [
            {"s": {"display": "flex", "flexDirection": "column"}, "c": [1]},
            {"s": {}, "t": "a very long single line of words", "fs": 16, "lh": 20, "nw": true}
        ]}"#;
        let r = layout(req);
        assert_eq!(lines_of(&r, 1).len(), 1, "nowrap text stays on one line");
        let b = box_of(&r, 1);
        assert_eq!(b[2], 150.0, "clamped to the column: {b:?}");
        assert_eq!(b[3], 20.0);

        let plain = r#"{"w": 400, "h": 100, "n": [{"s": {}, "c": [1]}, {"s": {}, "t": "abcd", "fs": 20, "lh": 26}]}"#;
        let spaced = r#"{"w": 400, "h": 100, "n": [{"s": {}, "c": [1]}, {"s": {}, "t": "abcd", "fs": 20, "lh": 26, "ls": 5}]}"#;
        let a = box_of(&layout(plain), 1);
        let b = box_of(&layout(spaced), 1);
        assert!((b[2] - a[2] - 20.0).abs() < 0.05, "4 characters x 5 px: plain {a:?} spaced {b:?}");
    }

    #[test]
    fn bad_requests_come_back_as_errors() {
        assert!(layout("not json").contains("\"error\""));
        assert!(layout("{\"w\": 10, \"h\": 10}").contains("\"error\""));
    }
}
