//! Retained UI node table: ids that stay valid for as long as the node lives.
//!
//! A node id is `(generation << 20) | slot`. A slot that is freed and handed
//! out again gets a new generation, so an old id can never resolve to a
//! different node: it is simply rejected. That is what lets the JS side keep
//! element ids across frames (see DESIGN-retained-ui-tree.md).
//!
//! Only the table lives here: creating, removing and re-parenting nodes and
//! marking dirty flags. Layout, draw ops and the patch protocol build on it.

use std::collections::VecDeque;

/// "No node".
pub const NONE: u32 = u32::MAX;

/// Dirty flag: this node (or a descendant) needs a layout pass.
pub const DIRTY_LAYOUT: u32 = 1;
/// Dirty flag: this node needs its draw ops rebuilt.
pub const DIRTY_DRAW: u32 = 2;
/// Node is not drawn or laid out.
pub const HIDDEN: u32 = 4;

const SLOT_BITS: u32 = 20;
const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
const GEN_MAX: u32 = 1 << (32 - SLOT_BITS);

/// One UI node.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// 0 box, 1 text.
    pub kind: u8,
    pub parent: u32,
    pub children: Vec<u32>,
    pub text: String,
    pub font_size: f32,
    pub font_weight: i32,
    pub line_height: f32,
    /// Extra advance after every character of a text node, in px.
    pub letter_spacing: f32,
    /// A text node that never wraps (one line, cut at draw time).
    pub nowrap: bool,
    /// Style slots in the flat layout dialect (see `layout_flat`), one node's
    /// 53 numbers.
    pub style: Vec<f64>,
    /// Box from the last layout pass: x, y, w, h (absolute).
    pub layout: [f32; 4],
    pub flags: u32,
}

/// The flat layout's per-node style: 53 numbers, every slot at its default
/// (flex, relative, no margin/padding/inset/size, visible, no gap, flex
/// shrink 1, no wrap, auto alignment and aspect ratio, auto basis).
/// Slots: 0 kind, 1 display, 2 position, 3 direction, 4 justify, 5 align,
/// 6 overflow, 7 flexGrow, 8..16 margin, 16..24 padding, 24..32 inset,
/// 32..36 size (width, height), 36..40 min, 40..44 max, 44 gap, 45
/// flexShrink, 46 alignSelf (0 auto, 1 flex-start, 2 flex-end, 3 center,
/// 4 baseline, 5 stretch), 47 flexWrap (0 nowrap, 1 wrap, 2 wrap-reverse),
/// 48 aspectRatio (0 auto), 49..51 flexBasis, 51 rowGap, 52 columnGap.
/// Lengths are `(kind, value)` pairs: kind 0 unset/auto, 1 px, 2 fraction.
pub const STYLE_SLOTS: usize = 53;

fn default_style() -> Vec<f64> {
    let mut v = vec![0.0; STYLE_SLOTS];
    v[0] = 0.0; // kind box
    v[1] = 0.0; // display flex
    v[2] = 0.0; // position relative
    v[3] = 0.0; // row
    v[5] = 1.0; // align-items flex-start for a row
    v[45] = 1.0; // flex-shrink: the Taffy default
    v
}

impl Node {
    fn new(kind: u8, parent: u32) -> Self {
        Node {
            kind,
            parent,
            children: Vec::new(),
            text: String::new(),
            font_size: 14.0,
            font_weight: 0,
            line_height: 0.0,
            letter_spacing: 0.0,
            nowrap: false,
            style: default_style(),
            layout: [0.0; 4],
            flags: DIRTY_LAYOUT | DIRTY_DRAW,
        }
    }
}

#[derive(Clone, Debug)]
struct Slot {
    generation: u32,
    node: Node,
}

/// The node table.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    slots: Vec<Option<Slot>>,
    /// Per-slot generation, kept when the slot is free so a reused slot
    /// never repeats an id.
    gens: Vec<u32>,
    free: VecDeque<u32>,
    live: usize,
}

impl Tree {
    pub fn new() -> Self {
        Tree::default()
    }

