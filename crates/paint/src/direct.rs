//! A box under a matrix that holds only shapes, such as an icon that is turned: Chrome gives the outlines to Skia under the matrix, so the coverage of
//! an edge comes from its place on the page. No bitmap of the box is made. `turned` in `lib.rs` and `smooth.rs` draw all other boxes.

use crate::analytic::Seg;
use crate::canvas::{Canvas, IRect, Pixels, Shape, along, lay, premul};
use crate::display::{DisplayList, Item};
use crate::layer::{Layer, MAX_TILE};
use crate::smooth::{scale, take};
use crate::svg::{self, How};
use crate::{State, round};
use crate::gradient::{Nest, raster_tile};
use bare_css::transform::{self, Mat};
use std::rc::Rc;

/// The whole pixels that `r` goes to, for a turn or a flip.
fn turn_box(m: Mat, r: IRect) -> IRect {
    let (a, b) = (transform::apply(m, r.x0 as f32, r.y0 as f32), transform::apply(m, r.x1 as f32, r.y1 as f32));
    IRect { x0: a.0.min(b.0) as i32, y0: a.1.min(b.1) as i32, x1: a.0.max(b.0) as i32, y1: a.1.max(b.1) as i32 }
}

fn corners(r: IRect) -> [f32; 4] {
    [r.x0, r.y0, r.x1, r.y1].map(|v| v as f32)
}

fn holds(a: IRect, b: IRect) -> bool {
    a.x0 <= b.x0 && a.y0 <= b.y0 && b.x1 <= a.x1 && b.y1 <= a.y1
}

/// The box and the items of a picture of shapes that shows once.
fn picture(st: &mut State, item: Item) -> Option<(IRect, IRect, u32, Rc<DisplayList>)> {
    let (px, tile, r, room, color) = match item {
        Item::Image { r, at } => {
            let (bitmap, _, room) = &st.list.images[at as usize];
            (&bitmap.2, r, r, *room, 0)
        }
        Item::Layer { r, at } => {
            let l: &Layer = &st.list.layers[at as usize];
            let tile = IRect { x0: l.origin.0, y0: l.origin.1, x1: l.origin.0 + l.tile.0 as i32, y1: l.origin.1 + l.tile.1 as i32 };
            let once = |repeat: bool, a: i32, b: i32, c: i32, d: i32| !repeat || a <= c && d <= b;
            if l.part.is_some() || !once(l.repeat.0, tile.x0, tile.x1, r.x0, r.x1) || !once(l.repeat.1, tile.y0, tile.y1, r.y0, r.y1) {
                return None;
            }
            (&l.bitmap.2, tile, r, (l.tile.0 as f32, l.tile.1 as f32), l.color)
        }
        _ => return None,
    };
    let size = ((tile.x1 - tile.x0).max(0) as u32, (tile.y1 - tile.y0).max(0) as u32);
    if !px.is_vector() || u64::from(size.0) * u64::from(size.1) > MAX_TILE {
        return None;
    }
    Some((tile, r.intersect(tile), color, st.scaled.list(px, size, room)?))
}

/// Can `draw` draw all of `items`, which are cut by `clip`? `turn`: the matrix is a turn or a flip. A round clip has no work to do when nothing is under
/// its corners.
fn able(st: &mut State, list: &DisplayList, items: &[Item], clip: IRect, turn: bool, deep: bool) -> bool {
    let (mut clips, mut rounds) = (vec![clip], Vec::new());
    items.iter().all(|&item| {
        let clip = *clips.last().expect("the first clip stays");
        let free = |rounds: &[u32], b: IRect| rounds.iter().all(|&k| {
            let s = &list.shapes[k as usize];
            s.corners(s.r).all(|c| c.intersect(b).is_empty())
        });
        match item {
            Item::PushRound(k) => {
                rounds.push(k);
                true
            }
            Item::PopRound => rounds.pop().is_some(),
            Item::PushScroll(node) => st.view.is_none_or(|v| v.scroll.of(node) == (0.0, 0.0)),
            Item::PopScroll => true,
            Item::Path { at, n, how, .. } => {
                let segs = &list.segs[at as usize..(at + n) as usize];
                how.bounds(segs).is_none_or(|b| {
                    let b = IRect { x0: b[0] as i32, y0: b[1] as i32, x1: b[2] as i32, y1: b[3] as i32 };
                    (turn || holds(clip, b)) && free(&rounds, b)
                })
            }
            Item::Fill { shape, .. } | Item::Ring { shape, .. } => {
                let r = list.shapes[shape as usize].r;
                (turn || holds(clip, r)) && free(&rounds, r.intersect(clip))
            }
            Item::Rect { r, .. } => (turn || holds(clip, r)) && free(&rounds, r.intersect(clip)),
            Item::PushClip(r) => {
                clips.push(r.intersect(clip));
                true
            }
            Item::PopClip => {
                clips.pop();
                true
            }
            Item::Image { .. } | Item::Layer { .. } if !deep => picture(st, item).is_some_and(|(tile, r, _, own)| {
                let r = r.intersect(clip);
                if !free(&rounds, r) {
                    return false;
                }
                let r = IRect { x0: r.x0 - tile.x0, y0: r.y0 - tile.y0, x1: r.x1 - tile.x0, y1: r.y1 - tile.y0 };
                able(st, &own, &own.items, r, turn, true)
            }),
            _ => false,
        }
    })
}

