//! The transforms: `transform`, `translate`, `rotate`, `scale`, `offset-path`, `perspective`. A plain move moves the fragment. Any other one is a
//! `fragment::Turn` with a matrix (`bare_css::transform::Mat`), which paint and the hit test apply.
//!
//! In 3D each box is a flat plane. The matrix of a box is the one of its parent, when the parent has `transform-style: preserve-3d`, times the
//! perspective of the parent, times its own. A box paints into the bitmap of the box around it, so its `Turn` is what is left after the turn of
//! that box is taken off. Boxes in one 3D space paint in the order of the page, not by their depth.

use crate::boxes::Kind;
use crate::fragment::{Fragment, Kind as Frag, Rect, Slide, Turn};
use crate::{Cx, Fast, block};
use bare_css::cascade::{ComputedStyle, Pictures, Styles};
use bare_css::grid::Grid;
use bare_css::rare::{Atom, groups, place};
use bare_css::shapes::{Boxes, outline};
use bare_css::transform::{self as tf, Solid};
use bare_css::values::{Keyword, Length, Property, Value};

/// A transform that is not a plain move: the place of the fragment, and the matrix in the space of its border box.
pub(crate) type Turned = Vec<(usize, Solid)>;

/// Move the boxes that a transform only moves, and give the others. The places are relative to the parent fragment.
pub(crate) fn moves(cx: &mut Cx) -> (Turned, Vec<Slide>) {
    let zero = Value::Length(Length::Px(0.0));
    let plain = |s: &ComputedStyle| s.get(Property::TranslateX) != zero || s.get(Property::TranslateY) != zero;
    let (mut turned, mut slides) = (Vec::new(), Vec::new());
    if !cx.tree.styles.each().any(|s| plain(s) || s.has(groups::TURN)) {
        return (turned, slides);
    }
    for i in 0..cx.out.len() {
        let f = cx.out[i];
        if f.kind != Frag::Box {
            continue;
        }
        let style = cx.tree.style(f.node);
        // Most boxes have no transform: the style says so with less work than the kind of the box.
        if !(plain(style) || style.has(groups::TURN)) || matches!(cx.tree.kind(f.node), Kind::Inline) {
            continue;
        }
        let (dx, dy) = if style.has(groups::TURN) || matches!(style.get(Property::TranslateX), Value::Grid(_)) {
            let Some(m) = matrix(cx, i, &f, style) else { continue };
            match tf::only_moves(&m) {
                Some(by) if !solid(style) => by,
                _ => {
                    turned.push((i, m));
                    continue;
                }
            }
        } else {
            // The move is not a layout length: nothing cuts it to 1/64 px.
            let of = |p, base| match style.get(p) {
                Value::Length(Length::Px(x)) => x,
                Value::Length(Length::Percent(p)) => base * p / 100.0,
                v => block::resolve(cx, v, Some(base)).unwrap_or(0.0),
            };
            (of(Property::TranslateX, f.rect.w), of(Property::TranslateY, f.rect.h))
        };
        cx.out[i].rect.x += dx;
        cx.out[i].rect.y += dy;
        if (dx.fract(), dy.fract()) != (0.0, 0.0) {
            slides.push(Slide { frag: i as u32, dx, dy });
        }
    }
    (turned, slides)
}

/// Can the place of the box in 3D count, when its own matrix only moves it: its back is hidden, or it carries the space of its children?
fn solid(style: &ComputedStyle) -> bool {
    let set = style.pictures();
    set.find(Property::BackfaceVisibility).is_some() || set.find(Property::TransformStyle).is_some()
}

