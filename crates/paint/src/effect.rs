//! Effects on a whole box: `filter`, `backdrop-filter`, `clip-path`, `mask-*`, `mix-blend-mode` and `background-clip: text`.
//!
//! The builder puts the items of the box between `Item::PushEffect` and `Item::PopEffect`, and the numbers in an `Effect`. A page with none of
//! these properties has no such item and never gets here.
//!
//! With only a clip the box draws on the canvas as usual, and each pixel then goes back to what was there by the part that is cut off: that needs
//! one copy of the backdrop. A box with a mask draws on the same place of the canvas, made clear first (`Canvas::open`), and goes over the copy.
//! A filter or a blend mode needs more room than what shows: `matte` draws the box in a clear bitmap.

use crate::blur::{Edge, blur};
use crate::canvas::{Canvas, IRect, Pixels, blend, lay, tint_one};
use crate::display::Item;
use crate::gradient::Nest;
use crate::smooth::{scale, take};
use crate::svg::How;
use crate::{State, items};
use bare_css::values::Keyword;

/// One step of a `filter`, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    /// Red, green, blue and alpha (0 to 1, not premultiplied) from red, green, blue, alpha and 1.
    Matrix([[f32; 5]; 4]),
    /// The standard deviation.
    Blur(f32),
    Shadow { dx: f32, dy: f32, sigma: f32, color: u32 },
}

/// One layer of `mask-*`.
#[derive(Debug, Clone, Copy)]
pub struct Mask {
    /// Its items in `DisplayList::hidden`.
    pub from: u32,
    pub to: u32,
    pub luminance: bool,
    /// How it goes with the layers below it: `Add`, `Subtract`, `Intersect` or `Exclude`.
    pub op: Keyword,
}

#[derive(Debug, Clone)]
pub struct Effect {
    pub ops: Vec<Op>,
    /// The polygons in `DisplayList::points` (from, count) that the box is cut to, and whether the even-odd rule fills them.
    pub clip: Option<(u32, u32, bool)>,
    /// The same clip as curves in `DisplayList::segs` (from, count), when it is one shape.
    pub path: Option<(u32, u32, How)>,
    /// An upright clip has its sides at the nearest whole pixels: the region of an SVG mask.
    pub hard: bool,
    /// Another box in `DisplayList::points` (from, count) that cuts what is in the effect, before the layer that `clip` cuts.
    pub soft: Option<(u32, u32)>,
    /// The bottom one first.
    pub masks: Vec<Mask>,
    pub blend: Keyword,
    /// The `opacity` of a box with a blend mode.
    pub alpha: u8,
}

impl Default for Effect {
    fn default() -> Effect {
        Effect { ops: Vec::new(), clip: None, path: None, hard: false, soft: None, masks: Vec::new(), blend: Keyword::Normal, alpha: 255 }
    }
}

/// How many pixels outside a box `ops` can paint.
pub fn reach(ops: &[Op]) -> f32 {
    ops.iter().map(|o| match *o {
        Op::Matrix(_) => 0.0,
        Op::Blur(s) => s * 3.0,
        Op::Shadow { dx, dy, sigma, .. } => dx.abs().max(dy.abs()) + sigma * 3.0,
    }).sum()
}

/// The pixels of `body` in `r` (canvas pixels), premultiplied, with their alpha. The clips and the round clips that are open around do not count.
/// `nest`: the one of the canvas (`Canvas::nest`).
fn matte(st: &mut State, body: &[Item], r: IRect, off: (i32, i32), nest: Nest) -> Vec<u32> {
    let n = (r.x1 - r.x0) as usize * (r.y1 - r.y0) as usize;
    let mut sub = Canvas { width: (r.x1 - r.x0) as u32, height: (r.y1 - r.y0) as u32, pixels: Pixels::Own(take(st, n, 0)), by: (0.0, 0.0), nest, soft: Vec::new(), cut: None, far: crate::hair::ALL };
    let rounds = std::mem::take(st.rounds);
    let base = st.base;
    st.base = (base.0 - r.x0, base.1 - r.y0);
    st.clips.push(sub.bounds());
    items(st, &mut sub, body, (off.0 - r.x0, off.1 - r.y0));
    st.clips.pop();
    st.base = base;
    *st.rounds = rounds;
    sub.pixels.into_vec()
}