/// The outline of a round box, or of the ring between it and `hole`, as Chrome gives it to Skia.
fn outline(s: &Shape, hole: Option<&Shape>) -> (Vec<Seg>, How) {
    let r = s.r;
    let (own, rad) = round::drawn(s.under, &s.rad, corners(r));
    let Some(hole) = hole.filter(|h| !h.r.is_empty()) else { return svg::round_shape(own, &rad, None) };
    let i = hole.r;
    let side = i.x0 - r.x0;
    let inner = IRect { x0: side, y0: i.y0 - r.y0, x1: i.x1 - r.x0, y1: i.y1 - r.y0 };
    let square = s.is_square() && [i.y0 - r.y0, r.x1 - i.x1, r.y1 - i.y1] == [side; 3];
    if square || round::is_stroke(&rad, inner, &hole.rad, (r.x1 - r.x0, r.y1 - r.y0)) {
        let (w, half) = (side as f32, side as f32 / 2.0);
        let mid = [own[0] + half, own[1] + half, own[2] - half, own[3] - half];
        if square {
            return (vec![Seg::Line((mid[0], mid[1]), (mid[2], mid[3])), Seg::Line((w, w), (w, w))], How::Frame);
        }
        return svg::round_shape(mid, &rad.map(|v| (v - half).max(0.0)), Some(w));
    }
    let (mut segs, _) = svg::round_shape(own, &rad, None);
    segs.extend_from_slice(&svg::round_shape(corners(i), &hole.rad, None).0[1..]);
    (segs, How::Fill { evenodd: true, convex: false, hull: true })
}

