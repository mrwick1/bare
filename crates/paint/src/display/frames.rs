//! The frames that `borders` does not draw: sides in two tones (`double`, `groove`, `ridge`, `inset`, `outset`), sides of different colors that meet in a
//! miter, `border-image` and `outline`.

use super::effects::{atoms, width_of};
use super::*;
use crate::effect::Effect;
use bare_css::cascade::Pictures;
use bare_css::rare::Atom;

/// One side of a frame: its width in whole pixels, its style and its color.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Side {
    pub w: i32,
    pub style: Keyword,
    pub color: u32,
}

/// Where a band starts or ends across a side.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Out,
    Third,
    Half,
    Thirds,
    In,
}

impl Edge {
    fn at(self, w: i32) -> i32 {
        let third = (w + 1) / 3;
        match self {
            Edge::Out => 0,
            Edge::Third => third,
            Edge::Half => (w + 1) / 2,
            Edge::Thirds => w - third,
            Edge::In => w,
        }
    }
}

/// The darker and the lighter color of a border in relief, as Chrome 143 draws them (measured on 13 colors): a third of the full light is taken off
/// or added. A color that is nearly black gets lighter first.
fn relief(c: u32, dark: bool) -> u32 {
    let of = |c: u32, k: u32| (c >> k & 255) as f32 / 255.0;
    let top = |c: u32| of(c, 16).max(of(c, 8)).max(of(c, 0));
    let times = |c: u32, m: f32| {
        let p = |k: u32| ((of(c, k) * m * 255.996) as u32).min(255) << k;
        c & 0xff00_0000 | p(16) | p(8) | p(0)
    };
    let light = |c: u32| if c & 0xff_ffff == 0 { c | 0x54_5454 } else { times(c, (top(c) + 0.33).min(1.0) / top(c)) };
    let far = |c: u32| [16, 8, 0].iter().map(|&k| (1.0 - of(c, k)).powi(2)).sum::<f32>();
    let black = far(c) >= far(0x20_2020);
    match (dark, black) {
        (true, true) => light(c),
        (false, true) => light(light(c)),
        // A color that is light already stays as it is (Chrome 159, measured on 60 colors).
        (false, false) if luminance(c) > 0.831 => c,
        (false, false) => light(c),
        (true, false) if c & 0xff_ffff == 0xff_ffff => c & 0xff00_0000 | 0xab_abab,
        (true, false) => times(c, ((top(c) - 0.33) / top(c)).max(0.0)),
    }
}

