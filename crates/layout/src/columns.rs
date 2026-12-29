//! The layout properties that few boxes have: columns (CSS Multi-column 1), containment (CSS Containment 2) and `content-visibility`.
//!
//! Columns: the content is laid out as one tall column. Then the fragments are cut between its rows (lines, and boxes that cannot break) and moved
//! next to one another. A block that goes on in the next column gets a fragment in each, as an inline box gets one on each line. The cost is one
//! walk over the fragments of the container, and a search for the height that makes the columns even: rows x log(rows).

use crate::Cx;
use crate::block::{Kids, Pos, Sides, Space, Strut};
use crate::boxes::{Child, Kind, Tree};
use crate::font::Metrics;
use crate::fragment::{Fragment, Kind as Frag, Rect};
use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::grid::Grid;
use bare_css::rare::groups;
use bare_css::values::{Keyword, Length, Property, Value};
use bare_html::dom::NodeId;

/// Is the word `w` in the value?
pub fn has_word(styles: &Styles, v: Value, w: &str) -> bool {
    match v {
        Value::Keyword(k) => k.name() == w,
        Value::Grid(g) => matches!(styles.grid(g), Grid::Rare(r) if r.0.iter().any(|a| a.word() == w)),
        _ => false,
    }
}

/// Does the content of the box not count in its size: (width, height)? Call it for a style of the group `LAYOUT`.
#[cold]
pub fn size_contained(styles: &Styles, style: &ComputedStyle) -> (bool, bool) {
    let set = style.pictures();
    let is = |p, w| set.find(p).is_some_and(|v| has_word(styles, v, w));
    let hidden = is(Property::ContentVisibility, "hidden");
    let both = hidden || is(Property::Contain, "size") || is(Property::Contain, "strict") || is(Property::ContainerType, "size");
    (both || is(Property::Contain, "inline-size") || is(Property::ContainerType, "inline-size"), both)
}

/// Does the box make its own formatting context?
#[cold]
pub fn own_context(styles: &Styles, style: &ComputedStyle) -> bool {
    let set = style.pictures();
    let is = |p, w| set.find(p).is_some_and(|v| has_word(styles, v, w));
    ["layout", "paint", "strict", "content"].iter().any(|w| is(Property::Contain, w))
        || matches!(set.find(Property::ContentVisibility), Some(Value::Keyword(_)))
        || is(Property::ContainerType, "size")
        || is(Property::ContainerType, "inline-size")
        || multicol(style)
}

/// Does nothing of the content show outside the padding box (`contain: paint`)?
#[cold]
pub fn cuts(styles: &Styles, style: &ComputedStyle) -> bool {
    let set = style.pictures();
    ["paint", "strict", "content"].iter().any(|w| set.find(Property::Contain).is_some_and(|v| has_word(styles, v, w))) || matches!(set.find(Property::ContentVisibility), Some(Value::Keyword(_)))
}

fn multicol(style: &ComputedStyle) -> bool {
    let set = style.pictures();
    set.find(Property::ColumnCount).is_some() || set.find(Property::ColumnWidth).is_some()
}

/// `contain-intrinsic-width` or `-height` in pixels, or 0.
pub fn placeholder(styles: &Styles, style: &ComputedStyle, p: Property) -> f32 {
    match style.pictures().find(p) {
        Some(Value::Length(Length::Px(x))) => x,
        Some(Value::Grid(g)) => match styles.grid(g) {
            Grid::Rare(r) => r.0.iter().find_map(|a| a.px(0.0)).unwrap_or(0.0),
            _ => 0.0,
        },
        _ => 0.0,
    }
}