/// The outline `segs` under `m`.
fn mapped(m: Mat, segs: &[Seg], how: How) -> (Vec<Seg>, How) {
    let line = |(x, y): (f32, f32)| (m[0] * x + m[2] * y, m[1] * x + m[3] * y);
    let at = |p| {
        let (x, y) = line(p);
        (x + m[4], y + m[5])
    };
    let turn = transform::is_turn(m);
    let long = |p| {
        // `fast_len` of Skia.
        let (x, y): (f32, f32) = line(p);
        x.abs().max(y.abs()) + x.abs().min(y.abs()) * 0.5
    };
    let fill = |evenodd, convex| How::Fill { evenodd, convex, hull: false };
    let ring = |a: (f32, f32), b: (f32, f32)| {
        let p = [a, (b.0, a.1), b, (a.0, b.1)].map(at);
        (0..4).map(move |k| Seg::Line(p[k], p[(k + 1) % 4]))
    };
    let around = |segs: &[Seg]| transform::bounds(m, segs.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, s| {
        let (p, q) = (s.start(), s.end());
        [b[0].min(p.0).min(q.0), b[1].min(p.1).min(q.1), b[2].max(p.0).max(q.0), b[3].max(p.1).max(q.1)]
    }));
    match (how, segs) {
        // Skia draws a line that is at most 1 px wide on the page with no outline, and gives any other its outline first, then the matrix.
        (How::Thin { width }, _) if !turn => {
            let (a, b) = (long((width, 0.0)), long((0.0, width)));
            if a > 1.0 || b > 1.0 {
                let out = along(segs, how, width / 2.0);
                let how = fill(false, crate::analytic::is_convex(&out));
                return mapped(m, &out, how);
            }
            let (out, _) = mapped(m, segs, fill_head(how));
            (out, How::Thin { width: (a + b) / 2.0 })
        }
        (How::Frame, [Seg::Line(a, b), Seg::Line(w, _)]) if m[1] != 0.0 && m[0] != 0.0 || m[2] != 0.0 && m[3] != 0.0 => {
            let (x, y) = (w.0 / 2.0, w.1 / 2.0);
            let wide = (long((w.0, 0.0)), long((0.0, w.1)));
            if wide.0 > 1.0 || wide.1 > 1.0 {
                let outer = ring((a.0 - x, a.1 - y), (b.0 + x, b.1 + y));
                return (outer.chain(ring((a.0 + x, a.1 + y), (b.0 - x, b.1 - y))).collect(), fill(true, false));
            }
            let b4 = around(&segs[..1]);
            let mut out = vec![svg::head((b4[0], b4[1]), (b4[2], b4[3]), (0.0, 0.0))];
            out.extend(ring(*a, *b));
            (out, How::Thin { width: (wide.0 + wide.1) / 2.0 })
        }
        (How::Box | How::Frame, [Seg::Line(a, b), rest @ ..]) => {
            if m[1] != 0.0 && m[0] != 0.0 || m[2] != 0.0 && m[3] != 0.0 {
                return (ring(*a, *b).collect(), fill(false, true));
            }
            let (a, b) = (at(*a), at(*b));
            let mut out = vec![Seg::Line((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))];
            out.extend(rest.iter().map(|s| {
                let (w, h) = line(s.start());
                Seg::Line((w.abs(), h.abs()), (w.abs(), h.abs()))
            }));
            (out, how)
        }
        (_, [Seg::Cubic(a, b, by, _), rest @ ..]) if how.headed() => {
            let by = at(*by);
            let b4 = transform::bounds(m, [a.0, a.1, b.0, b.1]);
            let mut out = vec![svg::head((b4[0], b4[1]), (b4[2], b4[3]), (by.0.into(), by.1.into()))];
            out.extend(rest.iter().map(|s| {
                let mut s = *s;
                s.each(|p| *p = line(*p));
                s
            }));
            let how = turned(m, &out[1..], by, how);
            (out, how)
        }
        _ => {
            let mut out = segs.to_vec();
            out.iter_mut().for_each(|s| s.each(|p| *p = at(*p)));
            let how = turned(m, &out, (0.0, 0.0), how);
            (out, how)
        }
    }
}

/// `how` for the outline `segs`, which goes to the page with the move `by`. Skia looks again if an outline is convex, unless the matrix only moves and
/// scales it. The answer can depend on the raster tile, as in `svg::curves::convex_in_tile`.
fn turned(m: Mat, segs: &[Seg], by: (f32, f32), how: How) -> How {
    let How::Fill { evenodd, hull, .. } = how else { return how };
    if m[1] == 0.0 && m[2] == 0.0 {
        return how;
    }
    let low = segs.iter().map(Seg::end).fold((f32::MAX, f32::MAX), |l, p| (l.0.min(p.0 + by.0), l.1.min(p.1 + by.1)));
    let by = (by.0 - raster_tile(low.0 as i32) as f32, by.1 - raster_tile(low.1 as i32) as f32);
    let points: Vec<Seg> = segs
        .iter()
        .map(|&s| {
            let mut s = if let Seg::Conic(a, b, c, _) = s { Seg::Quad(a, b, c) } else { s };
            s.each(|p| *p = (p.0 + by.0, p.1 + by.1));
            s
        })
        .collect();
    let one = segs.windows(2).all(|w| w[0].end() == w[1].start());
    How::Fill { evenodd, convex: one && crate::analytic::is_convex(&points), hull }
}

/// `how` for the outline of a thin line, to give it to `mapped`.
fn fill_head(how: How) -> How {
    How::Fill { evenodd: false, convex: false, hull: how.headed() }
}

/// Draw the `body` of a box under `m`, if it holds only shapes. `home`: the corner of the box. `off` moves the page, and `clip` is on the canvas.
pub(crate) fn draw(st: &mut State, canvas: &mut Canvas, body: &[Item], (m, home): (Mat, (i32, i32)), off: (i32, i32), clip: IRect) -> bool {
    const ALL: IRect = IRect { x0: i32::MIN / 2, y0: i32::MIN / 2, x1: i32::MAX / 2, y1: i32::MAX / 2 };
    let list = st.list;
    if st.scale != 1.0 || !transform::is_flat(&m) || !able(st, list, body, ALL, transform::is_turn(m), false) {
        return false;
    }
    shapes(st, canvas, list, body, (moved(m, home), home), off, clip);
    true
}

