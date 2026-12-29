//! The backgrounds and the masks of a box that need more than one picture in its usual place: several layers, `background-clip`,
//! `background-origin`, `background-attachment`, `background-blend-mode`, `mask-*`. The plain background takes the short way in `decor`.

use super::effects::atoms;
use super::*;
use crate::effect::{Effect, Mask};
use crate::layer::Props;
use bare_css::cascade::Pictures;
use bare_css::grid::Grid;
use bare_css::rare::Atom;

/// The value of a property for each layer, as atoms. A property has at least one.
type List = Vec<Vec<Atom>>;

/// The most tiles that a `space` repeat draws one by one.
const MAX_TILES: i64 = 10_000;

/// Each layer of a value.
fn each(styles: &Styles, v: Value) -> List {
    if let Some(l) = atoms(styles, v) {
        return l.split(|a| *a == Atom::Comma).map(<[Atom]>::to_vec).collect();
    }
    let one = match v {
        Value::Keyword(k) => Atom::Word(k.name().into()),
        // The only plain number is the address of a picture.
        Value::Number(n) => Atom::Url(n as u32),
        Value::Length(Length::Calc(i)) => {
            let (px, pct) = bare_css::cascade::picture_calc(i);
            Atom::Calc(vec![bare_css::calc::Linear::of(px, pct)])
        }
        Value::Length(l) => Atom::Len(l),
        Value::Grid(i) => match styles.grid(i) {
            Grid::Gradient(g) => Atom::Image(g.clone()),
            _ => return vec![Vec::new()],
        },
        _ => return vec![Vec::new()],
    };
    vec![vec![one]]
}

fn word(l: &List, i: usize) -> &str {
    l[i % l.len()].first().map_or("", Atom::word)
}

/// The places of the tiles along one axis: the size of a tile, the start of the first one, the step between two, and whether they repeat.
#[derive(Clone, Copy)]
struct Run {
    size: f32,
    from: f32,
    step: f32,
    repeat: bool,
}

/// `round` and `space` along an axis of `room` pixels from `from`. `at`: where the tile starts for the other words.
fn along(word: &str, size: f32, from: f32, room: f32, at: f32) -> Run {
    match word {
        "no-repeat" => Run { size, from: at, step: size, repeat: false },
        "round" => {
            let size = (room / (room / size).round().max(1.0)).max(1.0);
            Run { size, from, step: size, repeat: true }
        }
        "space" => {
            let n = (room / size).floor();
            if n < 2.0 { Run { size, from: at, step: size, repeat: false } } else { Run { size, from, step: size + (room - n * size) / (n - 1.0), repeat: true } }
        }
        _ => Run { size, from: at, step: size, repeat: true },
    }
}

/// How many pictures the background shows.
pub(super) fn pictures(styles: &Styles, set: Pictures) -> usize {
    match set.find(Property::BackgroundImage) {
        None => 0,
        Some(v) => atoms(styles, v).map_or(1, |l| l.iter().filter(|a| matches!(a, Atom::Image(_) | Atom::Url(_))).count()),
    }
}

/// Does the box need `Builder::layers`? The usual one has one picture, positioned in the padding box and cut by the border box.
pub(super) fn layered(styles: &Styles, set: Pictures) -> bool {
    use Property as P;
    set.iter().any(|(p, v)| match p {
        P::BackgroundImage | P::BackgroundSizeX | P::BackgroundSizeY | P::BackgroundPositionX | P::BackgroundPositionY => atoms(styles, v).is_some(),
        P::BackgroundRepeat => !matches!(v, Value::Keyword(Keyword::NoRepeat | Keyword::RepeatX | Keyword::RepeatY)),
        P::BackgroundClip | P::BackgroundOrigin | P::BackgroundAttachment | P::BackgroundBlendMode => true,
        _ => false,
    })
}

/// The box of a fragment for `border-box`, `padding-box` and `content-box`, with its round corners.
pub(super) fn named(word: &str, b: IRect, style: &ComputedStyle, round: Option<Shape>) -> Shape {
    let border = round.unwrap_or(Shape::square(b));
    let w = |p| style.px(p).max(0.0).floor() as i32;
    let cut = |s: Shape, p: [Property; 4]| s.inset(w(p[0]), w(p[1]), w(p[2]), w(p[3]));
    let padding = || cut(border, [Property::BorderTopWidth, Property::BorderRightWidth, Property::BorderBottomWidth, Property::BorderLeftWidth]);
    match word {
        "padding-box" => padding(),
        "content-box" | "fill-box" => cut(padding(), [Property::PaddingTop, Property::PaddingRight, Property::PaddingBottom, Property::PaddingLeft]),
        _ => border,
    }
}