/// The relative luminance (WCAG 2).
fn luminance(c: u32) -> f32 {
    let of = |k: u32| {
        let v = (c >> k & 255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * of(16) + 0.7152 * of(8) + 0.0722 * of(0)
}

/// The bands of a side, the outer first. `first`: the top or the left side.
fn bands(s: Side, first: bool) -> [Option<(Edge, Edge, u32)>; 2] {
    use Edge::*;
    if s.w <= 0 || s.color >> 24 == 0 {
        return [None; 2];
    }
    let (dark, light) = (relief(s.color, first), relief(s.color, !first));
    match s.style {
        Keyword::Double if s.w >= 3 => [Some((Out, Third, s.color)), Some((Thirds, In, s.color))],
        Keyword::Groove if s.w >= 2 => [Some((Out, Half, dark)), Some((Half, In, light))],
        Keyword::Ridge if s.w >= 2 => [Some((Out, Half, light)), Some((Half, In, dark))],
        Keyword::Inset | Keyword::Groove => [Some((Out, In, dark)), None],
        Keyword::Outset | Keyword::Ridge => [Some((Out, In, light)), None],
        _ => [Some((Out, In, s.color)), None],
    }
}

impl Builder<'_> {
    fn quad(&mut self, line: bool, p: [(f32, f32); 4], color: u32) {
        let at = self.list.points.len() as u32;
        self.list.points.extend(p);
        self.push(line, Item::Poly { at, n: 4, color, evenodd: false });
    }

    /// The frame inside the box `b`: the top, right, bottom and left side.
    #[inline(never)]
    pub(super) fn frame(&mut self, line: bool, b: IRect, round: Option<Shape>, mut sides: [Side; 4]) {
        // The sides cannot be thicker than the box.
        let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
        sides[0].w = sides[0].w.min(h);
        sides[2].w = sides[2].w.min(h - sides[0].w);
        sides[3].w = sides[3].w.min(w);
        sides[1].w = sides[1].w.min(w - sides[3].w);
        let widths = sides.map(|s| s.w);
        let dashed = |s: Side| matches!(s.style, Keyword::Dashed | Keyword::Dotted);
        if let Some(outer) = round && dashed(sides[0]) && sides.iter().all(|s| *s == sides[0]) && widths[0] > 0 && self.round_dashes(line, outer, widths[0], sides[0].color, sides[0].style == Keyword::Dotted) {
            return;
        }
        let all: [[Option<(Edge, Edge, u32)>; 2]; 4] = std::array::from_fn(|i| bands(sides[i], i == 0 || i == 3));
        let shape = round.unwrap_or(Shape::square(b));
        let inset = |e: Edge| shape.inset(e.at(widths[0]), e.at(widths[1]), e.at(widths[2]), e.at(widths[3]));
        for k in 0..2 {
            let band = |i: usize| all[i][k].filter(|_| !dashed(sides[i]));
            // Four sides in one color: one ring.
            if round.is_some() && let Some((from, to, color)) = band(0) && (1..4).all(|i| band(i) == band(0)) {
                let at = self.list.shapes.len() as u32;
                self.list.shapes.extend([inset(from), inset(to)]);
                self.push(line, Item::Ring { shape: at, color });
                continue;
            }
            // The left and the right side go first, so that the others cover the corners that they share.
            for i in [3, 1, 0, 2] {
                let Some((from, to, color)) = band(i) else { continue };
                if round.is_some() {
                    self.round_side(line, i, (inset(from), inset(to)), widths, shape.r, color);
                    continue;
                }
                let (o, n) = (inset(from).r, inset(to).r);
                let f = |x: i32, y: i32| (x as f32, y as f32);
                // Does the side at this end cover the corner? Then this one runs to the corner square.
                let square = |j: usize| (i == 1 || i == 3) && color >> 24 == 255 && all[j][k].is_some_and(|(a, z, c)| (a, z) == (from, to) && c >> 24 == 255) && !dashed(sides[j]);
                let p = match i {
                    0 => [f(o.x0, o.y0), f(o.x1, o.y0), f(n.x1, n.y0), f(n.x0, n.y0)],
                    2 => [f(o.x0, o.y1), f(o.x1, o.y1), f(n.x1, n.y1), f(n.x0, n.y1)],
                    _ => {
                        let (x0, x1) = if i == 3 { (o.x0, n.x0) } else { (o.x1, n.x1) };
                        [f(x0, o.y0), f(x0, o.y1), f(x1, if square(2) { o.y1 } else { n.y1 }), f(x1, if square(0) { o.y0 } else { n.y0 })]
                    }
                };
                // Sides that meet at right angles are plain boxes.
                let (x0, x1) = (p[0].0.min(p[2].0), p[0].0.max(p[2].0));
                let (y0, y1) = (p[0].1.min(p[2].1), p[0].1.max(p[2].1));
                let plain = if i % 2 == 0 { p[0].0 == p[3].0 && p[1].0 == p[2].0 } else { p[0].1 == p[3].1 && p[1].1 == p[2].1 };
                if plain {
                    self.rect(line, IRect { x0: x0 as i32, y0: y0 as i32, x1: x1 as i32, y1: y1 as i32 }, color);
                } else {
                    self.quad(line, p, color);
                }
            }
        }
        for (i, s) in sides.iter().enumerate().filter(|(_, s)| dashed(**s) && s.w > 0 && s.color >> 24 != 0) {
            let r = match i {
                0 => IRect { y1: b.y0 + s.w, ..b },
                1 => IRect { x0: b.x1 - s.w, ..b },
                2 => IRect { y0: b.y1 - s.w, ..b },
                _ => IRect { x1: b.x0 + s.w, ..b },
            };
            self.dashes(line, r, i % 2 == 0, s.w, s.color, s.style == Keyword::Dotted);
        }
    }

    /// Side `i` of a round frame: the ring between two shapes, cut by the lines from the corners.
    fn round_side(&mut self, line: bool, i: usize, (outer, inner): (Shape, Shape), widths: [i32; 4], b: IRect, color: u32) {
        let [t, r, bo, l] = widths.map(|w| w as f32);
        let (w, h) = ((b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
        // The line of a corner goes on past the inner corner, until it meets the line of the next one: a round inner edge reaches into the box.
        let across = if l + r > 0.0 { w / (l + r) } else { f32::MAX };
        let down = if t + bo > 0.0 { h / (t + bo) } else { f32::MAX };
        let k = across.min(down).min(1e4);
        let (x0, y0, x1, y1) = (b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32);
        let p = match i {
            0 => [(x0, y0), (x1, y0), (x1 - k * r, y0 + k * t), (x0 + k * l, y0 + k * t)],
            1 => [(x1, y0), (x1, y1), (x1 - k * r, y1 - k * bo), (x1 - k * r, y0 + k * t)],
            2 => [(x1, y1), (x0, y1), (x0 + k * l, y1 - k * bo), (x1 - k * r, y1 - k * bo)],
            _ => [(x0, y1), (x0, y0), (x0 + k * l, y0 + k * t), (x0 + k * l, y1 - k * bo)],
        };
        let at = if line { self.list.lines.len() } else { self.list.items.len() };
        let from = self.list.points.len() as u32;
        self.list.points.extend(p);
        let shape = self.list.shapes.len() as u32;
        self.list.shapes.extend([outer, inner]);
        self.push(line, Item::Shadow { shape, color, inset: false });
        self.through(line, at, b, Effect { clip: Some((from, 4, false)), ..Effect::default() });
    }

    /// The outline of the box at `f`, outside its border box by `outline-offset`.
    #[inline(never)]
    pub(super) fn outline(&mut self, f: &Fragment, style: &ComputedStyle) {
        let set = style.pictures();
        let Some(Value::Keyword(kind)) = set.find(Property::OutlineStyle) else { return };
        if style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) || kind == Keyword::None {
            return;
        }
        let (w, off) = (width_of(set, Property::OutlineWidth), width_of(set, Property::OutlineOffset));
        if kind == Keyword::Auto && w > 0.0 {
            return self.focus_ring(f, style, off.round() as i32);
        }
        let w = if w > 0.0 { w.floor().max(1.0) as i32 } else { return };
        let color = match set.get(Property::OutlineColor) {
            Value::Color(c) => argb(c),
            _ => argb(style.color(Property::TextColor)),
        };
        let b = border_box(f);
        // An offset under zero goes in to the middle of the box at most.
        let by = (off.round() as i32).max(-((b.x1 - b.x0).min(b.y1 - b.y0) / 2 + w)) + w;
        let r = IRect { x0: b.x0 - by, y0: b.y0 - by, x1: b.x1 + by, y1: b.y1 + by };
        if r.intersect(self.view).is_empty() || color >> 24 == 0 {
            return;
        }
        let round = radii(self.tree.styles, style, f, b).map(|s| Shape::new(r, s.rad.map(|q| if q > 0.0 { (q + by as f32).max(0.0) } else { 0.0 })));
        self.frame(false, r, round, [Side { w, style: kind, color }; 4]);
    }

    /// The ring of a focused box (`OutlinePainter::PaintFocusRing`): a line of 2 pixels in white, and one in the color of the outline that covers
    /// its inner half. Both have the same radii in the middle of the line.
    fn focus_ring(&mut self, f: &Fragment, style: &ComputedStyle, offset: i32) {
        let dark = self.tree.styles.dark(style);
        let inner = match style.pictures().get(Property::OutlineColor) {
            Value::Color(c) => argb(c),
            _ => argb(style.color(Property::TextColor)),
        };
        let (white, black) = (0xffff_ffff, 0xff10_1010);
        // `-webkit-focus-ring-color` is a light gray on a dark page.
        let (inner, outer) = if dark { (if inner == black { 0xffee_eeee } else { inner }, black) } else { (inner, white) };
        let b = border_box(f);
        let control = controls::of(&self.tree, f.node).filter(|&c| super::is_native(style, c));
        let rad = match (radii(self.tree.styles, style, f, b), control) {
            (Some(s), _) => s.rad.map(|q| if q > 0.0 { q + offset as f32 } else { 0.0 }.max(3.0)),
            (None, Some(Control::Check { radio: true })) => [((b.x1 - b.x0).max(b.y1 - b.y0)) as f32 / 2.0; 8],
            (None, Some(c)) if c != Control::Select => [2.0; 8],
            _ => [3.0; 8],
        };
        // One pixel of the ring is on the border, if there is one on each side.
        let bordered = [Property::BorderTopWidth, Property::BorderRightWidth, Property::BorderBottomWidth, Property::BorderLeftWidth].iter().all(|&p| style.px(p) >= 1.0);
        let offset = offset - i32::from(bordered);
        for (color, by) in [(outer, offset + 1), (inner, offset)] {
            let (x, y) = (by.max(-(b.x1 - b.x0) / 2), by.max(-(b.y1 - b.y0) / 2));
            let line = IRect { x0: b.x0 - x, y0: b.y0 - y, x1: b.x1 + x, y1: b.y1 + y };
            if line.is_empty() || color >> 24 == 0 {
                continue;
            }
            let r = IRect { x0: line.x0 - 1, y0: line.y0 - 1, x1: line.x1 + 1, y1: line.y1 + 1 };
            let round = Shape { r, rad: Shape::new(line, rad).rad.map(|q| q + 1.0), under: [0.0; 4] };
            self.frame(false, r, Some(round), [Side { w: 2, style: Keyword::Solid, color }; 4]);
        }
    }

    /// `border-image`: `true` when its picture is here. Then the border itself is not drawn.
    #[inline(never)]
    pub(super) fn border_image(&mut self, line: bool, set: Pictures, b: IRect, style: &ComputedStyle) -> bool {
        use Property as P;
        let styles = self.tree.styles;
        let Some(source) = set.find(P::BorderImageSource) else { return false };
        let borders = [P::BorderTopWidth, P::BorderRightWidth, P::BorderBottomWidth, P::BorderLeftWidth].map(|p| style.px(p).max(0.0));
        // One to four values, as the sides `top`, `right`, `bottom`, `left`.
        let four = |p: P| -> [Atom; 4] {
            let one = match set.get(p) {
                Value::Number(n) => vec![Atom::Num(n)],
                Value::Length(l) => vec![Atom::Len(l)],
                Value::Keyword(k) => vec![Atom::Word(k.name().into())],
                v => atoms(styles, v).unwrap_or(&[]).iter().filter(|a| a.word() != "fill").cloned().collect(),
            };
            let at = |i: usize| one.get(i).or_else(|| one.get(i.saturating_sub(2))).or(one.first()).cloned().unwrap_or(Atom::Num(0.0));
            [at(0), at(1), at(2), at(3)]
        };
        let out = four(P::BorderImageOutset);
        let out: [i32; 4] = std::array::from_fn(|i| match &out[i] {
            Atom::Num(n) => n * borders[i],
            a => a.px(0.0).unwrap_or(0.0),
        }.round() as i32);
        let b = IRect { x0: b.x0 - out[3], y0: b.y0 - out[0], x1: b.x1 + out[1], y1: b.y1 + out[2] };
        let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
        if w <= 0 || h <= 0 || b.intersect(self.view).is_empty() {
            return true;
        }
        let picture: bare_html::dom::Bitmap = match atoms(styles, source).unwrap_or(&[]) {
            [Atom::Url(id)] => match self.doc.css_image(*id) {
                Some(p) => p.clone(),
                None => return false,
            },
            [Atom::Image(css)] => {
                if w as i64 * h as i64 > crate::layer::MAX_TILE as i64 {
                    return false;
                }
                (w as u32, h as u32, crate::gradient::raster(css, (w as u32, h as u32), style.color(P::TextColor)).into())
            }
            _ => return false,
        };
        let (pw, ph) = (picture.0 as f32, picture.1 as f32);
        if pw < 1.0 || ph < 1.0 {
            return false;
        }
        let pixels = picture.2.shared();
        let side = |i: usize, across: f32, down: f32| if i % 2 == 0 { down } else { across };
        let cut = four(P::BorderImageSlice);
        let cut: [f32; 4] = std::array::from_fn(|i| match &cut[i] {
            Atom::Num(n) => *n,
            a => a.px(side(i, pw, ph)).unwrap_or(0.0),
        }.clamp(0.0, side(i, pw, ph)).round());
        let wide = four(P::BorderImageWidth);
        let mut wide: [f32; 4] = std::array::from_fn(|i| match &wide[i] {
            Atom::Num(n) => n * borders[i],
            Atom::Word(_) => cut[i],
            a => a.px(side(i, w as f32, h as f32)).unwrap_or(0.0),
        });
        // Sides that do not fit together are made smaller by the same factor.
        let f = (w as f32 / (wide[1] + wide[3]).max(1e-6)).min(h as f32 / (wide[0] + wide[2]).max(1e-6)).min(1.0);
        wide = wide.map(|v| (v * f).round());
        let fill = atoms(styles, set.get(P::BorderImageSlice)).is_some_and(|l| l.iter().any(|a| a.word() == "fill"));
        let repeat = match set.get(P::BorderImageRepeat) {
            Value::Keyword(k) => [k.name(); 2],
            v => atoms(styles, v).map_or(["stretch"; 2], |l| [l[0].word(), l[l.len() - 1].word()]),
        };
        // The lines that cut the picture and the box in nine.
        let (sx, sy) = ([0.0, cut[3], (pw - cut[1]).max(cut[3]), pw], [0.0, cut[0], (ph - cut[2]).max(cut[0]), ph]);
        let xs = [b.x0, b.x0 + wide[3] as i32, b.x1 - wide[1] as i32, b.x1];
        let ys = [b.y0, b.y0 + wide[0] as i32, b.y1 - wide[2] as i32, b.y1];
        // How much the middle parts grow: as the side that they are in.
        let grow = |to: f32, from: f32| if from > 0.0 && to > 0.0 { Some(to / from) } else { None };
        for row in 0..3 {
            for col in 0..3 {
                if (row, col) == (1, 1) && !fill {
                    continue;
                }
                let r = IRect { x0: xs[col], y0: ys[row], x1: xs[col + 1], y1: ys[row + 1] };
                let (from, size) = ((sx[col] as usize, sy[row] as usize), ((sx[col + 1] - sx[col]) as usize, (sy[row + 1] - sy[row]) as usize));
                if r.is_empty() || size.0 == 0 || size.1 == 0 {
                    continue;
                }
                let part: Vec<u32> = (0..size.1).flat_map(|y| &pixels[(from.1 + y) * picture.0 as usize + from.0..][..size.0]).copied().collect();
                let (rw, rh) = ((r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32);
                let kx = match row {
                    0 => grow(wide[0], cut[0]),
                    2 => grow(wide[2], cut[2]),
                    _ => grow(wide[0], cut[0]).or_else(|| grow(wide[2], cut[2])),
                }.unwrap_or(1.0);
                let ky = match col {
                    0 => grow(wide[3], cut[3]),
                    2 => grow(wide[1], cut[1]),
                    _ => grow(wide[3], cut[3]).or_else(|| grow(wide[1], cut[1])),
                }.unwrap_or(1.0);
                let axis = |middle: bool, how: &str, size: f32, k: f32, from: i32, room: f32| -> (f32, f32, f32, i32) {
                    let tile = (size * k).max(1.0);
                    match how {
                        _ if !middle => (room, from as f32, room, 1),
                        // A tile in the middle, and as many as fit to both sides.
                        "repeat" => {
                            let first = (room - tile) / 2.0;
                            let before = (first / tile).ceil().max(0.0);
                            (tile, from as f32 + first - before * tile, tile, (before as i32) * 2 + 1)
                        }
                        "round" => {
                            let n = (room / tile).round().max(1.0);
                            (room / n, from as f32, room / n, n as i32)
                        }
                        "space" => {
                            let n = (room / tile).floor();
                            let gap = (room - n * tile) / (n + 1.0);
                            (tile, from as f32 + gap, tile + gap, n as i32)
                        }
                        _ => (room, from as f32, room, 1),
                    }
                };
                let (tw, x0, dx, nx) = axis(col == 1, repeat[0], size.0 as f32, kx, r.x0, rw);
                let (th, y0, dy, ny) = axis(row == 1, repeat[1], size.1 as f32, ky, r.y0, rh);
                if nx as i64 * ny as i64 > 10_000 {
                    continue;
                }
                let bitmap: bare_html::dom::Bitmap = (size.0 as u32, size.1 as u32, part.into());
                for y in 0..ny {
                    for x in 0..nx {
                        let (ax, ay) = ((x0 + x as f32 * dx).round(), (y0 + y as f32 * dy).round());
                        let tile = (((x0 + x as f32 * dx + tw).round() - ax).max(1.0) as u32, ((y0 + y as f32 * dy + th).round() - ay).max(1.0) as u32);
                        let at = self.list.layers.len() as u32;
                        self.list.layers.push(crate::layer::Layer { bitmap: bitmap.clone(), tile, origin: (ax as i32, ay as i32), repeat: (false, false), color: 0, part: None });
                        self.push(line, Item::Layer { r, at });
                    }
                }
            }
        }
        true
    }
}