impl Effect {
    /// Does it only cut what it holds?
    fn is_clip(&self) -> bool {
        self.clip.is_some() && !self.hard && self.soft.is_none() && self.ops.is_empty() && self.masks.is_empty() && self.blend == Keyword::Normal
    }
}

/// Is the item a shape, or a clip around shapes? `Canvas::cut` cuts these.
pub(crate) fn is_shape(list: &crate::DisplayList, item: &Item) -> bool {
    match item {
        Item::Path { .. } | Item::PopEffect => true,
        Item::Gradient { at, .. } => list.gradients[*at as usize].path.is_some(),
        Item::PushEffect { at, .. } => {
            let e = &list.effects[*at as usize];
            e.is_clip() && e.path.is_some()
        }
        _ => false,
    }
}

/// Draw the box `r` (page pixels) with the effect `k`.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(crate) fn draw(st: &mut State, canvas: &mut Canvas, body: &[Item], r: IRect, k: u32, off: (i32, i32), clip: IRect) {
    let (list, s) = (st.list, st.scale);
    let e = &list.effects[k as usize];
    let grow = |r: IRect, by: i32| IRect { x0: r.x0 - by, y0: r.y0 - by, x1: r.x1 + by, y1: r.y1 + by };
    let out = (reach(&e.ops) * s).ceil().min(4096.0) as i32;
    let dev = crate::dev(r, s);
    let own = IRect { x0: dev.x0 + off.0, y0: dev.y0 + off.1, x1: dev.x1 + off.0, y1: dev.y1 + off.1 };
    let mut seen = grow(own, out).intersect(clip).intersect(canvas.bounds());
    let cut = e.clip.filter(|_| !e.hard).map(|(at, n, _)| (at, n)).or(e.soft).map(|at| clip_of(list, at, false, s, off));
    if let Some((_, Some((to, _)))) = cut {
        seen = seen.intersect(to);
    }
    if seen.is_empty() {
        return;
    }
    let w = (seen.x1 - seen.x0) as usize;
    let stride = canvas.width as usize;
    if e.is_clip() {
        // A clip along whole pixels has cut `seen`.
        let whole = cut.as_ref().is_some_and(|c| c.1.is_some_and(|b| b.1));
        let path = e.path.filter(|_| !whole && body.iter().all(|i| is_shape(list, i)));
        if whole || path.is_some() {
            let (outer, open) = (canvas.cut.clone(), canvas.soft.len());
            if let Some((at, n, how)) = path {
                let kept = canvas.cover_path(&list.segs[at as usize..(at + n) as usize], how, off, s, seen, true);
                let path = kept.map_or((IRect { x0: 0, y0: 0, x1: 0, y1: 0 }, Vec::new()), |c| (c.r, c.all()));
                canvas.cut = Some(Box::new(crate::canvas::Cut { path: Some(path), ..Default::default() }));
                cut.iter().for_each(|c| soften(&mut canvas.soft, &c.0));
            }
            st.clips.push(seen);
            items(st, canvas, body, off);
            st.clips.pop();
            canvas.soft.truncate(open);
            canvas.cut = outer;
            return;
        }
    }
    if e.ops.is_empty() && e.blend == Keyword::Normal {
        // A mask works on a layer. A clip cuts what is drawn on the page.
        let layer = !e.masks.is_empty();
        let mut saved = st.spare.pop().unwrap_or_default();
        saved.clear();
        if layer { canvas.open(seen, &mut saved) } else { canvas.save(seen, &mut saved) }
        let nest = canvas.nest;
        if layer {
            canvas.nest = nest.layer(dev, (0, 0));
        }
        st.clips.push(seen);
        let around = if layer { std::mem::take(&mut canvas.soft) } else { Vec::new() };
        let open = canvas.soft.len();
        if let Some((pts, _)) = cut.filter(|c| !c.1.is_some_and(|b| b.1)) {
            soften(&mut canvas.soft, &pts);
        }
        items(st, canvas, body, off);
        canvas.soft.truncate(open);
        canvas.nest = nest;
        if layer {
            canvas.soft = around;
        }
        st.clips.pop();
        let cov = coverage(st, e, seen, off, canvas.nest);
        for (y, (old, cov)) in (seen.y0..).zip(saved.chunks(w).zip(cov.chunks(w))) {
            let row = &mut canvas.pixels[y as usize * stride + seen.x0 as usize..][..w];
            for ((p, &o), &c) in row.iter_mut().zip(old).zip(cov) {
                if layer {
                    *p = tint_one(scale(*p, u32::from(c)), o);
                } else if c != 255 && *p != o {
                    *p = blend(*p, o, u32::from(c));
                }
            }
        }
        st.spare.push(saved);
        return;
    }
    // What the filters read: past the edge of what shows, and past the edge of the box.
    let from = grow(seen, out).intersect(grow(own, out));
    // What is blurred comes from outside of the raster tile too, so the edges of the tile cut nothing.
    let nest = if out > 0 { Nest { step: 1 << 20, ..Nest::PAGE } } else { canvas.nest };
    let mut map = matte(st, body, from, off, nest);
    let size = ((from.x1 - from.x0) as usize, (from.y1 - from.y0) as usize);
    for op in &e.ops {
        apply(op, &mut map, size, s, Edge::Clear);
    }
    let cov = if e.clip.is_some() || !e.masks.is_empty() { coverage(st, e, seen, off, canvas.nest) } else { Vec::new() };
    for y in seen.y0..seen.y1 {
        let row = &mut canvas.pixels[y as usize * stride + seen.x0 as usize..][..w];
        let src = &map[(y - from.y0) as usize * size.0 + (seen.x0 - from.x0) as usize..][..w];
        if cov.is_empty() && e.blend == Keyword::Normal {
            lay(row, src.iter().copied());
            continue;
        }
        for (i, (d, &p)) in row.iter_mut().zip(src).enumerate() {
            let p = if cov.is_empty() { p } else { scale(p, u32::from(cov[(y - seen.y0) as usize * w + i])) };
            let p = if e.alpha == 255 { p } else { scale(p, u32::from(e.alpha)) };
            match p >> 24 {
                0 => {}
                _ if matches!(e.blend, Keyword::Multiply | Keyword::Screen) => *d = twice(e.blend, p, *d),
                255 if e.blend == Keyword::Normal => *d = p,
                _ if e.blend == Keyword::Normal => *d = tint_one(p, *d),
                a if *d >> 24 == 255 => *d = blend(mixed(e.blend, *d, straight(p)), *d, a),
                a => {
                    // In a layer that is clear here: the mode counts only where the layer has a color.
                    let back = *d >> 24;
                    *d = tint_one(blend(scale(mixed(e.blend, straight(*d), straight(p)), a), p, back), *d);
                }
            }
        }
    }
    st.spare.push(map);
}