    /// Number of live nodes.
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    fn make_id(slot: u32, generation: u32) -> u32 {
        (generation << SLOT_BITS) | slot
    }

    fn split(id: u32) -> (u32, u32) {
        (id & SLOT_MASK, id >> SLOT_BITS)
    }

    fn slot_of(&self, id: u32) -> Option<usize> {
        if id == NONE {
            return None;
        }
        let (slot, generation) = Tree::split(id);
        let s = self.slots.get(slot as usize)?;
        match s {
            Some(s) if s.generation == generation => Some(slot as usize),
            _ => None,
        }
    }

    /// Create a node under `parent` at `index` (clamped to the child list).
    /// Returns `NONE` when `parent` is not `NONE` and does not exist.
    pub fn create(&mut self, kind: u8, parent: u32, index: usize) -> u32 {
        if parent != NONE && self.slot_of(parent).is_none() {
            return NONE;
        }
        let mut node = Node::new(kind, parent);
        let slot = match self.free.pop_front() {
            Some(s) => s,
            None => {
                self.slots.push(None);
                self.gens.push(0);
                (self.slots.len() - 1) as u32
            }
        };
        let generation = self.gens[slot as usize];
        if parent != NONE {
            let at = index.min(self.slots[parent as usize].as_ref().map_or(0, |s| s.node.children.len()));
            if let Some(Some(p)) = self.slots.get_mut(parent as usize) {
                p.node.children.insert(at, Tree::make_id(slot, generation));
                node.parent = parent;
            }
        }
        self.slots[slot as usize] = Some(Slot { generation, node });
        self.live += 1;
        let id = Tree::make_id(slot, generation);
        self.mark_up(parent);
        id
    }

    /// The node behind `id`, or `None` for a dead or stale id.
    pub fn get(&self, id: u32) -> Option<&Node> {
        let slot = self.slot_of(id)?;
        self.slots[slot].as_ref().map(|s| &s.node)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Node> {
        let slot = self.slot_of(id)?;
        self.slots[slot].as_mut().map(|s| &mut s.node)
    }

    pub fn contains(&self, id: u32) -> bool {
        self.slot_of(id).is_some()
    }

    /// Remove `id` and its whole subtree. `false` for a dead or stale id.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(slot) = self.slot_of(id) else { return false };
        let (parent, children) = {
            let s = self.slots[slot].as_ref().unwrap();
            (s.node.parent, s.node.children.clone())
        };
        if parent != NONE {
            if let Some(Some(p)) = self.slots.get_mut(parent as usize) {
                p.node.children.retain(|&c| c != id);
            }
        }
        self.free_slot(slot);
        for c in children {
            self.remove(c);
        }
        self.mark_up(parent);
        true
    }

    fn free_slot(&mut self, slot: usize) {
        if self.slots[slot].take().is_some() {
            self.live -= 1;
            self.gens[slot] = self.gens[slot].wrapping_add(1) % GEN_MAX;
            self.free.push_back(slot as u32);
        }
    }

    /// Move `id` to `parent` at `index` (clamped). `false` for a dead id or a
    /// parent that does not exist, or when `id` is an ancestor of `parent`.
    pub fn reparent(&mut self, id: u32, parent: u32, index: usize) -> bool {
        let Some(slot) = self.slot_of(id) else { return false };
        if parent == NONE || self.slot_of(parent).is_none() || id == parent {
            return false;
        }
        let mut cur = parent;
        while cur != NONE {
            if cur == id {
                return false;
            }
            cur = self.slots.get(Tree::split(cur).0 as usize).and_then(|s| s.as_ref()).map_or(NONE, |s| s.node.parent);
        }
        let old_parent = self.slots[slot].as_ref().unwrap().node.parent;
        if old_parent != NONE {
            if let Some(Some(p)) = self.slots.get_mut(old_parent as usize) {
                p.node.children.retain(|&c| c != id);
            }
        }
        let at = index.min(self.slots[parent as usize].as_ref().unwrap().node.children.len());
        if let Some(Some(p)) = self.slots.get_mut(parent as usize) {
            p.node.children.insert(at, id);
        }
        self.slots[slot].as_mut().unwrap().node.parent = parent;
        self.mark_up(parent);
        self.mark_up(old_parent);
        true
    }