/// The columns of a multi-column container whose content box is `width` wide: how many, how wide each one is, and the gap.
pub fn used(tree: &Tree, style: &ComputedStyle, width: f32) -> Option<(u32, f32, f32)> {
    let set = style.pictures();
    let count = match set.find(Property::ColumnCount) {
        Some(Value::Number(n)) => Some(n.clamp(1.0, 1000.0) as u32),
        _ => None,
    };
    let wide = match set.find(Property::ColumnWidth) {
        Some(Value::Length(Length::Px(x))) => Some(x.max(1.0)),
        _ => None,
    };
    if count.is_none() && wide.is_none() || !matches!(style.get(Property::Display), Value::Keyword(Keyword::Block | Keyword::InlineBlock | Keyword::ListItem | Keyword::FlowRoot | Keyword::TableCell)) {
        return None;
    }
    let gap = match style.get(Property::ColumnGap) {
        Value::Length(Length::Px(x)) => x,
        Value::Length(Length::Percent(p)) => p * width / 100.0,
        Value::Length(Length::Calc(i)) => tree.styles.calc_at(i, width),
        // `normal` is 1em here.
        _ => style.px(Property::FontSize),
    };
    let fits = wide.map(|w| (((width + gap) / (w + gap)).floor() as u32).clamp(1, 1000));
    let n = match (count, fits) {
        (Some(c), Some(f)) => c.min(f),
        (c, f) => c.or(f)?,
    };
    Some((n, ((width - gap * (n - 1) as f32) / n as f32).max(0.0), gap))
}

/// A piece of the content that stays in one column.
struct Row {
    top: f32,
    bottom: f32,
    /// A new column starts before it.
    forced: bool,
}

/// Lay out the content of a flow container whose style is of the group `LAYOUT`. `tall`: the height of the content box, if it is known, and the most that it can be.
#[allow(clippy::too_many_arguments)]
#[cold]
pub(crate) fn flow(cx: &mut Cx, node: NodeId, space: Space, top_open: bool, bp: Sides, here: Pos, stop: f32, next: crate::keep::Next, tall: (Option<f32>, f32)) -> Kids {
    let tree = cx.tree;
    let style = tree.style(node);
    if style.pictures().find(Property::ContentVisibility).is_some_and(|v| has_word(tree.styles, v, "hidden")) {
        cx.marker = None;
        return Kids::of(0.0, None);
    }
    let Some((n, w, gap)) = used(&tree, style, space.width) else {
        return crate::block::children(cx, node, space, top_open, bp.top, bp.left, here, stop, next);
    };
    let from = cx.out.len();
    let narrow = Space { width: w, height: space.height };
    let kids = crate::block::children(cx, node, narrow, false, bp.top, bp.left, Pos { x: bp.left, y: bp.top, strut: Strut::default() }, f32::INFINITY, crate::keep::Next::No);
    let bottom = kids.bottom();
    let spans: Vec<NodeId> = tree.children(node).filter_map(|c| match c {
        Child::Block(b) => Some(b),
        Child::Lines(..) => None,
    }).filter(|&b| tree.style(b).has(groups::LAYOUT) && tree.style(b).pictures().find(Property::ColumnSpan).is_some()).collect();
    if n == 1 && spans.is_empty() && tall.0.is_none() && tall.1 == f32::INFINITY {
        return Kids::of(bottom, kids.baseline());
    }
    let mut all = cx.out.split_off(from);
    if let Some(k) = &mut cx.keep {
        k.cut(&all);
    }
    for f in &mut all {
        f.end -= from as u32;
    }
    // The runs between the boxes that span all the columns.
    let mut y = bp.top;
    let fill = style.pictures().find(Property::ColumnFill).is_none();
    let mut at = 0;
    let mut start = 0;
    while at <= all.len() {
        let span = all.get(at).filter(|f| f.kind == Frag::Box && spans.contains(&f.node)).map(|f| f.node);
        if at == all.len() || span.is_some() {
            let end = if at == all.len() { bottom + bp.top } else { all[at].rect.y };
            if at > start {
                let limit = (tall.0.unwrap_or(f32::INFINITY).min(tall.1) - (y - bp.top)).max(1.0);
                // `column-fill: auto` with a height fills one column after the other.
                let limit = if limit == f32::INFINITY { (limit, true) } else { (limit, fill || tall.0.is_none()) };
                y += cut(cx, &all, (start, at), (n, w, gap), end, y, limit);
            }
        }
        let Some(f) = all.get(at) else { break };
        if let Some(b) = span {
            let done = crate::block::block(cx, b, space, Pos { x: bp.left, y, strut: Strut::default() });
            let r = &mut cx.out[done.fragment].rect;
            let top = done.margin_top + done.top.sum();
            r.y = y + top;
            r.x += bp.left;
            y += top + done.height + done.margin_bottom + done.bottom.sum();
            start = f.end as usize;
        }
        at = f.end as usize;
    }
    Kids::of(y - bp.top, None)
}

