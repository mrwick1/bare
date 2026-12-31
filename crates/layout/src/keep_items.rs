//! The flex and grid items that a layout keeps for the next one (`keep.rs`), and the content widths of the boxes that it measured.
//!
//! An item is its own formatting context, so its result is a function of the item and of `memo::Key` (its space, its width and height, the call
//! depth and the list number). An item that did not change takes its result of the last layout. Only the outermost clean item is kept: a copy
//! of each item inside it would cost its fragments once more for each level. When a change moves into a kept item, the next layout makes it
//! again and keeps the clean items inside it.
//!
//! An item that changed is laid out, and it is the root of stable blocks: its block children come from the last layout where they are clean.
//! That needs the place of the item in the fragments of the last layout (`Items::at`). An item that was put back has none, because its
//! fragments can be older than the `Rec` of the blocks inside it.

use crate::block::{Done, Space};
use crate::fragment::Fragment;
use crate::keep::{self, Next};
use crate::memo::{Effect, Key, Laid};
use crate::{Cx, Fast};
use bare_html::dom::{Fnv, NodeId};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// The result of an item, and what it changed outside its fragments.
struct Item {
    frags: Box<[Fragment]>,
    effects: Box<[Effect]>,
    done: Done,
    waits: u32,
    unknown: u32,
    scrolls: u32,
    statics: u32,
    items: u32,
    work: u64,
    fixed: bool,
    /// The last layout that used it.
    used: u32,
}

#[derive(Default)]
pub(crate) struct Items {
    map: HashMap<Key, Item, BuildHasherDefault<Fnv>>,
    /// How many fragments `map` holds.
    held: usize,
    /// The content widths of the boxes that were measured, the percents of an unknown base that they met, and the call depth (`MAX_DEPTH`).
    sizes: Fast<((f32, f32), u32, usize)>,
    /// The place of each item that was laid out, in the fragments of the last layout (`Kept::find_items`).
    pub(crate) at: Fast<u32>,
    /// Was there an item at all?
    pub(crate) any: bool,
    /// Is a clean item laid out now? The ones inside it are not kept.
    open: bool,
}

/// A result that no layout used for this many layouts is dropped.
const AGE: u32 = 16;
/// The most fragments that the map holds: about 10 MB.
const LIMIT: usize = 1 << 18;

impl Items {
    /// Drop what is not good for a layout with these dirty nodes (`None`: all of it).
    pub(crate) fn start(&mut self, dirty: Option<&[bool]>, epoch: u32) {
        self.open = false;
        let Some(dirty) = dirty else {
            self.map.clear();
            self.sizes.clear();
            self.at.clear();
            self.any = false;
            self.held = 0;
            return;
        };
        let clean = |n: u32| !dirty.get(n as usize).copied().unwrap_or(true);
        let held = &mut self.held;
        self.map.retain(|k, i| {
            let stay = clean(k.node()) && epoch.wrapping_sub(i.used) <= AGE;
            *held -= if stay { 0 } else { i.frags.len() };
            stay
        });
        self.sizes.retain(|&n, _| clean(n));
    }
}

