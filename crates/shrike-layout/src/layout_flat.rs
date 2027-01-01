//! Flat layout: the same Taffy pass as `layout()` without JSON in either
//! direction. The kit sends one number list (plus the texts) and gets one
//! number list back: no `JSON.stringify`, no parse, no string building.
//!
//! Request numbers: `w, h, n`, then per node: kind (0 box, 1 text),
//! display (0 flex, 1 block, 2 grid, 3 none), position (0 relative,
//! 1 absolute), direction (0 row, 1 column, 2 row-reverse, 3
//! column-reverse), justify (0 flex-start, 1 flex-end, 2 center, 3
//! space-between, 4 space-around, 5 space-evenly), align (0 stretch,
//! 1 flex-start, 2 flex-end, 3 center, 4 baseline), overflow (0 visible,
//! 1 hidden), flexGrow, margin [4 x (kind, value)] (0 zero, 1 px, 2 %,
//! 3 auto), padding [4 x (kind, value)] (0 zero, 1 px, 2 %), ten length
//! slots (top right bottom left width height minWidth minHeight maxWidth
//! maxHeight; kind 0 unset, 1 px, 2 %), gap, flexShrink, alignSelf (0 auto,
//! 1 flex-start, 2 flex-end, 3 center, 4 baseline, 5 stretch), flexWrap
//! (0 nowrap, 1 wrap, 2 wrap-reverse), aspectRatio (0 = auto), flexBasis
//! (kind, value), rowGap, columnGap; text nodes: size, weight, line height,
//! index into `texts`, no children, letterSpacing, nowrap (0 / 1); children
//! count + indices.
//!
//! Answer: `(numbers, lines)`: `n`, `4n` box numbers, then for every text
//! node its line count and each line's width; `lines` holds the text of
//! each line in order.

use crate::layout::Text;
use taffy::prelude::*;
use taffy::TaffyTree;

struct Reader<'a> {
    nums: &'a [f64],
    i: usize,
}

impl<'a> Reader<'a> {
    fn f(&mut self) -> Result<f64, String> {
        let v = *self.nums.get(self.i).ok_or("layout: truncated request")?;
        self.i += 1;
        Ok(v)
    }
    fn u(&mut self) -> Result<usize, String> {
        Ok(self.f()?.max(0.0) as usize)
    }
    /// `(kind, value)` length: 0 unset, 1 px, 2 %.
    fn lpa(&mut self) -> Result<LengthPercentageAuto, String> {
        let k = self.f()?;
        let v = self.f()?;
        Ok(match k as i32 {
            1 => length(v as f32),
            2 => percent(v as f32),
            _ => auto(),
        })
    }
    /// `(kind, value)` length or auto (inset).
    fn lp(&mut self) -> Result<LengthPercentage, String> {
        let k = self.f()?;
        let v = self.f()?;
        Ok(match k as i32 {
            1 => length(v as f32),
            2 => percent(v as f32),
            _ => length(0.0_f32),
        })
    }
    fn dim(&mut self) -> Result<Dimension, String> {
        let k = self.f()?;
        let v = self.f()?;
        Ok(match k as i32 {
            1 => length(v as f32),
            2 => percent(v as f32),
            _ => auto(),
        })
    }
    fn quad_auto(&mut self) -> Result<[LengthPercentageAuto; 4], String> {
        let mut out = [length(0.0_f32); 4];
        for slot in out.iter_mut() {
            let k = self.f()?;
            let v = self.f()?;
            *slot = match k as i32 {
                1 => length(v as f32),
                2 => percent(v as f32),
                3 => auto(),
                _ => length(0.0_f32),
            };
        }
        Ok(out)
    }
    fn quad(&mut self) -> Result<[LengthPercentage; 4], String> {
        let mut out = [length(0.0_f32); 4];
        for slot in out.iter_mut() {
            let k = self.f()?;
            let v = self.f()?;
            *slot = match k as i32 {
                1 => length(v as f32),
                2 => percent(v as f32),
                _ => length(0.0_f32),
            };
        }
        Ok(out)
    }
}