/// `m` after a move by `(x, y)`.
fn moved(m: Mat, (x, y): (i32, i32)) -> Mat {
    transform::mul_mat(&m, &[1.0, 0.0, 0.0, 1.0, x as f32, y as f32, 0.0, 0.0, 1.0])
}

/// Draw `items`, which `m` takes to the page after `home` is taken from their places.
fn shapes(st: &mut State, canvas: &mut Canvas, list: &DisplayList, items: &[Item], (m, home): (Mat, (i32, i32)), off: (i32, i32), clip: IRect) {
    let turn = transform::is_turn(m);
    let own = |r: IRect| IRect { x0: r.x0 - home.0, y0: r.y0 - home.1, x1: r.x1 - home.0, y1: r.y1 - home.1 };
    let place = |segs: &mut [Seg], how: How| {
        let n = how.placed(segs.len());
        segs[..n].iter_mut().for_each(|s| s.each(|p| *p = (p.0 - home.0 as f32, p.1 - home.1 as f32)));
    };
    let to = |r: IRect| {
        let r = turn_box(m, own(r));
        IRect { x0: r.x0 + off.0, y0: r.y0 + off.1, x1: r.x1 + off.0, y1: r.y1 + off.1 }
    };
    let mut clips = vec![clip];
    for &item in items {
        let clip = *clips.last().expect("the first clip stays");
        match item {
            Item::Fill { shape, color } | Item::Ring { shape, color } => {
                let hole = matches!(item, Item::Ring { .. }).then(|| &list.shapes[shape as usize + 1]);
                let (mut segs, how) = outline(&list.shapes[shape as usize], hole);
                place(&mut segs, how);
                let (segs, how) = mapped(m, &segs, how);
                canvas.draw_path(&segs, how, color, off, 1.0, clip);
            }
            Item::Rect { r, color } if turn => canvas.fill(to(r).intersect(clip), color),
            Item::Rect { r, color } => {
                let r = own(r);
                let (segs, how) = mapped(m, &[Seg::Line((r.x0 as f32, r.y0 as f32), (r.x1 as f32, r.y1 as f32))], How::Box);
                canvas.draw_path(&segs, how, color, off, 1.0, clip);
            }
            Item::PushClip(r) => clips.push(if turn { to(r).intersect(clip) } else { clip }),
            Item::PopClip => {
                clips.pop();
            }
            Item::Path { at, n, color, how } => {
                let mut segs = list.segs[at as usize..(at + n) as usize].to_vec();
                place(&mut segs, how);
                let (segs, how) = mapped(m, &segs, how);
                canvas.draw_path(&segs, how, color, off, 1.0, clip);
            }
            Item::Image { .. } | Item::Layer { .. } => {
                let Some((tile, r, color, inside)) = picture(st, item) else { continue };
                let inner = (moved(m, (tile.x0 - home.0, tile.y0 - home.1)), (0, 0));
                let b = if turn { to(r) } else { crate::display::out_box(transform::bounds(m, corners(own(r)))) };
                let b = if turn { b } else { IRect { x0: b.x0 + off.0, y0: b.y0 + off.1, x1: b.x1 + off.0, y1: b.y1 + off.1 } };
                let clip = b.intersect(clip).intersect(canvas.bounds());
                if clip.is_empty() {
                    continue;
                }
                if color == 0 {
                    shapes(st, canvas, &inside, &inside.items, inner, off, clip);
                    continue;
                }
                // A mask: the color shows through the alpha of the shapes.
                let (w, h) = ((clip.x1 - clip.x0) as usize, (clip.y1 - clip.y0) as usize);
                let nest = Nest { x: canvas.nest.x + clip.x0, y: canvas.nest.y + clip.y0, ..canvas.nest };
                let pixels = Pixels::Own(take(st, w * h, 0));
                let mut sub = Canvas { width: w as u32, height: h as u32, pixels, by: (0.0, 0.0), nest, soft: Vec::new(), cut: None, far: crate::hair::ALL };
                let all = sub.bounds();
                shapes(st, &mut sub, &inside, &inside.items, inner, (off.0 - clip.x0, off.1 - clip.y0), all);
                let (px, color, cw) = (sub.pixels.into_vec(), premul(color), canvas.width as usize);
                for (row, y) in px.chunks_exact(w).zip(clip.y0 as usize..) {
                    lay(&mut canvas.pixels[y * cw + clip.x0 as usize..][..w], row.iter().map(|p| scale(color, p >> 24)));
                }
                st.spare.push(px);
            }
            _ => {}
        }
    }
}