/// The clip at `(at, n)` of the points in canvas pixels, and what an upright one cuts to: the box, and whether its sides are whole pixels. Skia puts the sides there when each is
/// less than 1/8 px from a whole pixel. If not, it cuts the top and the bottom to 1/4 px, and a row with nothing of the clip is out of the box.
fn clip_of(list: &crate::DisplayList, (at, n): (u32, u32), hard: bool, s: f32, off: (i32, i32)) -> (Vec<(f32, f32)>, Option<(IRect, bool)>) {
    let p: Vec<(f32, f32)> = list.points[at as usize..(at + n) as usize].iter().map(|&(x, y)| (x * s + off.0 as f32, y * s + off.1 as f32)).collect();
    let Some(b) = upright(&p) else { return (p, None) };
    if !hard && b.iter().any(|v| (v - v.round()).abs() >= 0.125) {
        let cut = |v: f32| (v * 4.0).round() / 4.0;
        return (p, Some((IRect { x0: b[0].floor() as i32, y0: cut(b[1]).floor() as i32, x1: b[2].ceil() as i32, y1: cut(b[3]).ceil() as i32 }, false)));
    }
    let [x0, y0, x1, y1] = b.map(|v| (v + 0.5).floor());
    (vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)], Some((IRect { x0: x0 as i32, y0: y0 as i32, x1: x1 as i32, y1: y1 as i32 }, true)))
}

/// The sides of the outline `p` when it is an upright box.
pub(crate) fn upright(p: &[(f32, f32)]) -> Option<[f32; 4]> {
    let p = p.split_last().filter(|(l, _)| l.0.is_nan()).map_or(p, |(_, p)| p);
    let p = if p.len() == 5 && p[0] == p[4] { &p[..4] } else { p };
    let &[a, b, c, d] = p else { return None };
    let (one, other) = (a.1 == b.1 && b.0 == c.0 && c.1 == d.1 && d.0 == a.0, a.0 == b.0 && b.1 == c.1 && c.0 == d.0 && d.1 == a.1);
    (one || other).then(|| [a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)])
}