impl Cx<'_> {
    /// `lay_item` for a layout that keeps its results.
    #[inline(never)]
    pub(crate) fn lay_kept(&mut self, node: NodeId, space: Space, forced: (f32, f32, f32), tall: Option<f32>, laid: &mut Option<Box<Laid>>) -> Done {
        // A subgrid reads the tracks of its parent, a waiting marker is state that the key does not hold, what is inside vertical text is turned
        // when it is done, and a scroll container inside a scrollbar pass reads the bars of the pass before.
        if self.subs.is_for(node) || self.marker.is_some() || self.turns > 0 || self.again > 0 {
            return self.lay_new(node, space, forced, tall, laid);
        }
        let keep = self.keep.as_mut().expect("asked");
        let clean = keep.clean(node);
        if clean && let Some(done) = self.put_item(node, space, forced, tall) {
            *laid = None;
            return done;
        }
        let keep = self.keep.as_mut().expect("asked");
        let items = &mut keep.kept.items;
        items.any = true;
        let next = match items.at.get(&(node.index() as u32)) {
            Some(&at) if keep.old.is_some() => Next::Old(at),
            _ => Next::Fresh,
        };
        self.next = next;
        keep.set_item(node, keep::Item::Laid);
        if !clean || std::mem::replace(&mut keep.kept.items.open, true) {
            return self.lay_new(node, space, forced, tall, laid);
        }
        let key = self.key(node, space, forced, tall);
        let before = (self.fx.len(), self.waiting, self.unknown.get(), self.scrolls, self.statics, self.items, self.work);
        let fixed = std::mem::take(&mut self.fixed);
        self.open += 1;
        let done = self.lay_new(node, space, forced, tall, laid);
        self.open -= 1;
        let from = done.fragment as u32;
        let item = Item {
            frags: self.out[done.fragment..].iter().map(|f| Fragment { end: f.end - from, ..*f }).collect(),
            effects: self.fx[before.0..].into(),
            done,
            waits: self.waiting - before.1,
            unknown: self.unknown.get().wrapping_sub(before.2),
            scrolls: self.scrolls.wrapping_sub(before.3),
            statics: self.statics.wrapping_sub(before.4),
            items: self.items.wrapping_sub(before.5),
            work: self.work.wrapping_sub(before.6),
            fixed: self.fixed,
            used: 0,
        };
        self.fixed |= fixed;
        let kept = &mut self.keep.as_mut().expect("asked").kept;
        let epoch = kept.epoch;
        let items = &mut kept.items;
        items.open = false;
        // Over the budget the content is not all there.
        if self.work <= self.budget {
            if items.held > LIMIT {
                items.map.clear();
                items.held = 0;
            }
            items.held += item.frags.len();
            if let Some(old) = items.map.insert(key, Item { used: epoch, ..item }) {
                items.held -= old.frags.len();
            }
        }
        done
    }

    /// Put back the result of the clean item `node` for this space, if the last layouts made one.
    fn put_item(&mut self, node: NodeId, space: Space, forced: (f32, f32, f32), tall: Option<f32>) -> Option<Done> {
        let key = self.key(node, space, forced, tall);
        let mut keep = self.keep.take().expect("asked");
        let epoch = keep.kept.epoch;
        let mut put = None;
        if let Some(i) = keep.kept.items.map.get_mut(&key) {
            i.used = epoch;
            let from = self.out.len();
            self.out.extend(i.frags.iter().map(|f| Fragment { end: f.end + from as u32, ..*f }));
            self.waiting += i.waits;
            self.unknown.set(self.unknown.get().wrapping_add(i.unknown));
            self.scrolls = self.scrolls.wrapping_add(i.scrolls);
            self.statics = self.statics.wrapping_add(i.statics);
            self.items = self.items.wrapping_add(i.items);
            self.work = self.work.wrapping_add(i.work);
            self.fixed |= i.fixed;
            for e in &i.effects {
                match *e {
                    Effect::Rel(n, o) => drop(self.rel.insert(n, o)),
                    Effect::Bars(n, b) => drop(self.bars.insert(n, b)),
                }
                self.sets += 1;
                if self.open > 0 {
                    self.fx.push(*e);
                }
            }
            put = Some((Done { fragment: from, ..i.done }, i.frags.len()));
        }
        if let Some((_, n)) = put {
            keep.count(n);
            keep.set_item(node, keep::Item::Put);
        }
        self.keep = Some(keep);
        put.map(|p| p.0)
    }

    /// `intrinsic::sizes` for a layout that keeps its results: the content widths of a clean box are the ones of the last layout.
    #[inline(never)]
    pub(crate) fn kept_sizes(&mut self, node: NodeId) -> (f32, f32) {
        let keep = self.keep.as_ref().expect("asked");
        let n = node.index() as u32;
        // `start` dropped the boxes that changed, so a size that is here is right. A box that changed is measured, and that is kept too.
        if !self.subs.is_for(node) && let Some(&(sizes, unknown, _)) = keep.kept.items.sizes.get(&n).filter(|s| s.2 == self.depth) {
            self.unknown.set(self.unknown.get().wrapping_add(unknown));
            return sizes;
        }
        let before = self.unknown.get();
        let sizes = crate::intrinsic::measure(self, node);
        let unknown = self.unknown.get().wrapping_sub(before);
        if !self.subs.is_for(node) {
            let depth = self.depth;
            self.keep.as_mut().expect("asked").kept.items.sizes.insert(n, (sizes, unknown, depth));
        }
        sizes
    }
}
