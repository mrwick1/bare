//! Where the look of an SVG element comes from. A property has a value from the cascade (a style sheet, the `style` attribute) or from an
//! attribute of the element. The cascade beats the attribute of the same element, and an inherited property goes up to the `<svg>`.
//!
//! The attributes are not in the cascade: an icon with `stroke-width=2` would then need a set of picture values for each of its elements.
//! So a page with no SVG property in its style sheets reads attributes only (`On::css` is false).
//!
//! A gap: a style sheet that gives a property its starting value (`stroke-width: 1px`) does not beat the attribute, because the cascade does
//! not keep a starting value.

use super::{GeometryMath, Map, Span, alpha, attr, extent, inline, num, transform};
use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::grid::Grid;
use bare_css::rare::{Atom, Rare, groups};
use bare_css::transform as tf;
use bare_css::values::{Keyword, Length, Property, Value};
use bare_html::dom::{Document, NodeId};

/// The `<svg>` `root` that is drawn.
#[derive(Clone, Copy)]
pub(super) struct On<'a> {
    pub doc: &'a Document,
    /// `None` for the geometry of one element, which reads the attributes only.
    pub styles: Option<&'a Styles>,
    pub root: NodeId,
    /// The width and the height of the user space: what a percent is of.
    pub view: (f32, f32),
    /// Has a style of the page an SVG property?
    pub css: bool,
    /// Has a style of the page a property of the group of `clip-path`?
    pub boxes: bool,
    /// How deep we are in markers, clips and masks that use each other.
    pub depth: u8,
    /// The `<use>` elements that we are in, from the outside in: the element that each one shows, and the `<use>`.
    pub via: [Option<(NodeId, NodeId)>; 4],
}

/// A value from the cascade, or the text of an attribute.
#[derive(Clone, Copy)]
pub(super) enum Given<'a> {
    Css(Value),
    Text(&'a str),
}

impl<'a> Given<'a> {
    /// The word, in lowercase as the cascade has it. An attribute keeps its case.
    pub fn word(self) -> &'a str {
        match self {
            Given::Css(Value::Keyword(k)) => k.name(),
            Given::Css(_) => "",
            Given::Text(t) => t.trim(),
        }
    }

    /// A length in user units. `of`: what a percent is of.
    pub fn len(self, of: f32) -> Option<f32> {
        match self {
            Given::Css(Value::Length(Length::Px(x)) | Value::Number(x)) => Some(x),
            Given::Css(Value::Length(Length::Percent(p))) => Some(p * of / 100.0),
            Given::Css(_) => None,
            Given::Text(t) => match t.trim().strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n * of / 100.0),
                None => num(t),
            },
        }
    }

    pub fn alpha(self) -> Option<f32> {
        match self {
            Given::Css(Value::Number(n)) => Some(n.clamp(0.0, 1.0)),
            Given::Css(_) => None,
            Given::Text(t) => alpha(t),
        }
    }
}

/// The words of `paint-order` in the order of painting: 0 the fill, 1 the stroke, 2 the markers. What is not named comes after.
pub(crate) fn order<'a>(words: impl Iterator<Item = &'a str>) -> [u8; 3] {
    let mut out: Vec<u8> = words.filter_map(|w| ["fill", "stroke", "markers"].iter().position(|k| *k == w).map(|i| i as u8)).collect();
    out.extend([0, 1, 2]);
    let mut n = 0;
    let mut done = [0; 3];
    for i in out {
        if n < 3 && !done[..n].contains(&i) {
            done[n] = i;
            n += 1;
        }
    }
    done
}

/// `paint-order` from the cascade.
pub(crate) fn order_of(styles: &Styles, v: Value) -> [u8; 3] {
    match v {
        Value::Keyword(k) => order(std::iter::once(k.name())),
        Value::Grid(g) => match styles.grid(g) {
            Grid::Rare(Rare(l)) => order(l.iter().map(Atom::word)),
            _ => [0, 1, 2],
        },
        _ => [0, 1, 2],
    }
}

/// `id_of` for a value of one address.
pub(crate) fn id_of_number(v: Value) -> Option<String> {
    let Value::Number(n) = v else { return None };
    bare_css::urls::get(n as u32)?.strip_prefix('#').map(str::to_string)
}

