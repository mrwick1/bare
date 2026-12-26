//! The sizes that `@container` and the units `cqw`, `cqh` read (`bare_css::container`): the content box of each box with a `container-type`.
//! The host asks for them after a layout, and only when the rules can read them.

use crate::fragment::{Kind, Layout, Rect};
use bare_css::cascade::Styles;
use bare_css::grid::Grid;
use bare_css::rare::{Atom, groups};
use bare_css::values::{Length, Property, Value};
use bare_html::dom::{ContainerBox, Containers, Document, NodeId};

/// The containers of `layout`. A box that is not laid out is not one.
pub fn of(doc: &Document, styles: &Styles, layout: &Layout) -> Containers {
    let mut out = Containers::default();
    if !styles.any(groups::LAYOUT) {
        return out;
    }
    let rem = doc.children(doc.root()).find_map(|n| styles.style(n)).map_or(16.0, |s| s.px(Property::FontSize));
    for f in &layout.fragments {
        if f.kind != Kind::Box {
            continue;
        }
        let Some(style) = styles.style(f.node).filter(|s| s.has(groups::LAYOUT)) else { continue };
        let set = style.pictures();
        let Some(kind) = set.find(Property::ContainerType) else { continue };
        let word = |w| crate::columns::has_word(styles, kind, w);
        let axes = if word("size") { 3 } else { u8::from(word("inline-size")) };
        if axes == 0 {
            continue;
        }
        let names = match set.find(Property::ContainerName) {
            Some(Value::Keyword(k)) if k.name() != "none" => vec![Box::from(k.name())].into_boxed_slice(),
            Some(Value::Grid(g)) => match styles.grid(g) {
                Grid::Rare(r) => r.0.iter().filter_map(|a| if let Atom::Word(w) = a { Some(Box::from(&**w)) } else { None }).filter(|w: &Box<str>| &**w != "none").collect(),
                _ => Box::default(),
            },
            _ => Box::default(),
        };
        let (w, h) = content(doc, styles, layout, f.node, f.rect);
        out.entry(f.node).or_insert(ContainerBox { w, h, axes, em: style.px(Property::FontSize), rem, names });
    }
    out
}

/// The size of the content box of the box of `n`, whose border box is `r`.
fn content(doc: &Document, styles: &Styles, layout: &Layout, n: NodeId, r: Rect) -> (f32, f32) {
    let Some(style) = styles.style(n) else { return (r.w, r.h) };
    let border = |p| style.px(p).max(0.0);
    let sides = [Property::PaddingTop, Property::PaddingRight, Property::PaddingBottom, Property::PaddingLeft].map(|p| style.get(p));
    // A percent is one of the width of the box around it.
    let around = if sides.iter().any(|v| matches!(v, Value::Length(Length::Percent(_) | Length::Calc(_)))) {
        doc.flat_parent(n).and_then(|p| layout.fragments.iter().find(|f| f.node == p && f.kind == Kind::Box)).map_or(layout.view.0, |f| content(doc, styles, layout, f.node, f.rect).0)
    } else {
        0.0
    };
    let pad = sides.map(|v| match v {
        Value::Length(Length::Px(x)) => x,
        Value::Length(Length::Percent(x)) => x * around / 100.0,
        Value::Length(Length::Calc(i)) => styles.calc_at(i, around),
        _ => 0.0,
    }.max(0.0));
    let bars = layout.bars.get(&(n.index() as u32)).copied().unwrap_or_default();
    let bar = |on| if on { crate::scroll::thickness(style) } else { 0.0 };
    (
        (r.w - border(Property::BorderLeftWidth) - border(Property::BorderRightWidth) - pad[1] - pad[3] - bar(bars.0)).max(0.0),
        (r.h - border(Property::BorderTopWidth) - border(Property::BorderBottomWidth) - pad[0] - pad[2] - bar(bars.1)).max(0.0),
    )
}