/// The own matrix of a box. `None` when it has no transform and nothing in 3D asks for one.
#[cold]
fn matrix(cx: &Cx, i: usize, f: &Fragment, style: &ComputedStyle) -> Option<Solid> {
    use Property as P;
    let (w, h) = (f.rect.w, f.rect.h);
    let set = style.pictures();
    let styles = cx.tree.styles;
    let mut m = tf::SOLID_ID;
    let mut any = solid(style);
    let mut then = |step: Solid| {
        any = true;
        m = tf::mul_solid(&m, &step);
    };
    singles(styles, set, w, h, &mut then);
    let word;
    let mut one = [Atom::Num(0.0)];
    let origin = match style.picture(P::TransformOrigin) {
        Value::Grid(o) => match styles.grid(o) {
            Grid::Origin(o) => Some(o.0),
            _ => None,
        },
        _ => None,
    };
    let (ox, oy) = tf::origin(origin.map(|o| (o[0], o[1])), w, h);
    let oz = if let Some([_, _, Length::Px(z)]) = origin { z } else { 0.0 };
    if let Some(v) = set.find(P::OffsetPath) {
        word = match v {
            Value::Keyword(k) => [Atom::Word(k.name().into())],
            _ => [Atom::Num(0.0)],
        };
        let l = if let Value::Keyword(_) = v { &word[..] } else { list(styles, v, &mut one) };
        if let Some(step) = along(cx, i, f, style, l, (ox, oy)) {
            then(step);
        }
    }
    match style.get(P::TranslateX) {
        Value::Grid(g) => {
            if let Grid::Transform(steps) = styles.grid(g) {
                then(tf::solid(steps, w, h));
            }
        }
        x => {
            let of = |v, base| block::resolve(cx, v, Some(base)).map_or(0.0, f64::from);
            let (x, y) = (of(x, w), of(style.get(P::TranslateY), h));
            if (x, y) != (0.0, 0.0) {
                then(tf::shift(x, y, 0.0));
            }
        }
    }
    if m == tf::SOLID_ID {
        return any.then_some(m);
    }
    Some(tf::about_solid(&m, (ox.into(), oy.into(), oz.into())))
}

/// The steps of `translate`, `rotate` and `scale`, in their order, for a box of `w` by `h`.
pub fn singles(styles: &Styles, set: Pictures, w: f32, h: f32, then: &mut dyn FnMut(Solid)) {
    use Property as P;
    let mut one = [Atom::Num(0.0)];
    if let Some(v) = set.find(P::Translate) {
        let l = list(styles, v, &mut one);
        let at = |i: usize, base: f32| l.get(i).and_then(|a: &Atom| a.px(base)).map_or(0.0, f64::from);
        then(tf::shift(at(0, w), at(1, h), at(2, 0.0)));
    }
    if let Some(v) = set.find(P::Rotate) {
        let l = list(styles, v, &mut one);
        let deg = l.iter().find_map(|a| if let Atom::Angle(d) = a { Some(f64::from(*d)) } else { None }).unwrap_or(0.0);
        let n: Vec<f64> = l.iter().filter_map(|a| if let Atom::Num(n) = a { Some(f64::from(*n)) } else { None }).collect();
        let axis = match (l.iter().map(Atom::word).find(|w| !w.is_empty()), &n[..]) {
            (Some("x"), _) => (1.0, 0.0, 0.0),
            (Some("y"), _) => (0.0, 1.0, 0.0),
            (_, &[x, y, z]) => (x, y, z),
            _ => (0.0, 0.0, 1.0),
        };
        then(tf::turn(axis, deg));
    }
    if let Some(v) = set.find(P::Scale) {
        let n: Vec<f64> = list(styles, v, &mut one).iter().filter_map(|a| a.num().map(f64::from)).collect();
        if let Some(&x) = n.first() {
            let mut s = tf::SOLID_ID;
            (s[0], s[5], s[10]) = (x, n.get(1).copied().unwrap_or(x), n.get(2).copied().unwrap_or(1.0));
            then(s);
        }
    }
}

/// The atoms of a value. A value of one atom goes in `one`.
fn list<'a>(styles: &'a Styles, v: Value, one: &'a mut [Atom; 1]) -> &'a [Atom] {
    match v {
        Value::Grid(g) => match styles.grid(g) {
            Grid::Rare(r) => &r.0,
            _ => &[],
        },
        Value::Number(n) => {
            one[0] = Atom::Num(n);
            one
        }
        Value::Length(Length::Calc(i)) => {
            let at = |b| styles.calc_at(i, b);
            let px = at(0.0);
            one[0] = Atom::Calc(vec![bare_css::calc::Linear::of(px, at(100.0) - px)]);
            one
        }
        Value::Length(l) => {
            one[0] = Atom::Len(l);
            one
        }
        _ => &[],
    }
}

