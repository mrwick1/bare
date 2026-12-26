//! `subgrid` (CSS Grid Layout 2, section 9): a grid that is an item of another grid and takes the tracks of it, for its rows, its
//! columns or both.
//!
//! The parent sizes its tracks for the items of the subgrid as if they were its own (`columns`, `rows`), with the margin, border and
//! padding of the subgrid added at its edges. Then it gives the subgrid the tracks that it covers (`give`), and the subgrid uses them
//! as they are. The height of an item is known only after its layout. So a subgrid of rows is laid out first with rows of its own,
//! and it leaves the heights that its items ask for in `Subs::wants`.
//!
//! A grid with no subgrid inside reads two style slots for each item, and nothing else.

use super::{AUTO, Def, Item, MAX, Place, Setup, Size, Template, column_contrib};
use crate::Cx;
use crate::block::{MAX_PX, border_padding, resolve};
use bare_css::cascade::ComputedStyle;
use bare_css::grid::{Count, Grid, Part};
use bare_css::values::{Keyword, Property, Value};
use bare_html::dom::NodeId;
use std::rc::Rc;

/// The places and the sizes of tracks, from the content box.
#[derive(Clone)]
pub(super) struct Tracks {
    pub at: Vec<f32>,
    pub sizes: Vec<f32>,
}

/// What a subgrid takes from its parent on one side.
pub(super) struct Side {
    pub count: usize,
    /// The names of the lines of the parent, by the number of the line in the subgrid.
    pub names: Vec<(String, i32)>,
    pub gap: f32,
    /// `None` while the parent does not know them.
    pub tracks: Option<Tracks>,
}

pub(crate) struct Given {
    pub(super) node: NodeId,
    /// Rows and columns. `None`: the subgrid has its own tracks on that side.
    pub(super) sides: [Option<Side>; 2],
}

/// The rows that an item covers, and its three contributions to them.
pub(super) type Want = ((u32, u32), [f32; 3]);

/// The state in `Cx`: what the grid that is laid out now gives to its item, and what a subgrid of rows asks from its parent.
#[derive(Default)]
pub(crate) struct Subs {
    pub(super) given: Option<Rc<Given>>,
    pub(super) wants: Vec<Want>,
}

impl Subs {
    /// Does the layout of this box depend on the tracks of its parent? Then no other layout of it can stand for it.
    pub(crate) fn is_for(&self, node: NodeId) -> bool {
        self.given.as_ref().is_some_and(|g| g.node == node)
    }

    pub(super) fn of(&self, node: NodeId) -> Option<Rc<Given>> {
        self.given.as_ref().filter(|g| g.node == node).cloned()
    }
}

const TEMPLATE: [Property; 2] = [Property::GridTemplateRows, Property::GridTemplateColumns];
const GAP: [Property; 2] = [Property::RowGap, Property::ColumnGap];

/// Is this item a subgrid, for its rows and for its columns?
pub(super) fn sides(cx: &Cx, style: &ComputedStyle) -> [bool; 2] {
    TEMPLATE.map(|p| match style.get(p) {
        Value::Grid(i) => {
            matches!(cx.tree.styles.grid(i), Grid::Tracks(l) if l.first() == Some(&Part::Subgrid)) && matches!(style.get(Property::Display), Value::Keyword(Keyword::Grid | Keyword::InlineGrid))
        }
        _ => false,
    })
}

/// The tracks of a subgrid that has `side` from its parent: the names in its own list, then those of the parent.
pub(super) fn template<'a>(parts: &'a [Part], side: &'a Side) -> Template<'a> {
    let lines = side.count as i32 + 1;
    let fixed: usize = parts.iter().map(|p| match p {
        Part::Names(_) => 1,
        Part::Repeat(Count::Times(n), inner) => *n as usize * inner.len(),
        _ => 0,
    }).sum();
    let mut names = Vec::new();
    let mut line = 1;
    for part in parts {
        let (times, list) = match part {
            Part::Names(_) => (1, std::slice::from_ref(part)),
            Part::Repeat(Count::Times(n), inner) => (*n as usize, inner.as_slice()),
            Part::Repeat(_, inner) => ((side.count + 1).saturating_sub(fixed) / inner.len().max(1), inner.as_slice()),
            _ => continue,
        };
        for _ in 0..times {
            for p in list {
                if let Part::Names(n) = p {
                    names.extend(n.iter().filter(|_| line <= lines).map(|n| (&**n, line)));
                    line += 1;
                }
            }
            if line > lines {
                break;
            }
        }
    }
    names.extend(side.names.iter().map(|(n, l)| (n.as_str(), *l)));
    names.sort_by_key(|n| n.1);
    Template { defs: vec![AUTO; side.count], fit: 0..0, names }
}

/// A subgrid has no tracks of its own making: an item past the end goes in the last track.
pub(super) fn keep_inside(place: &mut Place, count: usize) {
    let n = count as i32;
    if place.start != super::NONE {
        let end = (place.start + place.span as i32).clamp(2, n + 1);
        place.start = place.start.clamp(1, n);
        place.span = (end - place.start).max(1) as u32;
    } else {
        place.span = place.span.min(count as u32);
    }
}

