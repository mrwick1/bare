//! Intrinsic widths: how wide a box wants to be, from its content alone. An inline-block with `width: auto` needs them
//! ("shrink to fit", CSS 2.1 10.3.9): it is as wide as its content on one line (the max-content width), but not wider than
//! the line it sits in, and never narrower than its longest word (the min-content width).
//!
//! Chrome computes them in a separate pass over the subtree (`ComputeMinMaxSizes`) and keeps them on each `LayoutBox`
//! until the content changes. We keep them for the layout that runs, in `Cx::sizes`, only for an inline-block that is
//! measured inside another one: layout asks for its sizes again when it lays it out. So an inline-block inside an
//! inline-block inside ... is measured once, not once for each level above it. An inline-block that is not inside
//! another one is measured once anyway, and is not kept: a page with 2,000,000 of them took 1,105 ms with all of them
//! kept, and 806 ms without (and 298 MB against 216 MB at the peak).

use crate::Cx;
use crate::breaks::{self, Point, Run};
use crate::text::Wrap;
use crate::block::{Context, MAX_DEPTH, border_padding, resolve};
use crate::boxes::Child;
use crate::font::{self, Metrics};
use crate::inline::{Event, Events};
use crate::text::{self, Flow, Piece, Transform, WhiteSpace};
use bare_css::values::{Keyword, Property, Value};
use bare_html::dom::{NodeData, NodeId};

/// The min-content and max-content widths of the content box of a block container.
pub fn sizes(cx: &mut Cx, node: NodeId) -> (f32, f32) {
    if cx.flows.is_some()
        && let Some(sizes) = crate::flow::sizes(cx, node)
    {
        return sizes;
    }
    // A form control with a text line has a width of its own (`controls.rs`).
    if let Some((c, (w, _))) = crate::controls::of(&cx.tree, node).and_then(|c| Some((c, crate::controls::size(&cx.tree, node, c)?))) {
        // The text of a textarea with `field-sizing: content` wraps.
        let min = if c == crate::controls::Control::TextArea && crate::controls::fits(cx.tree.style(node)) { crate::controls::fitted_min(&cx.tree, node) } else { w };
        return (min, w);
    }
    if cx.tree.doc.image(node).is_some()
        && let Some(w) = crate::block::picture_width(cx, node, (None, block_height(cx, node)))
    {
        return (w, w);
    }
    if let Some(w) = crate::block::ratio_width(cx, cx.tree.style(node), None, 0.0) {
        return (w, w);
    }
    if let Some(&known) = cx.sizes.get(&(node.index() as u32)) {
        return known;
    }
    if cx.depth >= MAX_DEPTH {
        return (0.0, 0.0);
    }
    if cx.keep.is_some() && cx.flows.is_none() {
        return cx.kept_sizes(node);
    }
    measure(cx, node)
}

/// `sizes` from the content.
pub(crate) fn measure(cx: &mut Cx, node: NodeId) -> (f32, f32) {
    let style = cx.tree.style(node);
    let rare = style.has(bare_css::rare::groups::LAYOUT);
    if rare && crate::columns::size_contained(cx.tree.styles, style).0 {
        let w = crate::columns::placeholder(cx.tree.styles, style, Property::ContainIntrinsicWidth);
        return (w, w);
    }
    cx.depth += 1;
    cx.measuring += 1;
    let tree = cx.tree;
    let (mut min, mut max) = match crate::block::context(cx, node) {
        Context::Flow => flow(cx, node),
        Context::Flex => crate::flex::sizes(cx, node),
        Context::Grid => crate::grid::sizes(cx, node),
        Context::Table => crate::table::sizes(cx, node),
    };
    cx.depth -= 1;
    cx.measuring -= 1;
    if rare && let Some((n, w, gap)) = crate::columns::used(&tree, style, 0.0) {
        // `column-width` alone asks for one column of that width.
        let gaps = gap * (n - 1) as f32;
        let one = match style.pictures().find(Property::ColumnWidth) {
            Some(Value::Length(bare_css::values::Length::Px(x))) => x,
            _ => w,
        };
        (min, max) = (min * n as f32 + gaps, max.max(one) * n as f32 + gaps);
    }
    // A scrollbar that is always there takes room in the content box. An `auto` one is not known yet: layout adds it.
    if tree.overflow(node).1 == Keyword::Scroll {
        let bar = tree.bar(node);
        min += bar;
        max += bar;
    }
    // A flex item too: each flex container measures its items, so nested rows would measure the same content once for
    // each level above it.
    if (cx.measuring > 0 && (matches!(tree.kind(node), crate::boxes::Kind::Atomic | crate::boxes::Kind::Float) || tree.is_flex_or_grid(tree.box_parent(node))))
        || crate::block::context(cx, node) == Context::Table
    {
        // A table is kept always: its own layout asks for the sizes again, and so do the cells that hold it.
        cx.sizes.insert(node.index() as u32, (min, max));
    }
    (min, max)
}