    /// Set (or clear) a flag on the node.
    pub fn set_flag(&mut self, id: u32, flag: u32, on: bool) {
        if let Some(n) = self.get_mut(id) {
            if on {
                n.flags |= flag;
            } else {
                n.flags &= !flag;
            }
        }
    }

    /// Mark a node and its ancestors dirty.
    pub fn mark_up(&mut self, id: u32) {
        let mut cur = id;
        while cur != NONE {
            let Some(slot) = self.slot_of(cur) else { break };
            let parent = {
                let n = &mut self.slots[slot].as_mut().unwrap().node;
                n.flags |= DIRTY_LAYOUT | DIRTY_DRAW;
                n.parent
            };
            cur = parent;
        }
    }

    /// Walk every node, parents before children.
    pub fn walk(&self, mut f: impl FnMut(u32, &Node)) {
        // Roots are found by scanning; then depth-first, parents first.
        let mut roots: Vec<u32> = Vec::new();
        for (i, s) in self.slots.iter().enumerate() {
            if let Some(s) = s {
                if s.node.parent == NONE {
                    roots.push(Tree::make_id(i as u32, s.generation));
                }
            }
        }
        let mut out: Vec<u32> = Vec::new();
        while let Some(id) = roots.pop() {
            out.push(id);
            if let Some(n) = self.get(id) {
                for &c in n.children.iter().rev() {
                    roots.push(c);
                }
            }
        }
        for id in out {
            if let Some(n) = self.get(id) {
                f(id, n);
            }
        }
    }
}

/// Apply one batch of patches (`shrike.ui.patch(nums, texts)`). Returns the
/// ids of the nodes the batch created, in creation order.
///
/// Op codes in `nums`:
/// - `0 create(parent, index, kind)` -> id
/// - `1 remove(id)`
/// - `2 reparent(id, parent, index)`
/// - `3 text(id, text index)` (text from `texts`)
/// - `4 font(id, size, weight, lineHeight)`
/// - `5 flag(id, flag, on)`
pub fn apply(tree: &mut Tree, nums: &[f64], texts: &[String]) -> Vec<f64> {
    let mut created = Vec::new();
    let mut i = 0usize;
    let u = |v: f64| if v.is_finite() && v > 0.0 { v as u32 } else { 0 };
    while i < nums.len() {
        let op = nums[i] as i32;
        i += 1;
        match op {
            0 => {
                let parent = nums.get(i).copied().map_or(NONE, |v| if v < 0.0 { NONE } else { u(v) });
                let index = nums.get(i + 1).copied().map_or(0u32, u) as usize;
                let kind = nums.get(i + 2).copied().map_or(0u32, u) as u8;
                i += 3;
                let id = tree.create(kind, parent, index);
                if id != NONE {
                    created.push(id as f64);
                }
            }
            1 => {
                let id = nums.get(i).copied().map_or(0u32, u);
                i += 1;
                tree.remove(id);
            }
            2 => {
                let id = nums.get(i).copied().map_or(0u32, u);
                let parent = nums.get(i + 1).copied().map_or(NONE, |v| if v < 0.0 { NONE } else { u(v) });
                let index = nums.get(i + 2).copied().map_or(0u32, u) as usize;
                i += 3;
                tree.reparent(id, parent, index);
            }
            3 => {
                let id = nums.get(i).copied().map_or(0u32, u);
                let ti = nums.get(i + 1).copied().map_or(0u32, u) as usize;
                i += 2;
                if let Some(n) = tree.get_mut(id) {
                    n.text = texts.get(ti).cloned().unwrap_or_default();
                    n.flags |= DIRTY_LAYOUT | DIRTY_DRAW;
                }
            }
            4 => {
                let id = nums.get(i).copied().map_or(0u32, u);
                let size = nums.get(i + 1).copied().unwrap_or(14.0) as f32;
                let weight = nums.get(i + 2).copied().unwrap_or(0.0) as i32;
                let lh = nums.get(i + 3).copied().unwrap_or(0.0) as f32;
                i += 4;
                if let Some(n) = tree.get_mut(id) {
                    n.font_size = size;
                    n.font_weight = weight;
                    n.line_height = lh;
                    n.flags |= DIRTY_LAYOUT | DIRTY_DRAW;
                }
            }
            5 => {
                let id = nums.get(i).copied().map_or(0u32, u);
                let flag = nums.get(i + 1).copied().map_or(0u32, u);
                let on = nums.get(i + 2).copied().unwrap_or(0.0) != 0.0;
                i += 3;
                tree.set_flag(id, flag, on);
            }
            _ => break,
        }
    }
    created
}