/// The move and the turn of `offset-path`, in the space of the border box whose `transform-origin` is `origin`.
fn along(cx: &Cx, i: usize, f: &Fragment, style: &ComputedStyle, path: &[Atom], origin: (f32, f32)) -> Option<Solid> {
    use Property as P;
    let set = style.pictures();
    // The containing block, from the corner of the box.
    let around = cx.out[..i].iter().rposition(|p| p.end as usize > i && p.kind == Frag::Box).map_or(f.rect, |p| cx.out[p].rect);
    let r = [-f.rect.x, -f.rect.y, around.w - f.rect.x, around.h - f.rect.y];
    let mut one = [Atom::Num(0.0)];
    let position = match set.find(P::OffsetPosition) {
        Some(v @ Value::Grid(_)) => place(list(cx.tree.styles, v, &mut one)).map(|[x, y]| {
            let of = |(a, far): (Atom, bool), lo: f32, hi: f32| a.px(hi - lo).map_or((lo + hi) / 2.0, |v| if far { hi - v } else { lo + v });
            (of(x, r[0], r[2]), of(y, r[1], r[3]))
        }),
        _ => None,
    };
    let distance = |len: f32| match set.find(P::OffsetDistance) {
        Some(v) => block::resolve(cx, v, Some(len)).unwrap_or(0.0),
        None => 0.0,
    };
    let (point, deg) = match path.iter().find_map(|a| if let Atom::Func(n, v) = a { Some((&**n, &v[..])) } else { None }) {
        Some(("ray", v)) => {
            let deg = v.iter().find_map(|a| if let Atom::Angle(d) = a { Some(*d) } else { None }).unwrap_or(0.0);
            let (x, y) = position.unwrap_or(((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0));
            let (dx, dy) = ((x - r[0]).abs().min((r[2] - x).abs()), (y - r[1]).abs().min((r[3] - y).abs()));
            let (fx, fy) = ((x - r[0]).abs().max((r[2] - x).abs()), (y - r[1]).abs().max((r[3] - y).abs()));
            let (s, c) = deg.to_radians().sin_cos();
            let len = match v.iter().map(Atom::word).find(|w| !w.is_empty() && *w != "contain" && *w != "at") {
                Some("closest-corner") => dx.hypot(dy),
                Some("farthest-side") => fx.max(fy),
                Some("farthest-corner") => fx.hypot(fy),
                Some("sides") => (if s > 0.0 { (r[2] - x) / s } else if s < 0.0 { (r[0] - x) / s } else { f32::INFINITY }).min(if c > 0.0 { (y - r[1]) / c } else if c < 0.0 { (y - r[3]) / c } else { f32::INFINITY }),
                _ => dx.min(dy),
            };
            let d = distance(len);
            ((x + s * d, y - c * d), deg - 90.0)
        }
        shape => {
            // `path()` starts at the corner of the box itself, unless the page gives a position.
            let own = matches!(shape, Some(("path", _)));
            let area = if own { position.map_or([0.0, 0.0, f.rect.w, f.rect.h], |(x, y)| [x, y, x, y]) } else { r };
            let boxes = Boxes { border: area, padding: area, content: area, margin: area };
            let shape = outline(path, &boxes, area)?;
            let mut pts: Vec<(f32, f32)> = shape.subs.first()?.pts.clone();
            let closed = shape.subs[0].closed;
            if closed {
                pts.push(pts[0]);
            }
            let step = |i: usize| (pts[i + 1].0 - pts[i].0).hypot(pts[i + 1].1 - pts[i].1);
            let len: f32 = (0..pts.len().saturating_sub(1)).map(step).sum();
            let mut d = distance(len);
            d = if closed && len > 0.0 && d != len { d.rem_euclid(len) } else { d.clamp(0.0, len) };
            let mut at = (*pts.first()?, 0.0);
            for i in 0..pts.len() - 1 {
                let n = step(i);
                if n == 0.0 {
                    continue;
                }
                let (a, b) = (pts[i], pts[i + 1]);
                let t = (d / n).min(1.0);
                at = ((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), (b.1 - a.1).atan2(b.0 - a.0).to_degrees());
                if d <= n {
                    break;
                }
                d -= n;
            }
            at
        }
    };
    let mut one = [Atom::Num(0.0)];
    let turn = match set.find(P::OffsetRotate) {
        None => deg,
        Some(Value::Keyword(k)) => if k.name() == "reverse" { deg + 180.0 } else { deg },
        Some(v) => {
            let l = list(cx.tree.styles, v, &mut one);
            let own = l.iter().find_map(|a| if let Atom::Angle(d) = a { Some(*d) } else { None }).unwrap_or(0.0);
            own + match l.iter().map(Atom::word).find(|w| !w.is_empty()) {
                Some("auto") => deg,
                Some("reverse") => deg + 180.0,
                _ => 0.0,
            }
        }
    };
    let mut one = [Atom::Num(0.0)];
    let anchor = match set.find(P::OffsetAnchor) {
        Some(v @ Value::Grid(_)) => place(list(cx.tree.styles, v, &mut one)).map_or(origin, |[x, y]| {
            let of = |(a, far): (Atom, bool), base: f32| a.px(base).map_or(base / 2.0, |v| if far { base - v } else { v });
            (of(x, f.rect.w), of(y, f.rect.h))
        }),
        _ => origin,
    };
    // `matrix` turns the whole about the origin: the anchor goes to the point, and the turn is about the anchor.
    let s = tf::mul_solid(&tf::shift(f64::from(point.0 - anchor.0), f64::from(point.1 - anchor.1), 0.0), &tf::about_solid(&tf::turn((0.0, 0.0, 1.0), turn.into()), (f64::from(anchor.0 - origin.0), f64::from(anchor.1 - origin.1), 0.0)));
    Some(s)
}

/// The matrix of a box in the space that it is in, and the one of what draws it.
struct Space<'a, 'b> {
    cx: &'a Cx<'b>,
    own: Fast<(usize, Solid)>,
}

impl Space<'_, '_> {
    fn style(&self, n: bare_html::dom::NodeId) -> Option<&ComputedStyle> {
        self.cx.tree.styles.style(n).filter(|s| s.has(groups::TURN))
    }

    /// The matrix, on the page, of the box `n` (its fragment is before the place `i`) and of the 3D space around it.
    fn total(&self, n: bare_html::dom::NodeId, depth: u32) -> Solid {
        let around = self.around(n, depth);
        match self.own.get(&(n.index() as u32)) {
            Some((i, m)) => {
                let r = self.cx.out[*i].rect;
                tf::mul_solid(&around, &tf::about_solid(m, (r.x.into(), r.y.into(), 0.0)))
            }
            None => around,
        }
    }

    /// What the parent of `n` gives to it: its space, if it keeps one, and its perspective.
    fn around(&self, n: bare_html::dom::NodeId, depth: u32) -> Solid {
        let Some(p) = self.cx.tree.doc.flat_parent(n) else { return tf::SOLID_ID };
        let Some(style) = self.style(p) else { return tf::SOLID_ID };
        let set = style.pictures();
        let mut m = if depth < 64 && set.find(Property::TransformStyle).is_some() { self.total(p, depth + 1) } else { tf::SOLID_ID };
        if let Some(Value::Length(Length::Px(d))) = set.find(Property::Perspective)
            && let Some(f) = self.cx.out.iter().find(|f| f.node == p && f.kind == Frag::Box)
        {
            let Rect { x, y, w, h } = f.rect;
            let mut one = [Atom::Num(0.0)];
            let of = |(a, far): (Atom, bool), base: f32| a.px(base).map_or(base / 2.0, |v| if far { base - v } else { v });
            let (ox, oy) = match set.find(Property::PerspectiveOrigin) {
                Some(Value::Grid(g)) => match self.cx.tree.styles.grid(g) {
                    Grid::Rare(r) => place(&r.0).map_or((w / 2.0, h / 2.0), |[a, b]| (of(a, w), of(b, h))),
                    _ => (w / 2.0, h / 2.0),
                },
                Some(v) => place(list(self.cx.tree.styles, v, &mut one)).map_or((w / 2.0, h / 2.0), |[a, b]| (of(a, w), of(b, h))),
                None => (w / 2.0, h / 2.0),
            };
            m = tf::mul_solid(&m, &tf::about_solid(&tf::perspective(d), (f64::from(x + ox), f64::from(y + oy), 0.0)));
        }
        m
    }
}

/// The turns of the page, now that the fragments have their places on it.
pub(crate) fn turns(cx: &Cx, turned: Turned) -> Vec<Turn> {
    if turned.is_empty() {
        return Vec::new();
    }
    let space = Space { cx, own: turned.iter().map(|&(i, m)| (cx.out[i].node.index() as u32, (i, m))).collect() };
    let mut out: Vec<Turn> = turned.iter().filter_map(|&(i, _)| {
        let f = &cx.out[i];
        let style = cx.tree.style(f.node);
        let total = space.total(f.node, 0);
        let mut m = tf::project(&total);
        // The bitmap of the parent goes under the matrix of its own.
        if let Some(p) = cx.tree.doc.flat_parent(f.node).filter(|&p| space.style(p).is_some_and(|s| s.pictures().find(Property::TransformStyle).is_some())) {
            let back = tf::invert(tf::project(&space.total(p, 0)));
            m = back.map_or(m, |b| tf::mul_mat(&b, &m));
        }
        let hidden = style.has(groups::TURN) && style.pictures().find(Property::BackfaceVisibility) == Some(Value::Keyword(Keyword::Hidden)) && tf::shows_back(&total);
        if hidden {
            m = [0.0; 9];
        }
        let same = m.iter().zip([1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]).all(|(a, b): (&f32, f32)| (a - b).abs() < 1e-5);
        (!same).then(|| Turn { node: f.node.index() as u32, frag: i as u32, m })
    }).collect();
    out.sort_unstable_by_key(|t| t.node);
    out
}