/// The height of the block around a picture with a percent height, if it is a length.
fn block_height(cx: &Cx, node: NodeId) -> Option<f32> {
    let tree = cx.tree;
    let known = |n| resolve(cx, tree.style(n).get(Property::Height), None);
    if matches!(tree.style(node).get(Property::Height), Value::Keyword(_)) || known(node).is_some() {
        return None;
    }
    let mut at = tree.box_parent(node)?;
    while tree.kind(at) == crate::boxes::Kind::Inline {
        at = tree.box_parent(at)?;
    }
    let style = tree.style(at);
    let bp = if style.get(Property::BoxSizing) == Value::Keyword(Keyword::BorderBox) {
        let (border, padding) = border_padding(cx, style, 0.0);
        border.vertical() + padding.vertical()
    } else {
        0.0
    };
    known(at).map(|h| (h - bp).max(0.0))
}

/// The min-content and max-content widths of the content of a block container laid out as blocks and lines: the widest
/// of its children.
pub(crate) fn flow(cx: &mut Cx, node: NodeId) -> (f32, f32) {
    let tree = cx.tree;
    let (mut min, mut max) = (0.0f32, 0.0f32);
    for child in tree.children(node) {
        let (a, b) = match child {
            Child::Block(b) => outer(cx, b),
            Child::Lines(first, last) => lines(cx, first, last),
        };
        min = min.max(a);
        max = max.max(b);
    }
    (min, max)
}

/// A picture with a percent width can be as small as its container (CSS Sizing 3, "compressible").
#[inline(never)]
fn percent_wide(cx: &Cx, style: &bare_css::cascade::ComputedStyle) -> bool {
    [Property::Width, Property::MaxWidth].into_iter().any(|p| !matches!(style.get(p), Value::Keyword(_)) && resolve(cx, style.get(p), None).is_none())
}

/// The min-content and max-content widths of the margin box of a block or an inline-block. A percent counts as 0: it
/// depends on the width that we are trying to find.
pub(crate) fn outer(cx: &mut Cx, node: NodeId) -> (f32, f32) {
    let style = cx.tree.style(node);
    let (border, padding) = border_padding(cx, style, 0.0);
    let bp = border.horizontal() + padding.horizontal();
    let margin = |p| resolve(cx, style.get(p), Some(0.0)).unwrap_or(0.0);
    let margins = margin(Property::MarginLeft) + margin(Property::MarginRight);
    let border_box = style.get(Property::BoxSizing) == Value::Keyword(Keyword::BorderBox);
    let content = |v: f32| if border_box { (v - bp).max(0.0) } else { v };
    let (mut min, mut max) = match resolve(cx, style.get(Property::Width), None).map(content) {
        Some(w) => (w, w),
        None => {
            let (min, max) = sizes(cx, node);
            match style.get(Property::Width) {
                Value::Keyword(Keyword::MinContent) => (min, min),
                Value::Keyword(Keyword::MaxContent) => (max, max),
                _ => (min, max),
            }
        }
    };
    if let Some(hi) = resolve(cx, style.get(Property::MaxWidth), None).map(content) {
        (min, max) = (min.min(hi), max.min(hi));
    }
    if let Some(lo) = resolve(cx, style.get(Property::MinWidth), None).map(content) {
        (min, max) = (min.max(lo), max.max(lo));
    }
    if cx.tree.doc.image(node).is_some() && percent_wide(cx, style) {
        min = 0.0;
    }
    (min + bp + margins, max + bp + margins)
}