/// The margin, border and padding of the subgrid at the start and at the end of a side, in an area `area_w` wide.
pub(super) fn edges(cx: &Cx, node: NodeId, a: usize, area_w: f32) -> (f32, f32) {
    let style = cx.tree.style(node);
    let (b, p) = border_padding(cx, style, area_w);
    let m = |p| resolve(cx, style.get(p), Some(area_w)).unwrap_or(0.0);
    if a == 1 { (m(Property::MarginLeft) + b.left + p.left, m(Property::MarginRight) + b.right + p.right) } else { (m(Property::MarginTop) + b.top + p.top, m(Property::MarginBottom) + b.bottom + p.bottom) }
}

/// Half of what the gutter of the subgrid is wider than that of its parent. Each track inside loses it on each side.
fn half(cx: &Cx, node: NodeId, a: usize, gap: f32) -> f32 {
    match cx.tree.style(node).get(GAP[a]) {
        v @ Value::Length(_) => (resolve(cx, v, None).unwrap_or(gap).clamp(0.0, MAX_PX) - gap) / 2.0,
        _ => 0.0,
    }
}

fn cut(all: &Tracks, (s, e): (u32, u32), (first, last): (f32, f32), half: f32) -> Tracks {
    let (s, e) = (s as usize, e as usize);
    let zero = all.at[s] + first;
    let ends = (s..e).map(|i| {
        let from = if i == s { zero } else { all.at[i] + half };
        let to = all.at[i] + all.sizes[i] - if i == e - 1 { last } else { half };
        (from - zero, (to - from).max(0.0))
    });
    let (at, sizes) = ends.unzip();
    Tracks { at, sizes }
}

/// Give the item `it` of the grid `g` its part of the tracks: `all`, for rows and columns, as far as they are known. Gives what was
/// given before: put it back in `cx.subs.given` after the layout of the item.
pub(super) fn give(cx: &mut Cx, g: &Setup, it: &Item, all: [Option<&Tracks>; 2], area_w: f32) -> Option<Rc<Given>> {
    let sides = [0, 1].map(|a| {
        it.sub[a].then(|| {
            let (s, e) = it.area[a];
            let count = (e - s) as usize;
            let names = g.lines[a].iter().filter_map(|(n, l)| {
                let line = l + g.before[a] as i32 - s as i32;
                (line >= 1 && line <= count as i32 + 1).then(|| (n.clone(), line))
            });
            Side { count, names: names.collect(), gap: g.gaps[a], tracks: all[a].map(|t| cut(t, (s, e), edges(cx, it.node, a, area_w), half(cx, it.node, a, g.gaps[a]))) }
        })
    });
    cx.subs.given.replace(Rc::new(Given { node: it.node, sides }))
}

/// What the items of the subgrid `it` ask from the tracks of its parent, with the room at the edges and in the gutters.
fn widen(cx: &Cx, it: &Item, a: usize, gap: f32, area_w: f32, wants: Vec<Want>, out: &mut Vec<Item>) {
    let ((first, last), half) = (edges(cx, it.node, a, area_w), half(cx, it.node, a, gap));
    let (s, e) = it.area[a];
    let mut push = |area: (u32, u32), contrib: [f32; 3]| {
        let mut one = Item { node: it.node, run: None, order: 0, number: 0, place: [Place { start: super::NONE, span: 1 }, Place { start: super::NONE, span: 1 }], area: [(0, 0); 2], contrib: [[0.0; 3]; 2], sub: [false; 2] };
        (one.area[a], one.contrib[a]) = (area, contrib);
        out.push(one);
    };
    // The subgrid itself, with nothing in it.
    push((s, e), [first + last; 3]);
    for ((from, to), c) in wants {
        let more = if from == 0 { first } else { half } + if s + to >= e { last } else { half };
        push((s + from, (s + to).min(e)), c.map(|c| (c + more).max(0.0)));
    }
}

/// The contributions of the items to the columns. The items of the subgrids go after the items of the grid: cut the list to the
/// length that this gives after the tracks have a size. `fixed`: the room is known.
pub(super) fn columns(cx: &mut Cx, g: &mut Setup, fixed: bool) -> usize {
    let n = g.items.len();
    let mut more = Vec::new();
    for i in 0..n {
        if g.items[i].sub[1] {
            let wants = inner(cx, g, &g.items[i]);
            widen(cx, &g.items[i], 1, g.gaps[1], 0.0, wants, &mut more);
            g.items[i].contrib[1] = [0.0; 3];
        } else if super::needs(&g.defs[1], &g.items[i], 1, fixed) {
            g.items[i].contrib[1] = column_contrib(cx, &g.items[i]);
        }
    }
    g.items.append(&mut more);
    n
}

/// What the items of the subgrid `it` ask from its columns.
fn inner(cx: &mut Cx, g: &Setup, it: &Item) -> Vec<Want> {
    let old = give(cx, g, it, [None, None], 0.0);
    let mut own = super::setup(cx, it.node, [None, None]);
    // Every item is measured: the tracks of the parent decide what is needed, and a subgrid is rare.
    own.defs[1].fill(Def { min: Size::Auto, max: Size::Auto });
    columns(cx, &mut own, false);
    cx.subs.given = old;
    own.items.iter().filter(|i| i.contrib[1][MAX] > 0.0).map(|i| (i.area[1], i.contrib[1])).collect()
}

/// The same for the rows, after the layout of the subgrid `it`: what it left in `Subs::wants` goes on the list `out`.
pub(super) fn rows(cx: &mut Cx, g: &Setup, it: &Item, area_w: f32, out: &mut Vec<Item>) {
    let wants = std::mem::take(&mut cx.subs.wants);
    widen(cx, it, 0, g.gaps[0], area_w, wants, out);
}