/// The `id` in `url(#id)`, from the cascade.
pub(crate) fn id_of(styles: &Styles, v: Value) -> Option<String> {
    let url = match v {
        Value::Number(n) => bare_css::urls::get(n as u32)?,
        Value::Grid(g) => match styles.grid(g) {
            Grid::Rare(Rare(l)) => match l[..] {
                [Atom::Url(id)] => bare_css::urls::get(id)?,
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };
    url.strip_prefix('#').map(str::to_string)
}

impl<'a> On<'a> {
    /// `used`: `Styles::groups` of the page.
    pub fn new(doc: &'a Document, styles: Option<&'a Styles>, used: u32, root: NodeId, area: (f32, f32)) -> On<'a> {
        let view = super::view_box(doc, root).map_or(area, |v| (v.2, v.3));
        On { doc, styles, root, view, css: used & groups::SVG != 0, boxes: used & groups::BOX != 0, depth: 0, via: [None; 4] }
    }

    pub fn style(&self, node: NodeId) -> Option<&'a ComputedStyle> {
        self.styles.and_then(|s| s.style(node))
    }

    /// What a percent of a radius or of a stroke is of.
    pub fn diagonal(&self) -> f32 {
        ((self.view.0 * self.view.0 + self.view.1 * self.view.1) / 2.0).sqrt()
    }

    fn cascade(&self, node: NodeId, p: Property) -> Option<Value> {
        self.style(node).filter(|s| s.has(groups::SVG)).and_then(|s| s.pictures().find(p))
    }

    /// A property that is not inherited.
    pub fn own(&self, node: NodeId, name: &str, p: Property) -> Option<Given<'a>> {
        if self.css && let Some(v) = self.cascade(node, p) {
            return Some(Given::Css(v));
        }
        inline(self.doc, node, name).or_else(|| attr(self.doc, node, name)).map(Given::Text)
    }

    /// An inherited property, from the nearest element up to the `<svg>` that gives it.
    pub fn nearest(&self, node: NodeId, name: &str, p: Property) -> Option<Given<'a>> {
        let mut n = Some(node);
        while let Some(e) = n {
            let up = self.up(e);
            // An inherited value belongs to the element above. Above the `<svg>` nothing is asked, but its own attribute comes first.
            let css = if self.css { self.cascade(e, p) } else { None };
            if css.is_some() && up.is_some_and(|u| self.cascade(u, p) != css) {
                return css.map(Given::Css);
            }
            if let Some(t) = inline(self.doc, e, name).or_else(|| attr(self.doc, e, name)) {
                return Some(Given::Text(t));
            }
            if up.is_none() {
                return css.map(Given::Css);
            }
            n = up;
        }
        None
    }

    /// The `id` in `url(#id)` of a property.
    pub fn link(&self, g: Given<'a>) -> Option<String> {
        match g {
            Given::Css(v) => id_of(self.styles?, v),
            Given::Text(t) => {
                let t = t.trim().strip_prefix("url(")?.trim_start().trim_start_matches(['"', '\'']);
                let t = t.strip_prefix('#')?;
                Some(t[..t.find(['"', '\'', ')'])?].trim_end().to_string())
            }
        }
    }

    /// The element with this `id` and one of these names. The `<svg>` is looked at first, then the page.
    pub fn find(&self, id: &str, names: &[&str]) -> Option<NodeId> {
        let at = self.doc.find_atom("id")?;
        let within = |top: NodeId| {
            let mut stack = vec![top];
            while let Some(n) = stack.pop() {
                if self.doc.attr(n, at) == Some(id) && names.contains(&self.doc.element_name(n)) {
                    return Some(n);
                }
                let from = stack.len();
                stack.extend(self.doc.children(n));
                stack[from..].reverse();
            }
            None
        };
        within(self.root).or_else(|| within(self.doc.root()))
    }

    /// The matrix of `node`: `transform`, `translate`, `rotate` and `scale` of the cascade, or the `transform` attribute, about
    /// `transform-origin`. It starts at the corner of the user space, not in the middle of the shape.
    pub fn matrix<M: GeometryMath>(&self, node: NodeId, map: Map) -> Map {
        let given = || attr(self.doc, node, "transform").and_then(transform);
        let zero = Value::Length(Length::Px(0.0));
        let own = |s: &&ComputedStyle| s.has(groups::TURN) || s.get(Property::TranslateX) != zero || s.get(Property::TranslateY) != zero;
        let m = match self.style(node).filter(own) {
            Some(style) => self.styled::<M>(node, style, given()),
            None => given(),
        };
        m.map_or(map, |t| map.after(t))
    }

    #[cold]
    #[inline(never)]
    fn styled<M: GeometryMath>(&self, node: NodeId, style: &ComputedStyle, given: Option<[f64; 6]>) -> Option<[f64; 6]> {
        let styles = self.styles?;
        let set = style.pictures();
        let (mut x, mut y, mut w, mut h) = (0.0, 0.0, self.view.0, self.view.1);
        if matches!(set.find(Property::TransformBox), Some(Value::Keyword(Keyword::FillBox | Keyword::ContentBox | Keyword::StrokeBox | Keyword::BorderBox))) {
            let mut span: Span = None;
            extent::<M>(self, node, Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), &mut span);
            if let Some([x0, y0, x1, y1]) = span {
                (x, y, w, h) = (x0, y0, x1 - x0, y1 - y0);
            }
        }
        let mut m = tf::SOLID_ID;
        bare_layout::turns::singles(styles, set, w, h, &mut |step| m = tf::mul_solid(&m, &step));
        match style.get(Property::TranslateX) {
            Value::Grid(g) => {
                if let Grid::Transform(steps) = styles.grid(g) {
                    m = tf::mul_solid(&m, &tf::solid(steps, w, h));
                }
            }
            tx => {
                let of = |v: Value, base: f32| Given::Css(v).len(base).unwrap_or(0.0).into();
                let (dx, dy) = (of(tx, w), of(style.get(Property::TranslateY), h));
                if (dx, dy) != (0.0, 0.0) {
                    m = tf::mul_solid(&m, &tf::shift(dx, dy, 0.0));
                } else if let Some(t) = given {
                    m = tf::mul_solid(&m, &tf::lift(t));
                }
            }
        }
        if let Value::Grid(o) = style.picture(Property::TransformOrigin)
            && let Grid::Origin(o) = styles.grid(o)
        {
            (x, y) = (x + tf::origin(Some((o.0[0], o.0[1])), w, h).0, y + tf::origin(Some((o.0[0], o.0[1])), w, h).1);
        }
        let p = tf::project(&tf::about_solid(&m, (x.into(), y.into(), 0.0)));
        Some([p[0], p[1], p[2], p[3], p[4], p[5]].map(f64::from))
    }
}