impl Tree {
    /// Lay the retained tree out in `(w, h)`: the same pass the flat request
    /// runs, built from the stored nodes. Boxes land in `Node::layout`.
    pub fn layout(&mut self, w: f32, h: f32) -> Result<(), String> {
        let mut order: Vec<u32> = Vec::with_capacity(self.live);
        self.walk(|id, _| order.push(id));
        let n = order.len();
        if n == 0 {
            return Ok(());
        }
        let mut nums: Vec<f64> = Vec::with_capacity(3 + n * (STYLE_SLOTS + 8));
        nums.extend_from_slice(&[w as f64, h as f64, n as f64]);
        let mut texts: Vec<String> = Vec::new();
        let mut pos: Vec<u32> = Vec::with_capacity(n);
        let mut index_of: std::collections::HashMap<u32, usize> = std::collections::HashMap::with_capacity(n);
        for (i, &id) in order.iter().enumerate() {
            index_of.insert(id, i);
        }
        for (i, &id) in order.iter().enumerate() {
            pos.push(id);
            let node = self.get(id).expect("walk yields live ids");
            let is_text = node.kind == 1;
            // Slot 0 of the style is the node kind (0 box, 1 text).
            let mut st = node.style.clone();
            if is_text {
                st[0] = 1.0;
            }
            nums.extend_from_slice(&st);
            if is_text {
                texts.push(node.text.clone());
                nums.extend_from_slice(&[
                    node.font_size as f64,
                    node.font_weight as f64,
                    node.line_height as f64,
                    (texts.len() - 1) as f64,
                    0.0,
                    node.letter_spacing as f64,
                    if node.nowrap { 1.0 } else { 0.0 },
                ]);
            } else {
                nums.push(node.children.len() as f64);
                for &c in &node.children {
                    nums.push(*index_of.get(&c).unwrap_or(&0) as f64);
                }
            }
            let _ = i;
        }
        let (flat, _lines) = shrike_layout::layout_flat::layout_flat(&nums, &texts)?;
        for (i, &id) in pos.iter().enumerate() {
            let at = 1 + i * 4;
            let box_ = [
                flat[at] as f32,
                flat[at + 1] as f32,
                flat[at + 2] as f32,
                flat[at + 3] as f32,
            ];
            if let Some(n) = self.get_mut(id) {
                n.layout = box_;
                n.flags &= !DIRTY_LAYOUT;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_walk() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(1, root, 0);
        let b = t.create(0, root, 1);
        assert_eq!(t.len(), 3);
        assert_eq!(t.get(root).unwrap().children, vec![a, b]);
        let mut seen = Vec::new();
        t.walk(|id, n| seen.push((id, n.kind)));
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[0].0, root);
    }

    #[test]
    fn remove_frees_the_slot_and_rejects_stale_ids() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(0, root, 0);
        let b = t.create(0, root, 1);
        assert!(t.remove(a));
        assert!(!t.contains(a));
        assert_eq!(t.len(), 2);
        assert_eq!(t.get(root).unwrap().children, vec![b]);
        // The slot is handed out again, with a new generation: the old id
        // must not resolve to the new node.
        let c = t.create(0, root, 0);
        assert_ne!(c, a);
        assert!(!t.contains(a));
        assert!(t.contains(c));
        assert!(!t.remove(a));
        assert_eq!(t.get(root).unwrap().children, vec![c, b]);
    }