/// The coverage of an upright box, in rows of `w` pixels: that of `Canvas::fill_poly_rule`, with no walk over its edges for each row.
fn fill_box(out: &mut [u8], w: usize, [x0, y0, x1, y1]: [f32; 4]) {
    let across: Vec<f32> = (0..w).map(|x| (x1.min((x + 1) as f32) - x0.max(x as f32)).max(0.0)).collect();
    let (mut line, mut last) = (vec![0; w], 0);
    for (y, row) in out.chunks_mut(w).enumerate() {
        let n = (0..8).filter(|&k| (y0..y1).contains(&(y as f32 + (k as f32 + 0.5) / 8.0))).count();
        if n != last {
            last = n;
            line.iter_mut().zip(&across).for_each(|(o, a)| *o = (255.0 * a * n as f32 / 8.0 + 0.5) as u8);
        }
        row.copy_from_slice(&line);
    }
}

/// Add the edges of the clip `p` that cut a pixel in part.
fn soften(soft: &mut Vec<IRect>, p: &[(f32, f32)]) {
    let out = |[x0, y0, x1, y1]: [f32; 4]| IRect { x0: x0.floor() as i32, y0: y0.floor() as i32, x1: x1.ceil() as i32, y1: y1.ceil() as i32 };
    let Some(b) = upright(p) else {
        let b = p.iter().filter(|p| !p.0.is_nan()).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, p| [r[0].min(p.0), r[1].min(p.1), r[2].max(p.0), r[3].max(p.1)]);
        return soft.push(out(b));
    };
    let all = out(b);
    // Skia keeps the coverage of whole rows: a side at the left or the right softens each tile that has a row of the box.
    let sides = [all, IRect { y1: all.y0 + 1, ..all }, all, IRect { y0: all.y1 - 1, ..all }];
    soft.extend(sides.into_iter().zip(b).filter(|(_, v)| (v - v.round()).abs() >= 0.125).map(|(r, _)| r));
}

/// Filter what is drawn already inside `r` (canvas pixels), cut by the clip of the effect `k`: `backdrop-filter`.
#[inline(never)]
pub(crate) fn backdrop(st: &mut State, canvas: &mut Canvas, r: IRect, k: u32, off: (i32, i32), clip: IRect) {
    let (list, s) = (st.list, st.scale);
    let e = &list.effects[k as usize];
    let seen = r.intersect(clip).intersect(canvas.bounds());
    if seen.is_empty() {
        return;
    }
    let size = ((seen.x1 - seen.x0) as usize, (seen.y1 - seen.y0) as usize);
    let mut map = st.spare.pop().unwrap_or_default();
    map.clear();
    canvas.save(seen, &mut map);
    for op in &e.ops {
        apply(op, &mut map, size, s, Edge::Mirror);
    }
    let cov = coverage(st, e, seen, off, canvas.nest);
    for (i, y) in (seen.y0..seen.y1).enumerate() {
        let row = &mut canvas.pixels[y as usize * canvas.width as usize + seen.x0 as usize..][..size.0];
        for ((d, &p), &c) in row.iter_mut().zip(&map[i * size.0..]).zip(&cov[i * size.0..]) {
            *d = if p >> 24 == 255 { blend(p, *d, u32::from(c)) } else { tint_one(scale(p, u32::from(c)), *d) };
        }
    }
    st.spare.push(map);
}

