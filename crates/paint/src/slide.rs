//! The items of a box that a transform moves by a part of a pixel (`Item::PushSlide`), as in Chrome: the box goes to whole pixels first, then it moves
//! with all that it holds. So the edges of its shapes and pictures are between two pixels, and cover them in part. Text moves in x only, and goes to
//! the nearest pixel in y. A blurred shadow does not move, and neither do the tiles of a picture that repeats.

use crate::canvas::{Canvas, IRect, Rim, Shape};
use crate::display::Item;
use crate::gradient::Edge;
use crate::layer::{Layer, Part};
use crate::round::reach;
use crate::{State, dev, moved};

/// Draw `item`, that has `next` after it, moved by `st.slide`. An item comes back when the usual code can draw it.
#[cold]
pub(crate) fn draw(st: &mut State, canvas: &mut Canvas, item: Item, next: Option<&Item>, off: (i32, i32), clip: IRect) -> Option<Item> {
    let (list, s, by) = (st.list, st.scale, st.slide);
    let at = |r: IRect| moved(&Shape::square(dev(r, s)), off);
    let grown = |r: IRect| IRect { x0: r.x0 - 1, y0: r.y0 - 1, x1: r.x1 + 1, y1: r.y1 + 1 };
    // To the pixels of the canvas, for `Stroke` and `Poly`.
    let points = |from: u32, n: u32| -> Vec<(f32, f32)> {
        list.points[from as usize..(from + n) as usize].iter().map(|&(x, y)| (x * s + off.0 as f32 + by.0, y * s + off.1 as f32 + by.1)).collect()
    };
    match item {
        Item::Rect { r, color } => canvas.fill_shape(&at(r), color, clip),
        Item::Edge { r, color, cov } => canvas.fill_shape(&at(r), color & 0xff_ffff | ((color >> 24) * u32::from(cov) / 255) << 24, clip),
        Item::Text { x, baseline, size, color, at, len, face } => return Some(Item::Text { x: x + by.0 / s, baseline: baseline + (by.1 / s + 0.5).floor() as i32, size, color, at, len, face }),
        Item::Stroke { at, n, width, color } => canvas.stroke(&points(at, n), width * s, color, clip),
        Item::Poly { at, n, color, evenodd } => canvas.fill_poly_rule(&points(at, n), evenodd, color, clip),
        Item::Path { at, n, color, how } => {
            let mut segs = list.segs[at as usize..(at + n) as usize].to_vec();
            let own = how.placed(segs.len());
            segs[..own].iter_mut().for_each(|g| g.each(|p| *p = (p.0 + by.0 / s, p.1 + by.1 / s)));
            canvas.draw_path(&segs, how, color, off, s, clip);
        }
        Item::Image { r, at: k } if s == 1.0 => {
            let ((w, h, px), sharp, _) = &list.images[k as usize];
            let to = at(r);
            let size = ((r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32);
            if *sharp || size.0 == 0 || size.1 == 0 {
                return Some(item);
            }
            let part = Part { k: [f64::from(*w) / f64::from(size.0), f64::from(*h) / f64::from(size.1)], from: [0.0; 2] };
            let l = Layer { bitmap: (*w, *h, px.clone()), tile: size, origin: (r.x0, r.y0), repeat: (false, false), color: 0, part: Some(part) };
            cut(st, canvas, &to, clip, |st, canvas| canvas.draw_layer(to.r, clip, off, &l, st.scaled));
        }
        Item::Layer { r, at: k } if s == 1.0 => {
            let l = &list.layers[k as usize];
            let tile = IRect { x0: l.origin.0, y0: l.origin.1, x1: l.origin.0 + l.tile.0 as i32, y1: l.origin.1 + l.tile.1 as i32 };
            let shown = r.intersect(tile);
            let one = l.part.is_none() && (shown == r || l.repeat == (false, false)) && !shown.is_empty();
            let made = one.then(|| {
                let k = [f64::from(l.bitmap.0) / f64::from(l.tile.0), f64::from(l.bitmap.1) / f64::from(l.tile.1)];
                Layer { part: Some(Part { k, from: [f64::from(shown.x0 - tile.x0) * k[0], f64::from(shown.y0 - tile.y0) * k[1]] }), ..l.clone() }
            });
            let to = at(if one { shown } else { r });
            cut(st, canvas, &to, clip, |st, canvas| canvas.draw_layer(to.r, clip, off, made.as_ref().unwrap_or(l), st.scaled));
        }
        Item::Gradient { r, at: k } if s == 1.0 => {
            let g = &list.gradients[k as usize];
            let to = at(r);
            if let Some((from, n, how)) = g.path {
                let mut segs = list.segs[from as usize..(from + n) as usize].to_vec();
                let own = how.placed(segs.len());
                segs[..own].iter_mut().for_each(|g| g.each(|p| *p = (p.0 + by.0, p.1 + by.1)));
                if let Some(c) = canvas.cover_path(&segs, how, off, s, clip, false) {
                    canvas.draw_gradient(reach(to.r, by), clip, off, s, &g.slid(r, by), &list.ramp, Edge::Cover(&c), st.row);
                }
                return None;
            }
            let edge = if g.shape == u32::MAX { to } else { moved(&list.shapes[g.shape as usize], off) };
            let g = g.slid(r, by);
            let ramp = &list.ramp;
            cut(st, canvas, &edge, clip, |st, canvas| canvas.draw_gradient(reach(to.r, by), clip, off, s, &g, ramp, Edge::Box, st.row));
        }
        Item::PushClip(r) => {
            let sh = at(r);
            let seen = reach(sh.r, by).intersect(clip);
            st.clips.push(seen);
            // A round clip right inside cuts the same edges.
            let r = if matches!(next, Some(Item::PushRound(_) | Item::PushEdge(_))) { IRect { x0: 0, y0: 0, x1: 0, y1: 0 } } else { seen.intersect(canvas.bounds()) };
            st.rounds.push((r, sh, st.saved.len(), Rim::Each));
            if !r.is_empty() {
                canvas.save(r, st.saved);
            }
        }
        Item::PopClip => {
            let (r, sh, from, _) = st.rounds.pop().expect("a clip is open");
            if !r.is_empty() {
                canvas.restore_outside((r, r), &st.saved[from..], &sh, Rim::Each);
            }
            st.saved.truncate(from);
            st.clips.pop();
        }
        Item::PushLayer { r, alpha } => return Some(Item::PushLayer { r: grown(r), alpha }),
        Item::PushEffect { r, at, len } => return Some(Item::PushEffect { r: grown(r), at, len }),
        _ => return Some(item),
    }
    None
}

/// Draw with `paint`, and take away what is outside `shape` after the move.
fn cut(st: &mut State, canvas: &mut Canvas, shape: &Shape, clip: IRect, paint: impl FnOnce(&mut State, &mut Canvas)) {
    let r = reach(shape.r, canvas.by).intersect(clip).intersect(canvas.bounds());
    if r.is_empty() {
        return;
    }
    let from = st.saved.len();
    canvas.save(r, st.saved);
    paint(st, canvas);
    canvas.restore_outside((r, r), &st.saved[from..], shape, Rim::Slid);
    st.saved.truncate(from);
}
