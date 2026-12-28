//! The effects of a box: which properties make it paint as one unit, and the `Effect` of its `filter`, `clip-path`, `mask-*` and
//! `mix-blend-mode`. An element with none of these properties never gets here.

use super::*;
use crate::effect::{Effect, Op, color_matrix};
use bare_css::cascade::Pictures;
use bare_css::grid::Grid;
use bare_css::rare::Atom;
use bare_css::shapes::{Outline, outline};
use bare_layout::shape_outside::boxes_of;

/// The atoms of a value that is a list.
pub(crate) fn atoms(styles: &Styles, v: Value) -> Option<&[Atom]> {
    match v {
        Value::Grid(i) => match styles.grid(i) {
            Grid::Rare(r) => Some(&r.0),
            _ => None,
        },
        _ => None,
    }
}

/// The offset of `object-position` in the room of `w` by `h` pixels that is left.
#[inline(never)]
pub(super) fn placed(styles: &Styles, v: Value, w: f32, h: f32) -> (f32, f32) {
    let one;
    let list = match v {
        Value::Length(l) => {
            one = [Atom::Len(l)];
            &one[..]
        }
        Value::Keyword(k) => {
            one = [Atom::Word(k.name().into())];
            &one[..]
        }
        v => atoms(styles, v).unwrap_or(&[]),
    };
    let Some([x, y]) = bare_css::rare::place(list) else { return (w / 2.0, h / 2.0) };
    let at = |(a, end): (Atom, bool), room: f32| {
        let d = a.px(room).unwrap_or(0.0);
        if end { room - d } else { d }
    };
    (at(x, w), at(y, h))
}

/// Does a property that few elements use make the box paint as one unit (a stacking context)? `hit.rs` asks the same.
pub(crate) fn unit(styles: &Styles, style: &ComputedStyle) -> bool {
    style.has(groups::BOX) && unit_of(styles, style)
}

/// A mask that is one picture over a plain color is an icon: only its color is masked, and it stays in the flow of painting.
#[inline(never)]
fn unit_of(styles: &Styles, style: &ComputedStyle) -> bool {
    use Property as P;
    let set = style.pictures();
    let words = |v: Value, list: &[&str]| atoms(styles, v).is_some_and(|l| l.iter().any(|a| list.contains(&a.word())));
    set.iter().any(|(p, v)| match p {
        P::BackdropFilter | P::Isolation | P::Filter | P::ClipPath | P::MixBlendMode | P::Perspective | P::OffsetPath | P::Translate | P::Scale | P::Rotate => true,
        P::TransformStyle => true,
        P::MaskImage => !icon(set, style),
        P::Contain => matches!(v, Value::Keyword(Keyword::Paint | Keyword::Layout | Keyword::Strict | Keyword::Content)) || words(v, &["paint", "layout"]),
        P::WillChange => words(v, &["opacity", "transform", "filter", "clip-path", "mask", "mix-blend-mode", "isolation", "perspective", "translate", "rotate", "scale", "backdrop-filter", "z-index", "position"]),
        _ => false,
    })
}

/// Does the style say that the box will move or fade (`will-change`), or change what is behind it (`backdrop-filter`)?
pub(super) fn lifted(styles: &Styles, style: &ComputedStyle) -> bool {
    let list = ["transform", "translate", "rotate", "scale", "opacity", "filter", "backdrop-filter"];
    let set = style.pictures();
    let behind = |v| matches!(v, Value::Length(_)) || atoms(styles, v).is_some_and(|l| !l.is_empty());
    set.find(Property::BackdropFilter).is_some_and(behind) || set.find(Property::WillChange).is_some_and(|v| atoms(styles, v).is_some_and(|l| l.iter().any(|a| list.contains(&a.word()))))
}

/// Is the mask of the style one picture in its usual place, over a plain color?
pub(super) fn icon(set: Pictures, style: &ComputedStyle) -> bool {
    use Property as P;
    let plain = |(p, v): (P, Value)| match p {
        P::MaskSizeX | P::MaskSizeY | P::MaskPositionX | P::MaskPositionY => !matches!(v, Value::Grid(_)),
        P::MaskRepeat => matches!(v, Value::Keyword(Keyword::NoRepeat | Keyword::RepeatX | Keyword::RepeatY)),
        P::MaskClip | P::MaskOrigin | P::MaskMode => false,
        _ => true,
    };
    set.iter().all(plain) && matches!(set.get(Property::MaskImage), Value::Number(_)) && crate::svg::id_of_number(set.get(Property::MaskImage)).is_none() && set.find(Property::BackgroundImage).is_none() && style.color(Property::BackgroundColor).a > 0
}

/// The shape of `clip-path` in page pixels. `None` for no clip.
pub(crate) fn clip_shape(styles: &Styles, style: &ComputedStyle, r: bare_layout::fragment::Rect) -> Option<Outline> {
    let v = style.pictures().find(Property::ClipPath)?;
    let word;
    let list = match v {
        Value::Keyword(k) => {
            word = [Atom::Word(k.name().into())];
            &word[..]
        }
        v => atoms(styles, v)?,
    };
    let boxes = boxes_of(r, style);
    outline(list, &boxes, boxes.border)
}