/// How much of each pixel of `r` the clip and the masks of `e` keep.
fn coverage(st: &mut State, e: &Effect, r: IRect, off: (i32, i32), nest: Nest) -> Vec<u8> {
    let (list, s) = (st.list, st.scale);
    let (w, h) = ((r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32);
    let n = w as usize * h as usize;
    let mut out = vec![255u8; n];
    let all = IRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
    let cut = e.clip.map(|(at, n, evenodd)| (clip_of(list, (at, n), e.hard, s, (off.0 - r.x0, off.1 - r.y0)), evenodd));
    if let Some(((pts, _), evenodd)) = cut.filter(|((_, square), _)| !square.is_some_and(|(b, whole)| whole && b.intersect(all) == all)) {
        if let Some(b) = upright(&pts) {
            fill_box(&mut out, w as usize, b);
        } else {
            let mut c = Canvas { width: w, height: h, pixels: Pixels::Own(take(st, n, 0xff00_0000)), by: (0.0, 0.0), nest: Nest::PAGE, soft: Vec::new(), cut: None, far: crate::hair::ALL };
            c.fill_poly_rule(&pts, evenodd, 0xffff_ffff, all);
            let px = c.pixels.into_vec();
            out.iter_mut().zip(&px).for_each(|(o, &p)| *o = p as u8);
            st.spare.push(px);
        }
    }
    if e.masks.is_empty() {
        return out;
    }
    let mut all = vec![0u8; n];
    for (i, m) in e.masks.iter().enumerate() {
        let px = matte(st, &list.hidden[m.from as usize..m.to as usize], r, off, nest);
        for (a, &p) in all.iter_mut().zip(&px) {
            // The channels are premultiplied, so the luminance has the alpha in it.
            let v = if m.luminance { ((p >> 16 & 255) * 54 + (p >> 8 & 255) * 183 + (p & 255) * 19 + 128) >> 8 } else { p >> 24 };
            let (v, b) = (v.min(255), u32::from(*a));
            let part = |x: u32, y: u32| (x * y + 127) / 255;
            *a = match m.op {
                _ if i == 0 => v,
                Keyword::Subtract => part(v, 255 - b),
                Keyword::Intersect => part(v, b),
                Keyword::Exclude => part(v, 255 - b) + part(b, 255 - v),
                _ => v + part(b, 255 - v),
            }.min(255) as u8;
        }
        st.spare.push(px);
    }
    for (o, a) in out.iter_mut().zip(all) {
        *o = ((u32::from(*o) * u32::from(a) + 127) / 255) as u8;
    }
    out
}

/// `multiply` or `screen` of the premultiplied pixels `s` and `d`: Skia rounds each product by itself.
fn twice(mode: Keyword, s: u32, d: u32) -> u32 {
    let (sa, da) = (s >> 24, d >> 24);
    let part = |a: u32, b: u32| (a * b + 127) / 255;
    let one = |k: u32| {
        let (s, d) = (s >> k & 255, d >> k & 255);
        let c = if mode == Keyword::Screen { s + d - part(s, d) } else { part(s, 255 - da) + part(d, 255 - sa) + part(s, d) };
        c.min(255) << k
    };
    (sa + da - part(sa, da)) << 24 | one(16) | one(8) | one(0)
}

/// A premultiplied pixel with its color as it is.
fn straight(p: u32) -> u32 {
    let a = p >> 24;
    if a == 0 || a == 255 {
        return p;
    }
    let c = |k: u32| (((p >> k & 255) * 255 + a / 2) / a).min(255) << k;
    a << 24 | c(16) | c(8) | c(0)
}

fn apply(op: &Op, map: &mut [u32], (w, h): (usize, usize), s: f32, edge: Edge) {
    match *op {
        Op::Matrix(m) => {
            // The pixels of a box are mostly runs of one color.
            let mut last = (0, matrix(&m, 0));
            for p in map.iter_mut() {
                if *p != last.0 {
                    last = (*p, matrix(&m, *p));
                }
                *p = last.1;
            }
        }
        Op::Blur(sigma) => blur(map, w, sigma * s, edge),
        Op::Shadow { dx, dy, sigma, color } => {
            let (dx, dy) = ((dx * s).round() as isize, (dy * s).round() as isize);
            let premul = scale(color | 0xff00_0000, color >> 24);
            let mut under = vec![0u32; w * h];
            for y in 0..h {
                let Some(from) = y.checked_add_signed(-dy).filter(|&y| y < h) else { continue };
                for x in 0..w {
                    if let Some(x0) = x.checked_add_signed(-dx).filter(|&x| x < w) {
                        under[y * w + x] = scale(premul, map[from * w + x0] >> 24);
                    }
                }
            }
            blur(&mut under, w, sigma * s, edge);
            for (p, u) in map.iter_mut().zip(under) {
                *p = p.wrapping_add(scale(u, 255 - (*p >> 24)));
            }
        }
    }
}

fn matrix(m: &[[f32; 5]; 4], p: u32) -> u32 {
    let q = straight(p);
    let v = [(q >> 16 & 255) as f32 / 255.0, (q >> 8 & 255) as f32 / 255.0, (q & 255) as f32 / 255.0, (q >> 24) as f32 / 255.0, 1.0];
    let [r, g, b, a] = m.map(|row| row.iter().zip(v).map(|(k, v)| k * v).sum::<f32>().clamp(0.0, 1.0));
    let c = |x: f32| (x * a * 255.0 + 0.5) as u32;
    ((a * 255.0 + 0.5) as u32) << 24 | c(r) << 16 | c(g) << 8 | c(b)
}

/// The matrix of a filter function with the amount `n` (Filter Effects 1, 9.6).
pub fn color_matrix(name: &str, n: f32) -> Option<[[f32; 5]; 4]> {
    let scaled = |k: f32, add: f32| [[k, 0.0, 0.0, 0.0, add], [0.0, k, 0.0, 0.0, add], [0.0, 0.0, k, 0.0, add], [0.0, 0.0, 0.0, 1.0, 0.0]];
    // From the plain matrix (`part` 1) to `to` (`part` 0).
    let toward = |to: [[f32; 3]; 3], part: f32| {
        let mut m = scaled(part, 0.0);
        for (row, t) in m.iter_mut().zip(to) {
            row.iter_mut().zip(t).for_each(|(a, t)| *a += t * (1.0 - part));
        }
        m
    };
    const GRAY: [f32; 3] = [0.2126, 0.7152, 0.0722];
    Some(match name {
        "brightness" => scaled(n, 0.0),
        "contrast" => scaled(n, 0.5 - 0.5 * n),
        "invert" => scaled(1.0 - 2.0 * n.min(1.0), n.min(1.0)),
        "opacity" => {
            let mut m = scaled(1.0, 0.0);
            m[3][3] = n.min(1.0);
            m
        }
        "grayscale" => toward([GRAY; 3], 1.0 - n.min(1.0)),
        "saturate" => toward([[0.213, 0.715, 0.072]; 3], n),
        "sepia" => toward([[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]], 1.0 - n.min(1.0)),
        "hue-rotate" => {
            let (s, c) = n.to_radians().sin_cos();
            [
                [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.0, 0.0],
                [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.0, 0.0],
                [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0, 0.0],
            ]
        }
        _ => return None,
    })
}

/// The color of `src` mixed with the backdrop `back` (Compositing 1, 5.8 and 5.9). Both are plain colors.
fn mixed(mode: Keyword, back: u32, src: u32) -> u32 {
    let of = |p: u32| [(p >> 16 & 255) as f32 / 255.0, (p >> 8 & 255) as f32 / 255.0, (p & 255) as f32 / 255.0];
    let (b, s) = (of(back), of(src));
    let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let sat = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let set_lum = |c: [f32; 3], l: f32| {
        let d = l - lum(c);
        let c = c.map(|v| v + d);
        let (l, n, x) = (lum(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        c.map(|v| {
            let v = if n < 0.0 { l + (v - l) * l / (l - n) } else { v };
            if x > 1.0 { l + (v - l) * (1.0 - l) / (x - l) } else { v }
        })
    };
    let set_sat = |c: [f32; 3], to: f32| {
        let (n, k) = (c[0].min(c[1]).min(c[2]), sat(c));
        c.map(|v| if k > 0.0 { (v - n) * to / k } else { 0.0 })
    };
    let hard = |s: f32, b: f32| if s <= 0.5 { b * 2.0 * s } else { b + (2.0 * s - 1.0) - b * (2.0 * s - 1.0) };
    let each = |f: &dyn Fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
    let out = match mode {
        Keyword::Multiply => each(&|b, s| b * s),
        Keyword::Screen => each(&|b, s| b + s - b * s),
        Keyword::Overlay => each(&|b, s| hard(b, s)),
        Keyword::Darken => each(&f32::min),
        Keyword::Lighten => each(&f32::max),
        Keyword::ColorDodge => each(&|b, s| if b == 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) }),
        Keyword::ColorBurn => each(&|b, s| if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) }),
        Keyword::HardLight => each(&|b, s| hard(s, b)),
        Keyword::SoftLight => each(&|b, s| {
            if s <= 0.5 {
                return b - (1.0 - 2.0 * s) * b * (1.0 - b);
            }
            let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
            b + (2.0 * s - 1.0) * (d - b)
        }),
        Keyword::Difference => each(&|b, s| (b - s).abs()),
        Keyword::Exclusion => each(&|b, s| b + s - 2.0 * b * s),
        Keyword::PlusLighter => each(&|b, s| b + s),
        Keyword::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        Keyword::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        Keyword::Color => set_lum(s, lum(b)),
        Keyword::Luminosity => set_lum(b, lum(s)),
        _ => s,
    };
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    0xff00_0000 | c(out[0]) << 16 | c(out[1]) << 8 | c(out[2])
}