/// Cut the fragments `all[run]` in columns, add them to `cx.out` with the top at `y`, and give the height of the columns.
fn cut(cx: &mut Cx, all: &[Fragment], run: (usize, usize), (n, w, gap): (u32, f32, f32), end: f32, y: f32, (limit, even): (f32, bool)) -> f32 {
    let tree = cx.tree;
    // The places from the border box of the container, and the rows.
    let mut abs: Vec<(f32, f32)> = Vec::with_capacity(run.1 - run.0);
    let mut rows: Vec<Row> = Vec::new();
    let mut tops: Vec<f32> = Vec::new();
    let mut open: Vec<(usize, f32, f32)> = Vec::new();
    // Inside a box that cannot break: up to this fragment.
    let mut whole = 0;
    let mut forced = false;
    for i in run.0..run.1 {
        let f = &all[i];
        while open.last().is_some_and(|o| o.0 <= i) {
            open.pop();
        }
        let (px, py) = open.last().map_or((0.0, 0.0), |o| (o.1, o.2));
        let (x, ty) = (px + f.rect.x, py + f.rect.y);
        abs.push((x, ty));
        if f.end as usize > i + 1 {
            open.push((f.end as usize, x, ty));
        }
        if i < whole {
            continue;
        }
        let mut row = None;
        match f.kind {
            Frag::Text { .. } => {
                let style = tree.style(f.node);
                let half = Metrics::of(style).line_height(style) / 2.0;
                let mid = ty + f.rect.h / 2.0;
                row = Some((mid - half, mid + half));
            }
            Frag::Box if tree.kind(f.node) == Kind::Inline => {}
            Frag::Box => {
                let style = tree.style(f.node);
                if style.pictures().find(Property::BreakBefore).is_some_and(|v| column_break(tree, v)) {
                    forced = true;
                }
                tops.push(ty);
                let flows = crate::block::context(cx, f.node) == crate::block::Context::Flow && !tree.scrolls(f.node) && tree.kind(f.node) != Kind::Atomic && tree.doc.image(f.node).is_none();
                if !flows || style.pictures().find(Property::BreakInside).is_some() || f.end as usize == i + 1 {
                    row = Some((ty, ty + f.rect.h));
                    whole = f.end as usize;
                }
            }
            _ => {}
        }
        if let Some((a, b)) = row {
            match rows.last_mut() {
                // The same line, or a float next to it.
                Some(last) if a < last.bottom - 1.0 && !forced => {
                    last.bottom = last.bottom.max(b);
                    last.top = last.top.min(a);
                }
                _ => rows.push(Row { top: a, bottom: b, forced: std::mem::take(&mut forced) && !abs.is_empty() }),
            }
        }
        if let Frag::Box = f.kind
            && tree.style(f.node).pictures().find(Property::BreakAfter).is_some_and(|v| column_break(tree, v))
        {
            forced = true;
        }
    }
    if rows.is_empty() {
        rows.push(Row { top: y, bottom: end, forced: false });
    }
    // A column starts at the top edge of the boxes that start with the row, not in the margin above them.
    for i in 1..rows.len() {
        let (prev, top) = (rows[i - 1].bottom, rows[i].top);
        rows[i].top = tops.iter().copied().filter(|t| *t >= prev - 0.01 && *t < top).fold(top, f32::min);
    }
    let first = rows[0].top.min(tops.first().copied().unwrap_or(f32::INFINITY)).min(if run.0 == 0 { y } else { f32::INFINITY });
    rows[0].top = first;
    // The row where each column starts, for columns of the height `h`.
    let columns = |h: f32| {
        let mut starts = vec![0];
        for i in 1..rows.len() {
            if rows[i].forced || rows[i].bottom - rows[starts[starts.len() - 1]].top > h + 0.01 {
                starts.push(i);
            }
        }
        starts
    };
    let tallest = rows.iter().map(|r| r.bottom - r.top).fold(0.0, f32::max);
    let last = rows[rows.len() - 1].bottom.max(end.min(rows[rows.len() - 1].bottom + 1e4));
    let total = last - first;
    let most = (n as usize).max(1 + rows.iter().filter(|r| r.forced).count());
    let mut h = limit;
    if even {
        let (mut lo, mut hi) = (tallest.max(total / n as f32 - 1.0).min(total), total);
        if columns(lo).len() <= most {
            hi = lo;
        }
        while hi - lo > 0.5 {
            let mid = (lo + hi) / 2.0;
            if columns(mid).len() <= most { hi = mid } else { lo = mid }
        }
        h = hi.min(limit);
    }
    let starts = columns(h);
    let mut height = 0.0f32;
    for (k, &s) in starts.iter().enumerate() {
        let from = if k == 0 { f32::NEG_INFINITY } else { rows[s].top };
        let to = starts.get(k + 1).map_or(f32::INFINITY, |&e| rows[e].top);
        let top = rows[s].top;
        let used = starts.get(k + 1).map_or(last, |&e| rows[e - 1].bottom) - top;
        height = height.max(used);
        copy(cx, all, run, &abs, (from, to), (k as f32 * (w + gap), y - top), starts.get(k + 1).map(|_| top + used));
    }
    if even { height } else { limit }
}