/// The min-content and max-content widths of a run of inline content: its longest unit that cannot break, and its
/// longest line if it only breaks where it must (`<br>`, a kept newline).
pub(crate) fn lines(cx: &mut Cx, first: NodeId, last: NodeId) -> (f32, f32) {
    let tree = cx.tree;
    if tree.styles.wrapping() && Events::new(&tree, first, last).any(|event| match event {
        Event::Text(node) => { let style = tree.style(node); Wrap::of(style, WhiteSpace::of(style)).min_content() }
        _ => false,
    }) { lines_with::<true, true>(cx, first, last) } else if crate::web::any() { lines_with::<false, true>(cx, first, last) } else { lines_with::<false, false>(cx, first, last) }
}

fn lines_with<const BREAKS: bool, const WEB: bool>(cx: &mut Cx, first: NodeId, last: NodeId) -> (f32, f32) {
    let tree = cx.tree;
    let (mut min, mut max) = (0.0f32, 0.0f32);
    // `tail`: the space at the end of `unit`, when it collapses and does not wrap. It goes at the end of a line, as `hang` does.
    let (mut unit, mut line, mut hang, mut tail) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    // `text-indent` is on the first line.
    if tree.used & bare_css::rare::groups::FLOW != 0
        && let Some(p) = tree.box_parent(first)
        && tree.style(p).has(bare_css::rare::groups::FLOW)
    {
        unit = crate::inline::Indent::of(tree.styles, tree.style(p), 0.0).amount;
        line = unit;
    }
    let mut flow = Flow::new();
    let mut before_text = "";
    // The widths at the end of the last text, before they were rounded: the next text can move that end (`Joint`).
    let mut joint = text::Joint::default();
    let mut loose = (0.0f32, 0.0f32);
    // The edges of the boxes that opened after the last text.
    let mut opened = 0.0f32;
    let mut runs = Vec::<Run<'_>>::new();
    let mut before = None;
    let mut word_start = true;
    // The last thing is in text that does not wrap (`Breaker::tied`).
    let mut tied = false;
    let minimum = |runs: &[Run<'_>], total: f32, start: bool| {
        if BREAKS && runs.iter().any(|run| run.policy.min_content()) { breaks::minimum(runs, total, start) } else { total }
    };
    if tree.used & bare_css::rare::groups::LIST != 0
        && let Some(item) = tree.box_parent(first)
        && let Some(w) = crate::inline::inside_room(cx, item, first)
    {
        line += w;
        tied = !WhiteSpace::of(tree.style(item)).wrap;
        // A line may break after the marker.
        if tied { unit += w } else { min = w }
    }
    for event in Events::new(&tree, first, last) {
        match event {
            Event::Text(node) => {
                let NodeData::Text(span) = *tree.doc.data(node) else { continue };
                let style = tree.style(node);
                let (ws, transform, m) = (WhiteSpace::of(style), Transform::of(style), Metrics::of(style));
                let text = tree.doc.text(span);
                let sp = font::spacing(tree.styles.spaced(), style);
                let spaced = sp != (0.0, 0.0);
                if BREAKS && runs.is_empty() { word_start = flow.after_space; }
                let template = Run { item:0, start:0, text:"", x:0.0, before:Point {item:0, byte:None, x:0.0}, metrics:m, transform, spacing:sp, tab:if BREAKS { font::tab(style, &m, sp) } else { 0.0 },
                    policy:if BREAKS { Wrap::of(style, ws) } else { Wrap::Normal } };
                let px = m.scale();
                let before_node = std::mem::replace(&mut before_text, text);
                if let Some((kern, space)) = joint.before(text, &m, ws, transform, &flow) {
                    line = font::lu_up(loose.1 + kern);
                    if space && hang != 0.0 { hang += kern } else { unit = font::lu_up(loose.0 + kern) }
                }
                if ws.wrap && (tied || !flow.after_space && text::breaks(before_node, text)) {
                    min = min.max(minimum(&runs, unit - opened - tail, word_start));
                    tail = 0.0;
                    unit = opened;
                    if BREAKS { runs.clear(); before = None; word_start = false; }
                }
                opened = 0.0;
                tied = !ws.wrap;
                // With web fonts: where the text of the line and of the unit start (the byte and the place), and where they end, without and
                // with the space at the end.
                let web = WEB && crate::web::any() && m.face.chain().is_some();
                let (mut lead, mut word, mut ends) = (Some((u32::MAX, line)), Some((u32::MAX, unit)), (0, 0));
                for piece in text::pieces(text, ws, transform, m.face, &mut flow) {
                    if web {
                        let place = |at: &mut Option<(u32, f32)>, start: u32| if let Some(a) = at && a.0 == u32::MAX { a.0 = start };
                        match piece {
                            Piece::Word { start, end, .. } | Piece::Part { start, end, .. } => {
                                place(&mut lead, start);
                                place(&mut word, start);
                                ends = (end, end);
                                if let Piece::Part { .. } = piece { word = Some((u32::MAX, 0.0)) }
                            }
                            Piece::Space { start, end, .. } => {
                                place(&mut lead, start);
                                if ws.wrap { word = Some((u32::MAX, 0.0)) } else { place(&mut word, start) }
                                ends = (start, end);
                            }
                            Piece::Tab { .. } => (lead, word) = (None, None),
                            Piece::Newline { .. } => (lead, word) = (Some((u32::MAX, 0.0)), Some((u32::MAX, 0.0))),
                        }
                    }
                    match piece {
                        Piece::Word { start, end, width } | Piece::Part { start, end, width } => {
                            let w = px(width) + if spaced { font::extra(&text[start as usize..end as usize], sp) } else { 0.0 };
                            if BREAKS {
                                runs.push(Run {item:runs.len(), start, text:&text[start as usize..end as usize], x:unit,
                                    before:before.take().unwrap_or(Point {item:runs.len(), byte:Some(start), x:unit}), ..template});
                            }
                            unit += w;
                            line += w;
                            (hang, tail) = (0.0, 0.0);
                            if let Piece::Part { .. } = piece {
                                min = min.max(minimum(&runs, font::lu_up(unit), word_start));
                                unit = 0.0;
                                if BREAKS { runs.clear(); before = None; word_start = false; }
                            }
                        }
                        Piece::Space { width, .. } if ws.wrap => {
                            let w = px(width) + if spaced { font::extra_spaces(m.face, width, sp) } else { 0.0 };
                            min = min.max(minimum(&runs, unit, word_start));
                            unit = 0.0;
                            if BREAKS { runs.clear(); before = None; word_start = true; }
                            line += w;
                            (hang, tail) = (w, 0.0);
                        }
                        Piece::Space { start, end, width } => {
                            let w = px(width) + if spaced { font::extra_spaces(m.face, width, sp) } else { 0.0 };
                            if BREAKS {
                                runs.push(Run {item:runs.len(), start, text:&text[start as usize..end as usize], x:unit,
                                    before:before.take().unwrap_or(Point {item:runs.len(), byte:Some(start), x:unit}), ..template});
                            }
                            unit += w;
                            line += w;
                            tail = if ws.collapse { w } else { 0.0 };
                            hang = tail;
                        }
                        Piece::Tab { at } => {
                            let stop = font::tab(style, &m, sp);
                            let w = if stop > 0.0 { ((line / stop).floor() + 1.0) * stop - line } else { 0.0 };
                            if BREAKS {
                                runs.push(Run {item:runs.len(), start:at, text:&text[at as usize..at as usize + 1], x:unit,
                                    before:before.take().unwrap_or(Point {item:runs.len(), byte:Some(at), x:unit}), ..template});
                            }
                            unit += w;
                            line += w;
                            (hang, tail) = (0.0, 0.0);
                        }
                        Piece::Newline { .. } => {
                            min = min.max(minimum(&runs, unit - tail, word_start));
                            max = max.max(line - hang);
                            (unit, line, hang, tail) = (0.0, 0.0, 0.0, 0.0);
                            if BREAKS { runs.clear(); before = None; word_start = true; }
                        }
                    }
                }
                if spaced { joint.cut() } else { joint.after(text, &m, ws, transform, &flow) }
                loose = (unit, line);
                // Text ends on the 1/64 px grid.
                let end = |from: Option<(u32, f32)>, to: u32, px: f32| match from {
                    Some((start, x)) if web && start < to => text::end_of(&tree, node, (start, to), x, px - x),
                    _ => font::lu_up(px),
                };
                (unit, line) = (end(word, ends.1, unit), end(lead, ends.1, line));
                // Without the space at its end, the text ends on the grid too.
                if hang != 0.0 { hang = line - end(lead, ends.0, loose.1 - hang); }
                if tail != 0.0 { tail = unit - end(word, ends.0, loose.0 - tail); }
            }
            Event::Open(node) | Event::Close(node) => {
                let style = tree.style(node);
                if matches!(event, Event::Open(_)) && tree.is_wbr(node) && WhiteSpace::of(style).wrap {
                    min = min.max(minimum(&runs, unit - opened, word_start));
                    unit = opened;
                    joint.cut();
                    if BREAKS { runs.clear(); before = None; word_start = false; }
                }
                let (border, padding) = border_padding(cx, style, 0.0);
                let (m, b, p) = if matches!(event, Event::Open(_)) {
                    (Property::MarginLeft, border.left, padding.left)
                } else {
                    (Property::MarginRight, border.right, padding.right)
                };
                if BREAKS && matches!(event, Event::Open(_)) && before.is_none() {
                    before = Some(Point {item:runs.len(), byte:None, x:unit});
                }
                let edge = resolve(cx, style.get(m), Some(0.0)).unwrap_or(0.0) + b + p;
                unit += edge;
                line += edge;
                if edge != 0.0 || !matches!(style.get(Property::VerticalAlign), Value::Keyword(Keyword::Baseline)) || joint.open() && tree.isolates(node) {
                    joint.cut();
                }
                opened = if matches!(event, Event::Open(_)) { opened + edge } else { 0.0 };
            }
            // Out of the flow: it adds nothing to the widths around it.
            Event::OutOfFlow(_) => joint.cut(),
            Event::Float(node) => {
                joint.cut();
                // A float is not a break opportunity. On one line it adds its width; it never fits in less than its own min.
                let (a, b) = outer(cx, node);
                min = min.max(a);
                line += b;
            }
            Event::Atomic(node) => {
                joint.cut();
                let wraps = tree.box_parent(node).is_none_or(|p| WhiteSpace::of(tree.style(p)).wrap);
                if wraps || !tied {
                    min = min.max(minimum(&runs, unit - tail, word_start));
                    unit = 0.0;
                    if BREAKS { runs.clear(); before = None; word_start = false; }
                }
                tied = !wraps;
                let (a, b) = outer(cx, node);
                if wraps { min = min.max(a) } else { unit += a }
                line += b;
                (hang, tail) = (0.0, 0.0);
                flow.after_space = false;
            }
            Event::Break(_) | Event::Block(_) => {
                joint.cut();
                min = min.max(minimum(&runs, unit - tail, word_start));
                max = max.max(line - hang);
                (unit, line, hang, tail) = (0.0, 0.0, 0.0, 0.0);
                flow = Flow::new();
                if BREAKS { runs.clear(); before = None; word_start = true; }
                if let Event::Block(node) = event {
                    let (a, b) = outer(cx, node);
                    min = min.max(a);
                    max = max.max(b);
                }
            }
        }
    }
    (font::lu_up(min.max(minimum(&runs, unit - tail, word_start))), font::lu_up(max.max(line - hang)))
}