/// Where the layers of a box go.
#[derive(Clone, Copy)]
pub(super) struct Boxed<'a> {
    pub f: &'a Fragment,
    /// The place of the fragment in the layout.
    pub i: usize,
    pub style: &'a ComputedStyle,
    /// The border box. For the canvas: the box of the root element.
    pub b: IRect,
    pub round: Option<Shape>,
    pub edge: Bleed,
    /// The canvas shows the background: no clip box counts.
    pub canvas: Option<IRect>,
}

impl Builder<'_> {
    /// Cut what comes next by `s`. `uncut` ends it.
    pub(super) fn cut(&mut self, line: bool, s: Shape) {
        self.push(line, Item::PushClip(s.r));
        if !s.is_square() {
            let at = self.list.shapes.len() as u32;
            self.list.shapes.push(s);
            self.push(line, Item::PushRound(at));
        }
    }

    pub(super) fn uncut(&mut self, line: bool, s: Shape) {
        if !s.is_square() {
            self.push(line, Item::PopRound);
        }
        self.push(line, Item::PopClip);
    }

    /// Fill the box of `s`, cut by `s`.
    pub(super) fn cut_rect(&mut self, line: bool, s: Shape, color: u32) {
        if s.is_square() {
            return self.rect(line, s.r, color);
        }
        if color >> 24 != 0 && !s.r.intersect(self.view).is_empty() {
            let shape = self.list.shapes.len() as u32;
            self.list.shapes.push(s);
            self.push(line, Item::Cut { shape, color });
        }
    }

    /// The place in the list that the items go to.
    fn here(&self, line: bool) -> usize {
        if line { self.list.lines.len() } else { self.list.items.len() }
    }

    /// Put the items from `at` on through the effect `e`.
    pub(super) fn through(&mut self, line: bool, at: usize, r: IRect, e: Effect) {
        let k = self.list.effects.len() as u32;
        self.list.effects.push(e);
        let list = if line { &mut self.list.lines } else { &mut self.list.items };
        let len = (list.len() - at) as u32;
        list.insert(at, Item::PushEffect { r, at: k, len });
        list.push(Item::PopEffect);
    }

    /// The background of a box with layers of its own: the color, then each picture from the last to the first.
    #[inline(never)]
    pub(super) fn layers(&mut self, line: bool, set: Pictures, x: Boxed, bg: u32) {
        let styles = self.tree.styles;
        let props = crate::layer::BACKGROUND;
        let images = each(styles, set.get(Property::BackgroundImage));
        let [clip, blend] = [Property::BackgroundClip, Property::BackgroundBlendMode].map(|p| each(styles, set.get(p)));
        let n = images.len();
        // `Bleed` is about a background under the border. Another one is cut by its own box.
        let shape = |w: &str| {
            let s = named(w, x.b, x.style, x.round);
            if x.round.is_some() && !matches!(w, "padding-box" | "content-box" | "fill-box") { x.edge.background(s) } else { s }
        };
        let mut letters: Option<Mask> = None;
        if bg >> 24 != 0 {
            let at = self.here(line);
            let w = word(&clip, n - 1);
            let s = shape(w);
            // Chrome draws only a color of the whole box as one shape.
            let whole = !matches!(w, "padding-box" | "content-box" | "fill-box") && matches!(x.edge, Bleed::Own | Bleed::Shared);
            if s.is_square() || !whole { self.cut_rect(line, s, bg) } else { self.fill(line, s, bg) }
            if w == "text" {
                let m = *letters.get_or_insert_with(|| self.letters(x.i));
                self.through(line, at, s.r, Effect { masks: vec![m], ..Effect::default() });
            }
        }
        for i in (0..n).rev() {
            let at = self.here(line);
            let w = word(&clip, i);
            let s = x.canvas.map_or_else(|| shape(w), |r| Shape::square(r));
            if s.r.intersect(self.view).is_empty() {
                continue;
            }
            self.picture_layer(line, set, props, &images[i], i, x, s);
            if self.here(line) == at {
                continue;
            }
            let masks = if w == "text" { vec![*letters.get_or_insert_with(|| self.letters(x.i))] } else { Vec::new() };
            let mode = Keyword::from_name(word(&blend, i)).or_else(|| Keyword::from_rare_name(word(&blend, i))).unwrap_or(Keyword::Normal);
            // The backdrop of the bottom picture is the color of the box, and nothing when that is clear.
            let blend = if i == n - 1 && bg >> 24 == 0 && x.canvas.is_none() { Keyword::Normal } else { mode };
            if !masks.is_empty() || blend != Keyword::Normal {
                self.through(line, at, s.r, Effect { masks, blend, ..Effect::default() });
            }
        }
    }

    /// The letters inside the fragment `i`, for `background-clip: text`.
    #[inline(never)]
    fn letters(&mut self, i: usize) -> Mask {
        let from = self.list.hidden.len() as u32;
        let at = self.list.lines.len();
        let ink = self.ink.replace(0xff00_0000);
        let f = self.frags[i];
        // The letters of an inline box are not inside its fragment: they come after the boxes of the line.
        let inline = f.end as usize == i + 1;
        let to = if inline { self.frags.len() } else { f.end as usize };
        for j in i + 1..to {
            let g = self.frags[j];
            if inline && g.rect.y >= f.rect.y + f.rect.h {
                break;
            }
            if let FragmentKind::Text { start, end } = g.kind
                && (!inline || self.doc.in_chain(f.node, Some(g.node)))
            {
                self.text(&g, j, start as usize, end as usize);
            }
        }
        self.ink = ink;
        let DisplayList { hidden, lines, .. } = &mut *self.list;
        hidden.extend(lines.drain(at..));
        Mask { from, to: hidden.len() as u32, luminance: false, op: Keyword::Add }
    }

    /// Picture `i` of the layers, cut by `s`.
    #[allow(clippy::too_many_arguments)]
    fn picture_layer(&mut self, line: bool, set: Pictures, p: Props, image: &[Atom], i: usize, x: Boxed, s: Shape) {
        let styles = self.tree.styles;
        let natural = match image {
            [Atom::Url(id)] => match self.doc.css_image(*id) {
                Some(b) => Some((b.0 as f32, b.1 as f32)),
                None => return,
            },
            [Atom::Image(_)] => None,
            _ => return,
        };
        let get = |p| each(styles, set.get(p));
        let mask = p.repeat == Property::MaskRepeat;
        let attachment = if mask { vec![Vec::new()] } else { get(Property::BackgroundAttachment) };
        let origin = get(if mask { Property::MaskOrigin } else { Property::BackgroundOrigin });
        // What the layer moves with: the box, the window, or the content of a scroll container.
        let scrolled = self.areas.and_then(|a| a.get(x.f.node)).filter(|_| word(&attachment, i) == "local");
        let fixed = word(&attachment, i) == "fixed";
        let (area, open) = match scrolled {
            _ if fixed => (IRect { x0: 0, y0: 0, x1: self.lay.view.0 as i32, y1: self.lay.view.1 as i32 }, Some(Item::PushAttach)),
            Some(a) => {
                let r = named("padding-box", x.b, x.style, None).r;
                (IRect { x1: r.x0 + a.content.0.ceil() as i32, y1: r.y0 + a.content.1.ceil() as i32, ..r }, Some(Item::PushScroll(x.f.node)))
            }
            None => (self.placed_in(word(&origin, i), x.f, x.b, x.style), None),
        };
        // The place that the tiles fill, where they are drawn.
        let to = match open {
            Some(_) => area,
            None if !mask && x.canvas.is_none() => s.r.intersect(in_view_of_border(x.style, x.b)),
            None => s.r,
        };
        let (aw, ah) = ((area.x1 - area.x0) as f32, (area.y1 - area.y0) as f32);
        let [sx, sy, px, py] = [p.size[0], p.size[1], p.position[0], p.position[1]].map(get);
        let at = |l: &List, base: f32| l[i % l.len()].first().and_then(|a| a.px(base));
        let (nw, nh) = natural.unwrap_or((aw, ah));
        let cover = match (word(&sx, i), natural) {
            ("cover", Some(_)) => Some(true),
            ("contain", Some(_)) => Some(false),
            _ => None,
        };
        let sides = (at(&sx, aw), at(&sy, ah));
        let Some((w, h)) = crate::layer::fit(cover, sides, (nw, nh), (aw, ah), natural.is_some()) else { return };
        let repeat = get(p.repeat);
        let (rx, ry) = match &repeat[i % repeat.len()][..] {
            [a] => match a.word() {
                "repeat-x" => ("repeat", "no-repeat"),
                "repeat-y" => ("no-repeat", "repeat"),
                w => (w, w),
            },
            [a, b] => (a.word(), b.word()),
            _ => ("repeat", "repeat"),
        };
        let start = |l: &List, free: f32| at(l, free).unwrap_or(0.0).round();
        let (x0, y0) = (area.x0 as f32, area.y0 as f32);
        let mut across = along(rx, w, x0, aw, x0 + start(&px, aw - w));
        let mut down = along(ry, h, y0, ah, y0 + start(&py, ah - h));
        // A side that is `auto` keeps the ratio when `round` changes the other one.
        if natural.is_some() && cover.is_none() {
            if rx == "round" && ry != "round" && sides.1.is_none() {
                let h = (h * across.size / w).round().max(1.0);
                down = along(ry, h, y0, ah, y0 + start(&py, ah - h));
            } else if ry == "round" && rx != "round" && sides.0.is_none() {
                let w = (w * down.size / h).round().max(1.0);
                across = along(rx, w, x0, aw, x0 + start(&px, aw - w));
            }
        }
        if let [Atom::Url(id)] = image
            && !["round", "space"].iter().any(|w| rx == *w || ry == *w)
            && let Some(bitmap) = self.doc.css_image(*id)
        {
            let size = crate::layer::exact(cover, sides, (nw, nh), (aw, ah), true);
            let free = |r: IRect| if open.is_some() || x.canvas.is_some() { [r.x0, r.y0, r.x1, r.y1].map(f64::from) } else { loose(x.f, r) };
            let one = crate::layer::one(bitmap, size, |i, free| at([&px, &py][i], free).unwrap_or(0.0), (rx == "repeat", ry == "repeat"), free(area), free(to), to);
            if let Some((r, part)) = one {
                let k = self.list.layers.len() as u32;
                self.list.layers.push(crate::layer::Layer { bitmap: bitmap.clone(), tile: (1, 1), origin: (r.x0, r.y0), repeat: (false, false), color: 0, part: Some(part) });
                self.cut(line, s);
                if let Some(open) = open {
                    self.push(line, open);
                }
                self.push(line, Item::Layer { r, at: k });
                self.close(line, open);
                return self.uncut(line, s);
            }
        }
        let tile = (across.size.ceil().max(1.0) as u32, down.size.ceil().max(1.0) as u32);
        // One item repeats the tiles that touch, with whole sizes. The others are drawn one by one.
        let joined = |r: Run| r.repeat && r.step == r.size && r.size.fract() == 0.0;
        let seen = to.intersect(if open.is_some() { ALL } else { self.view });
        let span = |r: Run, a: i32, b: i32| -> (i64, i64) {
            if !r.repeat || joined(r) {
                return (0, 1);
            }
            (((a as f32 - r.from - r.size) / r.step).floor() as i64, ((b as f32 - r.from) / r.step).ceil() as i64)
        };
        let (cols, rows) = (span(across, seen.x0, seen.x1), span(down, seen.y0, seen.y1));
        if (cols.1 - cols.0).max(0) * (rows.1 - rows.0).max(0) > MAX_TILES {
            return;
        }
        let repeat = (joined(across), joined(down));
        // One gradient cuts itself, as in `Builder::gradient`.
        let own = natural.is_none() && open.is_none() && !s.is_square() && (cols, rows) == ((0, 1), (0, 1));
        let cut = if own { Shape::square(s.r) } else { s };
        self.cut(line, cut);
        if let Some(open) = open {
            self.push(line, open);
        }
        let mut paint = None;
        // One gradient that does not repeat, or that is as large as the area.
        let ends = (natural.is_none() && open.is_none() && x.canvas.is_none() && (cols, rows) == ((0, 1), (0, 1))).then(|| {
            let free = loose(x.f, area);
            let last = |k: usize, r: &str, size, pos| crate::layer::last(at(size, (free[k + 2] - free[k]) as f32), r != "no-repeat", |room| at(pos, room).unwrap_or(0.0), (free[k], free[k + 2]), ([area.x0, area.y0][k], [area.x1, area.y1][k]));
            (last(0, rx, &sx, &px), last(1, ry, &sy, &py))
        });
        // Chrome asks if the clip inside the border fits in the tile before it goes to whole pixels. So a part of a pixel asks for a second tile.
        let past = natural.is_none() && !mask && matches!(word(&get(Property::BackgroundClip), i), "padding-box" | "content-box" | "fill-box") && {
            let free = loose(x.f, to);
            repeat.0 && free[2] - free[0] > f64::from(tile.0) || repeat.1 && free[3] - free[1] > f64::from(tile.1)
        };
        for row in rows.0..rows.1 {
            for col in cols.0..cols.1 {
                let edge = |r: Run, k: i64| (r.from + k as f32 * r.step).round() as i32;
                let from = (edge(across, col), edge(down, row));
                match image {
                    [Atom::Url(id)] => {
                        let Some(bitmap) = self.doc.css_image(*id) else { continue };
                        let at = self.list.layers.len() as u32;
                        self.list.layers.push(crate::layer::Layer { bitmap: bitmap.clone(), tile, origin: from, repeat, color: 0, part: None });
                        self.push(line, Item::Layer { r: to, at });
                    }
                    [Atom::Image(g)] => {
                        let mut one = *paint.get_or_insert_with(|| crate::gradient::Paint::new(g, tile, from, repeat, x.style.color(Property::TextColor), &mut self.list.ramp));
                        one.origin = from;
                        one.tiled = past;
                        if let Some(ends) = ends {
                            one.end(ends);
                        }
                        if own {
                            one.shape = self.list.shapes.len() as u32;
                            self.list.shapes.push(s);
                        }
                        let at = self.list.gradients.len() as u32;
                        self.list.gradients.push(one);
                        self.push(line, Item::Gradient { r: to, at });
                    }
                    _ => {}
                }
            }
        }
        self.close(line, open);
        self.uncut(line, cut);
    }

    /// The end of what `open` started.
    fn close(&mut self, line: bool, open: Option<Item>) {
        match open {
            Some(Item::PushAttach) => self.push(line, Item::PopAttach),
            Some(_) => self.push(line, Item::PopScroll),
            None => {}
        }
    }

    /// The layers of `mask-*` of the box at the fragment `i`, the bottom one first. `url(#id)` is an SVG `<mask>`.
    #[inline(never)]
    pub(super) fn masks(&mut self, i: usize, f: &Fragment, set: Pictures, style: &ComputedStyle) -> Vec<Mask> {
        let styles = self.tree.styles;
        let images = each(styles, set.get(Property::MaskImage));
        let get = |p| each(styles, set.get(p));
        let (clip, mode, op) = (get(Property::MaskClip), get(Property::MaskMode), get(Property::MaskComposite));
        let b = border_box(f);
        let x = Boxed { f, i, style, b, round: radii(styles, style, f, b), edge: Bleed::Own, canvas: None };
        let mut out = Vec::new();
        for i in (0..images.len()).rev() {
            let at = self.list.items.len();
            let op = Keyword::from_rare_name(word(&op, i)).unwrap_or(Keyword::Add);
            if let [Atom::Url(id)] = images[i][..] && let Some(id) = bare_css::urls::get(id).as_deref().and_then(|u| u.strip_prefix('#')) {
                let (doc, list, r, mut open) = (self.doc, &mut *self.list, f.rect, Vec::new());
                let found = crate::svg::html_mask(doc, styles, id, [r.x, r.y, r.x + r.w, r.y + r.h], &mut |s| list.svg_shape(s, b, &mut open));
                if let Some(luminance) = found {
                    let from = self.list.hidden.len() as u32;
                    let DisplayList { hidden, items, .. } = &mut *self.list;
                    hidden.extend(items.drain(at..));
                    out.push(Mask { from, to: hidden.len() as u32, luminance: luminance && word(&mode, i) != "alpha", op });
                }
                continue;
            }
            let from = self.list.hidden.len() as u32;
            let s = match word(&clip, i) {
                "no-clip" => Shape::square(ALL),
                w => named(w, b, style, x.round),
            };
            self.picture_layer(false, set, crate::layer::MASK, &images[i], i, x, s);
            let DisplayList { hidden, items, .. } = &mut *self.list;
            hidden.extend(items.drain(at..));
            out.push(Mask { from, to: hidden.len() as u32, luminance: word(&mode, i) == "luminance", op });
        }
        out
    }
}