    #[test]
    fn remove_takes_the_subtree() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(0, root, 0);
        let a1 = t.create(0, a, 0);
        let a2 = t.create(1, a, 1);
        assert!(t.remove(a));
        assert!(!t.contains(a) && !t.contains(a1) && !t.contains(a2));
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn reparent_moves_and_refuses_cycles() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(0, root, 0);
        let b = t.create(0, root, 1);
        let a1 = t.create(0, a, 0);
        assert!(t.reparent(a1, b, 0));
        assert_eq!(t.get(b).unwrap().children, vec![a1]);
        assert!(t.get(a).unwrap().children.is_empty());
        assert!(!t.reparent(root, a1, 0), "a cycle must be refused");
        assert!(!t.reparent(a1, a1, 0));
        assert!(!t.reparent(a1, NONE, 0));
    }

    #[test]
    fn dirty_flags_walk_up() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(0, root, 0);
        let a1 = t.create(0, a, 0);
        t.set_flag(root, DIRTY_LAYOUT, false);
        t.set_flag(a, DIRTY_LAYOUT, false);
        t.set_flag(a1, DIRTY_LAYOUT, false);
        t.mark_up(a1);
        assert!(t.get(a1).unwrap().flags & DIRTY_LAYOUT != 0);
        assert!(t.get(a).unwrap().flags & DIRTY_LAYOUT != 0);
        assert!(t.get(root).unwrap().flags & DIRTY_LAYOUT != 0);
        t.set_flag(a1, HIDDEN, true);
        assert!(t.get(a1).unwrap().flags & HIDDEN != 0);
    }

    #[test]
    fn apply_creates_links_and_removes() {
        let mut t = Tree::new();
        let texts = vec!["hi".to_string()];
        let ids = apply(&mut t, &[0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], &texts);
        assert_eq!(ids.len(), 2);
        let root = ids[0] as u32;
        let child = ids[1] as u32;
        assert_eq!(t.get(root).unwrap().children, vec![child]);
        // text, font, flag, remove
        apply(&mut t, &[3.0, child as f64, 0.0, 4.0, child as f64, 12.0, 1.0, 16.0, 5.0, child as f64, 1.0, 0.0], &texts);
        let n = t.get(child).unwrap();
        assert_eq!(n.text, "hi");
        assert_eq!(n.font_size, 12.0);
        assert_eq!(n.flags & DIRTY_LAYOUT, 0);
        apply(&mut t, &[1.0, child as f64], &texts);
        assert!(!t.contains(child));
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn layout_boxes_land_in_the_nodes() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(0, root, 0);
        let b = t.create(1, root, 1);
        {
            let na = t.get_mut(a).unwrap();
            na.style[32] = 1.0; // width px
            na.style[33] = 50.0;
            na.style[34] = 1.0; // height px
            na.style[35] = 20.0;
        }
        t.get_mut(root).unwrap().style[3] = 1.0; // column
        t.get_mut(root).unwrap().style[5] = 0.0; // stretch
        t.get_mut(b).unwrap().text = "hi".into();
        t.get_mut(b).unwrap().font_size = 12.0;
        t.layout(200.0, 100.0).unwrap();
        assert_eq!(t.get(root).unwrap().layout, [0.0, 0.0, 200.0, 100.0]);
        let la = t.get(a).unwrap().layout;
        assert!((la[2] - 50.0).abs() < 0.01 && (la[3] - 20.0).abs() < 0.01, "{la:?}");
        let lb = t.get(b).unwrap().layout;
        assert!(lb[1] >= 19.9, "text below the 20 px box: {lb:?}");
        assert_eq!(t.get(root).unwrap().flags & DIRTY_LAYOUT, 0);
    }

    #[test]
    fn create_under_a_dead_parent_is_rejected() {
        let mut t = Tree::new();
        let root = t.create(0, NONE, 0);
        let a = t.create(0, root, 0);
        t.remove(a);
        assert_eq!(t.create(0, a, 0), NONE);
        assert_eq!(t.len(), 1);
    }
}
