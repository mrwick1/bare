//! Colors out of sRGB (`bare_css::wide`). Skia draws them through its pipeline, which rounds in another way than its code for normal
//! colors. The display list has a key in place of the color. A shape is drawn in black first, for its coverage: then each pixel
//! mixes once.

use bare_css::color::Color;
use bare_css::wide::{self, Wide};

use crate::canvas::{Canvas, IRect};
use crate::{Item, State, dev, display, items};

fn find(color: u32) -> Option<Wide> {
    let [b, g, r, a] = color.to_le_bytes();
    wide::find(Color { r, g, b, a })
}

/// The bytes of a color from `display::ink`.
pub(crate) fn plain(color: u32) -> u32 {
    find(color).map_or(color, |w| display::ink(w.bytes))
}

/// The color of an item.
fn color_of(item: &mut Item) -> Option<&mut u32> {
    match item {
        Item::Rect { color, .. }
        | Item::Edge { color, .. }
        | Item::Text { color, .. }
        | Item::Fill { color, .. }
        | Item::Cut { color, .. }
        | Item::Ring { color, .. }
        | Item::Side { color, .. }
        | Item::Circle { color, .. }
        | Item::Shadow { color, .. }
        | Item::Stroke { color, .. }
        | Item::Poly { color, .. }
        | Item::Path { color, .. } => Some(color),
        _ => None,
    }
}

/// `item` in another color.
fn with(mut item: Item, color: u32) -> Item {
    color_of(&mut item).into_iter().for_each(|c| *c = color);
    item
}

/// Draw `item` when its color is out of sRGB. Some: the item to draw as usual. A text comes back with its bytes, and `Cut::wide` for its letters.
#[inline(never)]
pub(crate) fn draw(st: &mut State, canvas: &mut Canvas, mut item: Item, off: (i32, i32), clip: IRect) -> Option<Item> {
    let cast = if let Item::Cast(k) = item { Some(&st.list.casts[k as usize]) } else { None };
    let color = match cast {
        Some(c) => c.color,
        None => match color_of(&mut item) {
            Some(c) => *c,
            None => return Some(item),
        },
    };
    let Some(w) = find(color) else { return Some(item) };
    let bytes = display::ink(w.bytes);
    if let Item::Text { .. } = item {
        canvas.cut.get_or_insert_default().wide = Some(Pen::new(w));
        return Some(with(item, bytes));
    }
    if matches!(item, Item::Rect { .. }) && bytes >> 24 == 255 {
        return Some(with(item, bytes));
    }
    let Some(r) = room(st, item) else {
        return Some(with(item, bytes));
    };
    let by = (off.0 as f32 + st.slide.0, off.1 as f32 + st.slide.1);
    let r = [r[0] + by.0, r[1] + by.1, r[2] + by.0, r[3] + by.1];
    let r = IRect { x0: r[0].floor() as i32 - 2, y0: r[1].floor() as i32 - 2, x1: r[2].ceil() as i32 + 2, y1: r[3].ceil() as i32 + 2 }.intersect(clip).intersect(canvas.bounds());
    if r.is_empty() {
        return None;
    }
    let from = st.saved.len();
    canvas.open(r, st.saved);
    if let Some(c) = cast {
        let s = st.scale;
        canvas.fill_cast(&crate::shadow::Cast { color: 0xff00_0000, ..c.at(crate::moved(&crate::dev_shape(&c.edge, s), off), s, off) }, clip);
    } else {
        items(st, canvas, &[with(item, 0xff00_0000)], off);
    }
    let (n, stride, pen) = ((r.x1 - r.x0) as usize, canvas.width as usize, Pen::new(w));
    for (y, saved) in (r.y0..r.y1).zip(st.saved[from..].chunks_exact(n)) {
        let row = &mut canvas.pixels[y as usize * stride + r.x0 as usize..][..n];
        for (p, &under) in row.iter_mut().zip(saved) {
            *p = match *p >> 24 {
                0 => under,
                255 if bytes >> 24 == 255 => bytes,
                k => pen.mix(under, k),
            };
        }
    }
    st.saved.truncate(from);
    None
}

/// The part of the page that `item` can draw on, in device pixels: x0, y0, x1, y1.
fn room(st: &State, item: Item) -> Option<[f32; 4]> {
    let (list, s) = (st.list, st.scale);
    let of = |r: IRect| [r.x0, r.y0, r.x1, r.y1].map(|v| v as f32);
    let points = |at: u32, n: u32, out: f32| {
        let on = list.points[at as usize..(at + n) as usize].iter().filter(|p| !p.0.is_nan());
        on.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, p| [b[0].min(p.0 - out), b[1].min(p.1 - out), b[2].max(p.0 + out), b[3].max(p.1 + out)])
    };
    let shape = |k: u32| list.shapes[k as usize].r;
    let r = match item {
        Item::Rect { r, .. } | Item::Edge { r, .. } | Item::Circle { r, .. } => return Some(of(dev(r, s))),
        Item::Fill { shape: k, .. } | Item::Cut { shape: k, .. } | Item::Ring { shape: k, .. } | Item::Side { shape: k, .. } => of(shape(k)),
        Item::Shadow { shape: k, inset, .. } => of(shape(k + u32::from(inset))),
        Item::Stroke { at, n, width, .. } => points(at, n, width),
        Item::Poly { at, n, .. } => points(at, n, 0.0),
        Item::Path { at, n, how, .. } => of(display::out_box(how.bounds(&list.segs[at as usize..(at + n) as usize])?)),
        Item::Cast(k) => {
            let c = &list.casts[k as usize];
            let far = crate::shadow::REACH * c.sigma;
            if c.inset { of(c.edge.r) } else { [c.soft[0] - far, c.soft[1] - far, c.soft[2] + far, c.soft[3] + far] }
        }
        _ => return None,
    };
    Some(r.map(|v| v * s))
}

/// The bytes of a color, and the color times its alpha.
#[derive(Clone, Copy)]
pub(crate) struct Pen(u32, [f32; 4]);

impl Pen {
    fn new(w: Wide) -> Pen {
        let [r, g, b, a] = w.fine.map(|v| v.max(0.0));
        Pen(display::ink(w.bytes), [r * a, g * a, b * a, a])
    }

    /// `k` (of 255) of the color over the pixel `under`. Skia mixes a color with no alpha in 16 bits (`div255` of `SkRasterPipeline_opts.h`), and
    /// one with alpha in floats.
    pub fn mix(self, under: u32, k: u32) -> u32 {
        if self.0 >> 24 < 255 {
            return crate::gradient::rim(self.1, under, k as u8);
        }
        [24, 16, 8, 0].iter().fold(0, |out, at| out | ((self.0 >> at & 255) * k + (under >> at & 255) * (255 - k) + 255 >> 8) << at)
    }
}