/// The steps of a `filter` list. An address (an SVG filter) is left out.
pub(super) fn ops(styles: &Styles, style: &ComputedStyle, v: Value) -> Vec<Op> {
    if let Value::Length(Length::Px(s)) = v {
        return vec![Op::Blur(s)];
    }
    let list = atoms(styles, v).unwrap_or(&[]);
    list.iter()
        .filter_map(|a| {
            let Atom::Func(name, v) = a else { return None };
            Some(match &**name {
                "blur" => Op::Blur(v.first().and_then(|a| a.px(0.0)).filter(|s| *s > 0.0)?),
                "drop-shadow" => {
                    let n: Vec<f32> = v.iter().filter_map(|a| a.px(0.0)).collect();
                    Op::Shadow { dx: *n.first()?, dy: *n.get(1)?, sigma: n.get(2).copied().unwrap_or(0.0).max(0.0), color: ink_of(v, style) }
                }
                "hue-rotate" => Op::Matrix(color_matrix(name, v.first().map_or(0.0, |a| if let Atom::Angle(d) = a { *d } else { 0.0 }))?),
                _ => Op::Matrix(color_matrix(name, v.first().and_then(Atom::num).unwrap_or(1.0))?),
            })
        })
        .collect()
}

/// The color in a list of atoms, or the color of the element.
pub(super) fn ink_of(list: &[Atom], style: &ComputedStyle) -> u32 {
    let c = list.iter().find_map(|a| if let Atom::Color(c) = a { *c } else { None });
    argb(c.unwrap_or(style.color(Property::TextColor)))
}

pub(super) fn blend(style: &ComputedStyle) -> Keyword {
    match style.pictures().get(Property::MixBlendMode) {
        Value::Keyword(k) => k,
        _ => Keyword::Normal,
    }
}

/// What `Builder::effect` opened.
pub(super) enum Open {
    Nothing,
    /// Nothing of the box shows.
    Hidden,
    /// `PushClip`.
    Clip,
    /// The place of `PushEffect` in the list.
    Effect(usize),
}

