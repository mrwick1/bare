//! `shape-outside` and `shape-margin` (CSS Shapes 1): the lines next to a float follow a shape and not the box of the float.
//!
//! The shape becomes rows of at least one pixel. Each row has the part of the float that no line may enter. `Floats` keeps the rows in a
//! list of steps of its own, only for lines: other floats and blocks still go around the box. A page with no shape has no such list.

use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::grid::Grid;
use bare_css::rare::Atom;
use bare_css::shapes::{Boxes, outline};
use bare_css::values::{Length, Property, Value};
use crate::fragment::Rect;

/// The boxes of a border box at `r`, for a shape.
pub fn boxes_of(r: Rect, style: &ComputedStyle) -> Boxes {
    let w = |p| style.px(p).max(0.0);
    let border = [r.x, r.y, r.x + r.w, r.y + r.h];
    let cut = |b: [f32; 4], [t, r, bo, l]: [f32; 4]| [b[0] + l, b[1] + t, b[2] - r, b[3] - bo];
    let padding = cut(border, [Property::BorderTopWidth, Property::BorderRightWidth, Property::BorderBottomWidth, Property::BorderLeftWidth].map(w));
    let content = cut(padding, [Property::PaddingTop, Property::PaddingRight, Property::PaddingBottom, Property::PaddingLeft].map(w));
    let margin = cut(border, [Property::MarginTop, Property::MarginRight, Property::MarginBottom, Property::MarginLeft].map(|p| -style.px(p)));
    Boxes { border, padding, content, margin }
}

/// The rows of a shape, from the top-left corner of the margin box: `(left, right)` of each. A row that the shape does not reach has no width.
#[derive(Debug)]
pub struct Rows {
    pub step: f32,
    pub ends: Vec<(f32, f32)>,
}

/// The most rows of one shape. A taller float has thicker rows.
const MOST: f32 = 1000.0;
const NOTHING: (f32, f32) = (f32::INFINITY, f32::NEG_INFINITY);

/// The shape of a float whose border box is `r` in a margin box of `w` by `h`. `None`: the box is the shape.
#[cold]
pub fn rows(styles: &Styles, style: &ComputedStyle, r: Rect, (w, h): (f32, f32)) -> Option<Rows> {
    let set = style.pictures();
    let word;
    let list = match set.find(Property::ShapeOutside)? {
        Value::Keyword(k) => {
            word = [Atom::Word(k.name().into())];
            &word[..]
        }
        Value::Grid(g) => match styles.grid(g) {
            Grid::Rare(r) => &r.0,
            _ => return None,
        },
        _ => return None,
    };
    let boxes = boxes_of(r, style);
    let shape = outline(list, &boxes, boxes.margin)?;
    let step = (h / MOST).max(1.0);
    let count = (h / step).ceil().max(0.0) as usize;
    let mut ends = vec![NOTHING; count];
    for sub in &shape.subs {
        for (i, &a) in sub.pts.iter().enumerate() {
            let b = sub.pts[(i + 1) % sub.pts.len()];
            let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
            if b.1 < 0.0 || a.1 > h || ![a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()) {
                continue;
            }
            let x = |y: f32| if b.1 - a.1 < 1e-6 { a.0 } else { a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1)).clamp(0.0, 1.0) };
            for (k, row) in ends.iter_mut().enumerate().take((b.1 / step).ceil() as usize + 1).skip((a.1.max(0.0) / step) as usize) {
                let (top, bottom) = (k as f32 * step, (k + 1) as f32 * step);
                if bottom <= a.1 || top >= b.1 {
                    // A flat edge on the border of two rows is in neither.
                    continue;
                }
                let (p, q) = (x(top), x(bottom));
                *row = (row.0.min(p).min(q), row.1.max(p).max(q));
            }
        }
    }
    if let Some(Value::Length(Length::Px(m))) = set.find(Property::ShapeMargin)
        && m > 0.0
    {
        let reach = (m / step).ceil() as usize;
        let at = |d: usize| (m * m - (d.saturating_sub(1) as f32 * step).powi(2)).max(0.0).sqrt();
        ends = (0..count)
            .map(|k| {
                (k.saturating_sub(reach)..(k + reach + 1).min(count)).filter(|&j| ends[j].0 <= ends[j].1).fold(NOTHING, |b, j| {
                    let more = at(k.abs_diff(j));
                    (b.0.min(ends[j].0 - more), b.1.max(ends[j].1 + more))
                })
            })
            .collect();
    }
    // The shape does not reach out of the margin box.
    for e in &mut ends {
        *e = (e.0.max(0.0), e.1.min(w));
    }
    Some(Rows { step, ends })
}