fn column_break(tree: Tree, v: Value) -> bool {
    ["column", "always", "all", "page", "left", "right", "recto", "verso"].iter().any(|w| has_word(tree.styles, v, w))
}

/// Add the fragments that start between `from` and `to` to `cx.out`, moved by `dx`, `dy`. A box that starts before `from` or ends after `to` is cut.
fn copy(cx: &mut Cx, all: &[Fragment], run: (usize, usize), abs: &[(f32, f32)], (from, to): (f32, f32), (dx, dy): (f32, f32), end: Option<f32>) {
    // The open copies: the end in `all`, the place in `cx.out`, and the corner.
    let mut open: Vec<(usize, usize, f32, f32)> = Vec::new();
    let base = cx.out.len();
    for i in run.0..run.1 {
        while let Some(&(e, at, ..)) = open.last()
            && e <= i
        {
            cx.out[at].end = cx.out.len() as u32;
            open.pop();
        }
        let f = &all[i];
        let (x, top) = abs[i - run.0];
        let holds = f.end as usize > i + 1;
        // Half a pixel: the top of a letter is not the top of its line.
        let mid = if let Frag::Text { .. } = f.kind { top + f.rect.h / 2.0 } else { top + 0.01 };
        let inside = mid >= from && mid < to;
        // A box that started in a column before, and goes on in this one.
        let goes_on = holds && top < from && top + f.rect.h > from + 0.01;
        if !inside && !goes_on {
            continue;
        }
        let y0 = if goes_on { from } else { top };
        let mut y1 = top + f.rect.h;
        if let Some(e) = end.filter(|&e| holds && y1 > e) {
            y1 = if y1 > to { e.max(y0) } else { y1 };
        }
        let (px, py) = open.last().map_or((0.0, 0.0), |o| (o.2, o.3));
        let (nx, ny) = (x + dx, y0 + dy);
        let at = cx.out.len();
        cx.out.push(Fragment { rect: Rect { x: nx - px, y: ny - py, w: f.rect.w, h: y1 - y0 }, end: at as u32 + 1, ..*f });
        if holds {
            open.push((f.end as usize, at, nx, ny));
        }
    }
    while let Some((_, at, ..)) = open.pop() {
        cx.out[at].end = cx.out.len() as u32;
    }
    debug_assert!(cx.out[base..].iter().all(|f| f.end as usize <= cx.out.len()));
}
