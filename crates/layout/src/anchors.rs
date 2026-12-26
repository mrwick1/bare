//! `anchor-name`, `position-anchor` and `anchor()` in `left`, `right`, `top` and `bottom` (CSS Anchor Positioning 1).
//!
//! The containing block lays out its absolute boxes one after the other (`block::out_of_flow`). The first one with an `anchor()` makes the list of
//! the anchors: a walk over the fragments of the containing block. The next one goes on where the walk stopped, so each fragment is
//! looked at once. A page with no `anchor()` never walks.
//!
//! Gaps: `position-area`, `anchor-size()`, `anchor-scope` and `position-try` are not read. `start` and `end` are the sides of left to right text. A box
//! does not follow an anchor inside a container that scrolls.

use crate::Cx;
use crate::fragment::{Kind, Rect};
use bare_css::cascade::ComputedStyle;
use bare_css::grid::Grid;
use bare_css::rare::Atom;
use bare_css::values::{Property, Value};
use bare_html::dom::NodeId;
use std::collections::HashMap;

/// The anchors in one containing block, from the border box of its fragment.
pub struct Anchors {
    next: usize,
    /// The open fragments: their end and their corner.
    open: Vec<(u32, f32, f32)>,
    named: HashMap<Box<str>, (NodeId, Rect)>,
}

impl Anchors {
    /// `at`: the fragment of the containing block.
    pub fn new(at: usize) -> Anchors {
        Anchors { next: at + 1, open: Vec::new(), named: HashMap::new() }
    }

    /// Take the fragments that were added since the last call. A name that two boxes have is the last one.
    fn walk(&mut self, cx: &Cx) {
        while let Some(f) = cx.out.get(self.next) {
            while self.open.last().is_some_and(|o| o.0 as usize <= self.next) {
                self.open.pop();
            }
            self.next += 1;
            if f.kind != Kind::Box {
                continue;
            }
            let (px, py) = self.open.last().map_or((0.0, 0.0), |o| (o.1, o.2));
            let (dx, dy) = if cx.tree.kind(f.node) == crate::boxes::Kind::Inline { (0.0, 0.0) } else { cx.rel.get(&(f.node.index() as u32)).copied().unwrap_or_default() };
            let r = Rect { x: px + f.rect.x + dx, y: py + f.rect.y + dy, ..f.rect };
            if f.end as usize > self.next {
                self.open.push((f.end, r.x, r.y));
            }
            let Some(Value::Grid(i)) = cx.tree.style(f.node).pictures().find(Property::AnchorName) else { continue };
            let Grid::Rare(names) = cx.tree.styles.grid(i) else { continue };
            for name in names.0.iter().map(Atom::word).filter(|w| !w.is_empty()) {
                match self.named.get_mut(name) {
                    // The next line of the same inline box: the anchor is around all of them.
                    Some((n, a)) if *n == f.node => {
                        let (x, y) = (a.x.min(r.x), a.y.min(r.y));
                        *a = Rect { x, y, w: (a.x + a.w).max(r.x + r.w) - x, h: (a.y + a.h).max(r.y + r.h) - y };
                    }
                    _ => {
                        self.named.insert(name.into(), (f.node, r));
                    }
                }
            }
        }
    }

    /// The side `p` of a box with `style`, whose value is the list `i`: an `anchor()` and lengths to add. `None` is `auto`: no such anchor, or a
    /// side of the other axis.
    #[cold]
    pub fn inset(&mut self, cx: &Cx, style: &ComputedStyle, p: Property, i: u32, cb: Rect) -> Option<f32> {
        self.walk(cx);
        let Grid::Rare(list) = cx.tree.styles.grid(i) else { return None };
        let wide = matches!(p, Property::Left | Property::Right);
        let far = matches!(p, Property::Right | Property::Bottom);
        let (from, base) = if wide { (cb.x, cb.w) } else { (cb.y, cb.h) };
        let mut sum = 0.0;
        for a in &list.0 {
            sum += match a {
                Atom::Func(_, args) => {
                    let name = args.iter().map(Atom::word).find(|w| w.starts_with("--")).map(Box::<str>::from).or_else(|| match style.pictures().find(Property::PositionAnchor)? {
                        Value::Grid(g) => if let Grid::Rare(l) = cx.tree.styles.grid(g) { l.0.first().map(|a| a.word().into()) } else { None },
                        _ => None,
                    });
                    let place = name.and_then(|n| self.named.get(&n)).and_then(|(_, r)| {
                        let (start, size) = if wide { (r.x, r.w) } else { (r.y, r.h) };
                        let share = args.iter().take_while(|a| **a != Atom::Comma).find_map(|a| match a.word() {
                            "left" if wide => Some(0.0),
                            "right" if wide => Some(1.0),
                            "top" if !wide => Some(0.0),
                            "bottom" if !wide => Some(1.0),
                            "start" | "self-start" => Some(0.0),
                            "end" | "self-end" => Some(1.0),
                            "center" => Some(0.5),
                            "inside" => Some(f32::from(u8::from(far))),
                            "outside" => Some(f32::from(u8::from(!far))),
                            "" => a.num(),
                            _ => None,
                        })?;
                        let at = start + size * share - from;
                        Some(if far { base - at } else { at })
                    });
                    let other = || args.iter().skip_while(|a| **a != Atom::Comma).nth(1).and_then(|a| a.px(base));
                    place.or_else(other)?
                }
                a => a.px(base)?,
            };
        }
        Some(sum)
    }
}