impl Builder<'_> {
    /// How far the fragment paints out of its border box, at the left, the top, the right and the bottom.
    #[inline(never)]
    pub(super) fn spill(&self, style: &ComputedStyle) -> [i32; 4] {
        use Property as P;
        let set = style.pictures();
        let (mut out, mut sides) = (0.0f32, [0.0f32; 4]);
        for (p, v) in set.iter() {
            out = out.max(match p {
                P::BoxShadow => match v {
                    Value::Grid(i) => match self.tree.styles.grid(i) {
                        Grid::Shadows(l) => {
                            for s in l.iter().filter(|s| !s.inset) {
                                let px = |l| if let Length::Px(x) = l { x } else { 0.0 };
                                let (x, y, all) = (px(s.x), px(s.y), (px(s.blur) * 1.5).ceil() + px(s.spread));
                                sides = [sides[0].max(all - x), sides[1].max(all - y), sides[2].max(all + x), sides[3].max(all + y)];
                            }
                            0.0
                        }
                        _ => 0.0,
                    },
                    _ => 0.0,
                },
                P::OutlineStyle => (width_of(set, P::OutlineWidth) + width_of(set, P::OutlineOffset)).max(0.0),
                P::TextShadow => atoms(self.tree.styles, v).unwrap_or(&[]).split(|a| *a == Atom::Comma).map(|s| {
                    let n: Vec<f32> = s.iter().filter_map(|a| a.px(0.0)).collect();
                    n.iter().take(2).map(|x| x.abs()).fold(0.0, f32::max) + n.get(2).copied().unwrap_or(0.0) * 1.5
                }).fold(0.0, f32::max),
                P::TextStrokeWidth => width_of(set, p),
                P::TextEmphasisStyle => style.px(P::FontSize),
                P::Filter => crate::effect::reach(&ops(self.tree.styles, style, v)),
                P::BorderImageOutset => match v {
                    Value::Length(Length::Px(x)) => x,
                    v => {
                        let widest = [P::BorderTopWidth, P::BorderRightWidth, P::BorderBottomWidth, P::BorderLeftWidth].iter().fold(0.0f32, |m, &p| m.max(style.px(p)));
                        let one = |a: &Atom| if let Atom::Num(n) = a { n * widest } else { a.px(0.0).unwrap_or(0.0) };
                        if let Value::Number(n) = v { n * widest } else { atoms(self.tree.styles, v).unwrap_or(&[]).iter().map(one).fold(0.0, f32::max) }
                    }
                },
                _ => 0.0,
            });
        }
        sides.map(|s| s.max(out).ceil().min(4096.0) as i32)
    }

    /// Open the effect of the box at the fragment `i`, if it has one. `end_effect` closes it.
    #[inline(never)]
    pub(super) fn effect(&mut self, i: usize, f: &Fragment, style: &ComputedStyle) -> Open {
        let set = style.pictures();
        let styles = self.tree.styles;
        let ops = set.find(Property::Filter).map_or_else(Vec::new, |v| ops(styles, style, v));
        let shape = clip_shape(styles, style, f.rect).or_else(|| self.clip_ref(set, f));
        let masked = set.find(Property::MaskImage).is_some() && !icon(set, style);
        if ops.is_empty() && !masked {
            let Some(shape) = &shape else { return Open::Nothing };
            // A plain box needs no effect.
            let square = match &shape.subs[..] {
                [] => return Open::Hidden,
                [s] => matches!(s.pts[..], [a, b, c, d] if a.1 == b.1 && b.0 == c.0 && c.1 == d.1 && d.0 == a.0),
                _ => false,
            };
            // Skia cuts at whole pixels when each side is less than 1/8 px from one.
            let whole = |b: &[f32; 4]| b[0] >= b[2] || b[1] >= b[3] || b.iter().all(|v| (v - v.round()).abs() < 0.125);
            if let (true, Some(b)) = (square, shape.bounds().filter(whole)) {
                let r = IRect { x0: snap(b[0]), y0: snap(b[1]), x1: snap(b[2]), y1: snap(b[3]) };
                if r.intersect(self.view).is_empty() {
                    return Open::Hidden;
                }
                self.list.items.push(Item::PushClip(r));
                self.clips.push(r);
                return Open::Clip;
            }
        }
        let mut r = self.extent(i);
        if ops.is_empty() && let Some(b) = shape.as_ref().and_then(Outline::bounds) {
            r = r.intersect(out_box(b));
        }
        let by = crate::effect::reach(&ops).ceil().min(4096.0) as i32;
        let v = self.view;
        r = r.intersect(IRect { x0: v.x0.saturating_sub(by), y0: v.y0.saturating_sub(by), x1: v.x1.saturating_add(by), y1: v.y1.saturating_add(by) });
        if r.is_empty() {
            return Open::Hidden;
        }
        let clip = shape.map(|s| {
            let from = self.list.points.len() as u32;
            self.list.points.extend(s.points());
            (from, self.list.points.len() as u32 - from, s.evenodd)
        });
        let masks = if masked { self.masks(i, f, set, style) } else { Vec::new() };
        Open::Effect(self.list.open_effect(r, Effect { ops, clip, masks, ..Effect::default() }))
    }

    /// The shape of `clip-path: url(#id)`. An address with no `<clipPath>` clips nothing.
    fn clip_ref(&self, set: Pictures, f: &Fragment) -> Option<Outline> {
        let id = crate::svg::id_of(self.tree.styles, set.find(Property::ClipPath)?)?;
        let r = f.rect;
        let (pts, evenodd) = crate::svg::html_clip(self.doc, self.tree.styles, &id, [r.x, r.y, r.x + r.w, r.y + r.h])?;
        let subs = pts.split(|p| p.0.is_nan()).filter(|s| !s.is_empty()).map(|s| bare_css::path::Sub { pts: s.to_vec(), closed: true }).collect();
        Some(Outline { subs, evenodd })
    }

    pub(super) fn end_effect(&mut self, open: Open) {
        match open {
            Open::Effect(at) => self.list.close_effect(at),
            Open::Clip => {
                self.list.items.push(Item::PopClip);
                self.clips.pop();
            }
            _ => {}
        }
    }

    /// `backdrop-filter`, cut by the round corners of the box.
    #[inline(never)]
    pub(super) fn backdrop(&mut self, f: &Fragment, style: &ComputedStyle) {
        let Some(v) = style.pictures().find(Property::BackdropFilter) else { return };
        let b = border_box(f);
        let round = radii(self.tree.styles, style, f, b);
        if let (None, Value::Length(Length::Px(sigma))) = (round, v) {
            if sigma > 0.0 {
                self.list.items.push(Item::Backdrop { r: b, sigma });
            }
            return;
        }
        let ops = ops(self.tree.styles, style, v);
        if ops.is_empty() {
            return;
        }
        let clip = round.map(|s| {
            let from = self.list.points.len() as u32;
            let r = s.r;
            self.list.points.extend(bare_css::shapes::rounded([r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32], s.rad));
            (from, self.list.points.len() as u32 - from, false)
        });
        let at = self.list.effects.len() as u32;
        self.list.effects.push(Effect { ops, clip, ..Effect::default() });
        self.list.items.push(Item::BackdropEffect { r: b, at });
    }
}

/// A width in pixels from the set: `thin`, `medium` and `thick` are 1, 3 and 5.
pub(super) fn width_of(set: Pictures, p: Property) -> f32 {
    match set.get(p) {
        Value::Length(Length::Px(x)) => x,
        Value::Keyword(Keyword::Thin) => 1.0,
        Value::Keyword(Keyword::Thick) => 5.0,
        Value::Keyword(Keyword::Medium) => 3.0,
        _ => 0.0,
    }
}