/// Lay out a flat request. Errors are plain strings (the caller reports).
pub fn layout_flat(nums: &[f64], texts: &[String]) -> Result<(Vec<f64>, Vec<String>), String> {
    let mut r = Reader { nums, i: 0 };
    let w = r.f()? as f32;
    let h = r.f()? as f32;
    let n = r.u()?;
    if n == 0 {
        return Ok((vec![0.0], Vec::new()));
    }
    if n > 100_000 {
        return Err("layout: too many nodes".into());
    }

    let mut tree: TaffyTree<Text> = TaffyTree::new();
    // Exact boxes: lines are wrapped at the final width (a rounded-down
    // width would break a word that fit exactly).
    tree.disable_rounding();
    let mut ids: Vec<Option<NodeId>> = vec![None; n];
    let mut nodes_text: Vec<Option<Text>> = vec![None; n];
    let mut parents: Vec<Option<usize>> = vec![None; n];
    // Decode every node first (children come after their parent in the
    // list), then build the Taffy tree from the end so a parent's children
    // already exist.
    let mut styles: Vec<Style> = Vec::with_capacity(n);
    let mut texts_ctx: Vec<Option<Text>> = Vec::with_capacity(n);
    let mut kids_of: Vec<Vec<usize>> = Vec::with_capacity(n);
    for i in 0..n {
        let kind = r.f()? as i32;
        let mut style = Style::default();
        style.box_sizing = BoxSizing::BorderBox;
        style.display = match r.f()? as i32 {
            1 => Display::Block,
            2 => Display::Grid,
            3 => Display::None,
            _ => Display::Flex,
        };
        style.position = match r.f()? as i32 {
            1 => Position::Absolute,
            _ => Position::Relative,
        };
        style.flex_direction = match r.f()? as i32 {
            1 => FlexDirection::Column,
            2 => FlexDirection::RowReverse,
            3 => FlexDirection::ColumnReverse,
            _ => FlexDirection::Row,
        };
        style.justify_content = Some(match r.f()? as i32 {
            1 => JustifyContent::FlexEnd,
            2 => JustifyContent::Center,
            3 => JustifyContent::SpaceBetween,
            4 => JustifyContent::SpaceAround,
            5 => JustifyContent::SpaceEvenly,
            _ => JustifyContent::FlexStart,
        });
        style.align_items = Some(match r.f()? as i32 {
            1 => AlignItems::FlexStart,
            2 => AlignItems::FlexEnd,
            3 => AlignItems::Center,
            4 => AlignItems::Baseline,
            _ => AlignItems::Stretch,
        });
        let over = if r.f()? as i32 == 1 { taffy::Overflow::Hidden } else { taffy::Overflow::Visible };
        style.overflow = taffy::Point { x: over, y: over };
        style.flex_grow = r.f()? as f32;
        let m = r.quad_auto()?;
        style.margin = Rect { top: m[0], right: m[1], bottom: m[2], left: m[3] };
        let p = r.quad()?;
        style.padding = Rect { top: p[0], right: p[1], bottom: p[2], left: p[3] };
        style.inset = Rect { top: r.lpa()?, right: r.lpa()?, bottom: r.lpa()?, left: r.lpa()? };
        style.size = Size { width: r.dim()?, height: r.dim()? };
        style.min_size = Size { width: r.dim()?, height: r.dim()? };
        style.max_size = Size { width: r.dim()?, height: r.dim()? };
        let gap = r.f()? as f32;
        // The slots after `gap` (see the module comment). A sender that stops
        // at `gap` (nothing does any more) gets the defaults: no shrink limit
        // changes, no wrap, auto alignment, the plain gap on both axes.
        style.flex_shrink = r.f()? as f32;
        style.align_self = match r.f()? as i32 {
            1 => Some(AlignSelf::FlexStart),
            2 => Some(AlignSelf::FlexEnd),
            3 => Some(AlignSelf::Center),
            4 => Some(AlignSelf::Baseline),
            5 => Some(AlignSelf::Stretch),
            _ => None,
        };
        style.flex_wrap = match r.f()? as i32 {
            1 => FlexWrap::Wrap,
            2 => FlexWrap::WrapReverse,
            _ => FlexWrap::NoWrap,
        };
        let ratio = r.f()? as f32;
        if ratio > 0.0 {
            style.aspect_ratio = Some(ratio);
        }
        style.flex_basis = r.dim()?;
        let mut row_gap = r.f()? as f32;
        let mut col_gap = r.f()? as f32;
        if row_gap == 0.0 && col_gap == 0.0 {
            // A request from before the two gaps were separate.
            row_gap = gap;
            col_gap = gap;
        }
        style.gap = Size { width: length(col_gap), height: length(row_gap) };
        if i == 0 {
            // The root is the screen: always the available size.
            style.size = Size { width: length(w), height: length(h) };
        }
        styles.push(style);
        if kind == 1 {
            let size = r.f()? as f32;
            let weight = r.f()? as i32;
            let lh = r.f()? as f32;
            let ti = r.u()?;
            let _kids = r.u()?;
            let letter_spacing = r.f()? as f32;
            let nowrap = r.u()? != 0;
            texts_ctx.push(Some(Text {
                text: texts.get(ti).cloned().unwrap_or_default(),
                size,
                weight,
                line_height: if lh > 0.0 { lh } else { size * 1.3 },
                letter_spacing,
                nowrap,
            }));
            kids_of.push(Vec::new());
        } else {
            let k = r.u()?;
            let mut kids = Vec::with_capacity(k);
            for _ in 0..k {
                kids.push(r.u()?);
            }
            texts_ctx.push(None);
            kids_of.push(kids);
        }
    }
    for i in (0..n).rev() {
        let style = styles[i].clone();
        let id = match texts_ctx[i].take() {
            Some(text) => {
                nodes_text[i] = Some(text.clone());
                tree.new_leaf_with_context(style, text)
                    .map_err(|e| e.to_string())?
            }
            None => {
                let mut kids = Vec::new();
                for &ci in &kids_of[i] {
                    if let Some(Some(id)) = ids.get(ci) {
                        kids.push(*id);
                        parents[ci] = Some(i);
                    }
                }
                tree.new_with_children(style, &kids)
                    .map_err(|e| e.to_string())?
            }
        };
        ids[i] = Some(id);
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
                // One line: as wide as the text, never wider than the room.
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
            Size { width, height: lines.len() as f32 * t.line_height }
        },
    )
    .map_err(|e| e.to_string())?;

    let mut out: Vec<f64> = Vec::with_capacity(1 + 4 * n + n);
    let mut lines_out: Vec<String> = Vec::new();
    out.push(n as f64);
    for i in 0..n {
        let Some(id) = ids[i] else {
            out.extend_from_slice(&[0.0, 0.0, 0.0, 0.0]);
            continue;
        };
        let lay = tree.layout(id).map_err(|e| e.to_string())?;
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
        out.extend_from_slice(&[
            x as f64,
            y as f64,
            lay.size.width as f64,
            lay.size.height as f64,
        ]);
    }
    for i in 0..n {
        let Some(t) = &nodes_text[i] else { continue };
        let Some(id) = ids[i] else { continue };
        let lay = tree.layout(id).map_err(|e| e.to_string())?;
        let wrapped = t.wrap(Some(lay.size.width));
        out.push(wrapped.len() as f64);
        for (line, width) in wrapped.iter() {
            lines_out.push(line.clone());
            out.push(*width as f64);
        }
    }
    Ok((out, lines_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_nums(out: &mut Vec<f64>, kind: f64, flex: f64, dir: f64, pad: f64, gap: f64) {
        out.push(kind);
        out.push(flex); // display: 0 flex, 1 block
        out.push(0.0); // position relative
        out.push(dir); // 0 row, 1 column
        out.push(0.0); // justify flex-start
        out.push(if dir == 0.0 { 1.0 } else { 0.0 }); // align: row -> flex-start, column -> stretch
        out.push(0.0); // overflow visible
        out.push(0.0); // flexGrow
        for _ in 0..4 {
            out.extend_from_slice(&[0.0, 0.0]); // margin: zero
        }
        let pk = if pad > 0.0 { 1.0 } else { 0.0 };
        out.extend_from_slice(&[pk, pad, pk, pad, pk, pad, pk, pad]); // padding
        for _ in 0..4 {
            out.extend_from_slice(&[0.0, 0.0]); // inset auto
        }
        for _ in 0..6 {
            out.extend_from_slice(&[0.0, 0.0]); // size / min / max unset
        }
        out.push(gap);
        out.push(1.0); // flexShrink: the Taffy default
        out.push(0.0); // alignSelf auto
        out.push(0.0); // flexWrap nowrap
        out.push(0.0); // aspectRatio auto
        out.extend_from_slice(&[0.0, 0.0]); // flexBasis auto
        out.push(gap); // rowGap
        out.push(gap); // columnGap
    }

    #[test]
    fn flat_matches_json_layout() {
        let json = r#"{"w":200,"h":100,"n":[
            {"s":{"display":"flex","boxSizing":"border-box","position":"relative","flexDirection":"column","flexGrow":0,"margin":[0,0,0,0],"padding":[8,8,8,8],"alignItems":"stretch"},"c":[1]},
            {"s":{"display":"flex","boxSizing":"border-box","position":"relative","flexDirection":"row","flexGrow":0,"margin":[0,0,0,0],"padding":[0,0,0,0],"justifyContent":"flex-start","alignItems":"flex-start","rowGap":4,"columnGap":4},"c":[2,3]},
            {"s":{},"t":"Hello","fs":12,"fw":0,"lh":16},
            {"s":{},"t":"World wide","fs":12,"fw":0,"lh":16}
        ]}"#;
        let mut nums = vec![200.0, 100.0, 4.0];
        node_nums(&mut nums, 0.0, 0.0, 1.0, 8.0, 0.0);
        nums.push(1.0); // children count
        nums.push(1.0); // child 1
        node_nums(&mut nums, 0.0, 0.0, 0.0, 0.0, 4.0);
        nums.push(2.0);
        nums.push(2.0);
        nums.push(3.0);
        node_nums(&mut nums, 1.0, 0.0, 0.0, 0.0, 0.0);
        nums.extend_from_slice(&[12.0, 0.0, 16.0, 0.0, 0.0, 0.0, 0.0]);
        node_nums(&mut nums, 1.0, 0.0, 0.0, 0.0, 0.0);
        nums.extend_from_slice(&[12.0, 0.0, 16.0, 1.0, 0.0, 0.0, 0.0]);
        let texts = vec!["Hello".to_string(), "World wide".to_string()];

        let j: shrike_common::json::Json = shrike_common::json::parse(&crate::layout::layout(json)).unwrap();
        let (flat, lines) = layout_flat(&nums, &texts).unwrap();
        assert_eq!(flat[0], 4.0);
        let jb = match j.get("b") {
            Some(shrike_common::json::Json::Array(a)) => a,
            _ => panic!("no boxes"),
        };
        for i in 0..4 {
            let row = match &jb[i] {
                shrike_common::json::Json::Array(r) => r,
                _ => panic!("box {i}"),
            };
            for k in 0..4 {
                let want = row[k].as_f64().unwrap() as f32;
                let got = flat[1 + i * 4 + k] as f32;
                assert!((want - got).abs() < 0.02, "box {i} slot {k}: json {want} flat {got}");
            }
        }
        let mut at = 1 + 4 * 4;
        for i in 2..4 {
            let cnt = flat[at] as usize;
            at += 1;
            let want_lines = match j.get("t") {
                Some(shrike_common::json::Json::Array(a)) => match &a[i] {
                    shrike_common::json::Json::Array(l) => l.len(),
                    _ => 0,
                },
                _ => 0,
            };
            assert_eq!(cnt, want_lines, "text {i} line count");
            at += cnt;
        }
        assert_eq!(lines.len(), 2);
    }

    /// Overwrite one style slot of the node that starts at `at` (the slot
    /// layout: 0 kind .. 44 gap, 45 flexShrink, 46 alignSelf, 47 flexWrap,
    /// 48 aspectRatio, 49/50 flexBasis, 51 rowGap, 52 columnGap).
    fn set(out: &mut [f64], at: usize, slot: usize, v: f64) {
        out[at + slot] = v;
    }

    #[test]
    fn flat_passes_wrap_aspect_ratio_alignment_and_gaps() {
        let json = r#"{"w":200,"h":120,"n":[
            {"s":{"display":"flex","boxSizing":"border-box","position":"relative","flexDirection":"row","alignItems":"flex-start","flexWrap":"wrap","rowGap":6,"columnGap":10,"margin":[0,0,0,0],"padding":[0,0,0,0]},"c":[1,2,3]},
            {"s":{"width":80,"aspectRatio":2,"flexShrink":0,"margin":[0,0,0,0],"padding":[0,0,0,0]},"c":[]},
            {"s":{"width":80,"aspectRatio":2,"alignSelf":"flex-end","margin":[0,0,0,0],"padding":[0,0,0,0]},"c":[]},
            {"s":{"width":80,"aspectRatio":2,"margin":[0,0,0,0],"padding":[0,0,0,0]},"c":[]}
        ]}"#;
        let mut nums = vec![200.0, 120.0, 4.0];
        let root = nums.len();
        node_nums(&mut nums, 0.0, 0.0, 0.0, 0.0, 0.0);
        set(&mut nums, root, 47, 1.0); // flexWrap: wrap
        set(&mut nums, root, 51, 6.0); // rowGap
        set(&mut nums, root, 52, 10.0); // columnGap
        nums.push(3.0);
        nums.push(1.0);
        nums.push(2.0);
        nums.push(3.0);
        for i in 0..3 {
            let at = nums.len();
            node_nums(&mut nums, 0.0, 0.0, 0.0, 0.0, 0.0);
            nums[at + 32] = 1.0; // width: px
            nums[at + 33] = 80.0;
            set(&mut nums, at, 48, 2.0); // aspectRatio 2
            nums.push(0.0); // children count
            if i == 0 {
                set(&mut nums, at, 45, 0.0); // flexShrink 0
            }
            if i == 1 {
                set(&mut nums, at, 46, 2.0); // alignSelf: flex-end
            }
        }
        let texts: Vec<String> = Vec::new();
        let j: shrike_common::json::Json = shrike_common::json::parse(&crate::layout::layout(json)).unwrap();
        let (flat, _) = layout_flat(&nums, &texts).unwrap();
        assert_eq!(flat[0], 4.0);
        let jb = match j.get("b") {
            Some(shrike_common::json::Json::Array(a)) => a,
            _ => panic!("no boxes"),
        };
        for i in 0..4 {
            let row = match &jb[i] {
                shrike_common::json::Json::Array(r) => r,
                _ => panic!("box {i}"),
            };
            for k in 0..4 {
                let want = row[k].as_f64().unwrap() as f32;
                let got = flat[1 + i * 4 + k] as f32;
                assert!((want - got).abs() < 0.02, "box {i} slot {k}: json {want} flat {got}");
            }
        }
        // The layout really used the new slots: two boxes on the first row,
        // the third wrapped below with the 6 px row gap, heights from the
        // aspect ratio.
        let bx = |i: usize| (flat[1 + i * 4] as f32, flat[2 + i * 4] as f32, flat[3 + i * 4] as f32, flat[4 + i * 4] as f32);
        assert_eq!(bx(1), (0.0, 0.0, 80.0, 40.0));
        // columnGap 10 between the two boxes of the first row, the third one
        // wrapped below the first with rowGap 6.
        assert_eq!((bx(2).0, bx(2).2, bx(2).3), (90.0, 80.0, 40.0));
        assert_eq!((bx(3).0, bx(3).2, bx(3).3), (0.0, 80.0, 40.0));
        assert_eq!(bx(3).1, bx(2).1 + 40.0 + 6.0);
    }
}
