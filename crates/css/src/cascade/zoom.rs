//! `zoom`: the lengths of the element, and of all that is inside it, times a factor.
//!
//! The style of an element with a factor is made a second time (`RuleSet::zoomed`), with the winning declarations scaled first: a pixel, a `rem`
//! and a part of the window take the whole factor (`Cx::zoom.0`, all the ancestors together). An `em`, a percent and an inherited length have the
//! factor of the parent already, so only the font size and the inherited ones take the own factor (`.1`). A page with no `zoom` asks one bit for
//! each style. A script reads the scaled pixels (a gap: Chrome gives the ones before the zoom).

use super::*;

/// `l` times `k`, when it does not depend on the font size of the element or on a box.
pub(super) fn scaled(l: Length, k: f32) -> Length {
    match l {
        Length::Px(x) => Length::Px(x * k),
        Length::Rem(x) => Length::Rem(x * k),
        Length::Vw(x) => Length::Vw(x * k),
        Length::Vh(x) => Length::Vh(x * k),
        Length::Vmin(x) => Length::Vmin(x * k),
        Length::Vmax(x) => Length::Vmax(x * k),
        l => l,
    }
}

/// The parts of a sum, each times its factor: `k` for the units of `scaled`, `em` for the others.
pub(super) fn sum(l: &Linear, k: f32, em: f32) -> Linear {
    let mut out = [0.0; calc::SLOTS];
    for part in l.parts() {
        let part = match part {
            Length::Em(x) => Length::Em(x * em),
            Length::Ex(x) => Length::Ex(x * em),
            Length::Ch(x) => Length::Ch(x * em),
            Length::Lh(x) => Length::Lh(x * em),
            Length::Percent(x) => Length::Percent(x * em),
            l => scaled(l, k),
        };
        out.iter_mut().zip(Linear::from_length(part).0).for_each(|(a, b)| *a += b);
    }
    Linear(out)
}

impl Cx<'_> {
    /// A declared value under the zoom. `em`: the factor of an `em` and a percent.
    pub(super) fn zoom_value(&self, v: Value, em: f32) -> Value {
        let k = self.zoom.get().0;
        match v {
            Value::Length(Length::Calc(i)) => {
                let mut list = Vec::new();
                calc::encode(&self.expr(i).map(&|l: &Linear| sum(l, k, em)), &mut list);
                let mut inline = self.inline.borrow_mut();
                let at = self.declared.borrow().calcs.len() + inline.calcs.len();
                inline.calcs.extend(list);
                Value::Length(Length::Calc(at as u32))
            }
            Value::Length(Length::Em(x)) => Value::Length(Length::Em(x * em)),
            Value::Length(Length::Ex(x)) => Value::Length(Length::Ex(x * em)),
            Value::Length(Length::Ch(x)) => Value::Length(Length::Ch(x * em)),
            Value::Length(Length::Lh(x)) => Value::Length(Length::Lh(x * em)),
            Value::Length(Length::Percent(x)) => Value::Length(Length::Percent(x * em)),
            Value::Length(l) => Value::Length(scaled(l, k)),
            v => v,
        }
    }

    /// The winners of `cascade_as` under the zoom.
    #[cold]
    #[inline(never)]
    pub(super) fn zoom_winners(&self, winners: &mut [Option<Value>; Property::CORE], set: &mut u128, parent: &ComputedStyle) {
        let own = self.zoom.get().1;
        for i in 0..Property::CORE {
            let p = Property::ALL[i];
            let from_parent = match winners[i] {
                None => inherited(p),
                Some(Value::Inherit) => true,
                Some(Value::Unset) => inherited(p),
                _ => false,
            };
            if from_parent {
                if let Value::Length(Length::Px(x)) = parent.0[i]
                    && own != 1.0
                {
                    if HEIR >> i & 1 == 0 {
                        self.own.set(true);
                    }
                    winners[i] = Some(Value::Length(Length::Px(x * own)));
                    *set |= 1 << i;
                }
            } else if p == Property::FontSize && matches!(winners[i], Some(Value::Initial | Value::Keyword(Keyword::XxSmall | Keyword::XSmall | Keyword::Small | Keyword::Medium | Keyword::Large | Keyword::XLarge | Keyword::XxLarge | Keyword::XxxLarge))) {
                winners[i] = Some(Value::Length(Length::Px(font_size(winners[i], 16.0, self) * self.zoom.get().0)));
            } else if let Some(v) = winners[i] {
                winners[i] = Some(self.zoom_value(v, if p == Property::FontSize { own } else { 1.0 }));
            }
        }
    }
}

impl RuleSet {
    /// Make the style again when the element or one around it has a `zoom`.
    #[cold]
    #[inline(never)]
    pub(super) fn zoomed<const PENDING: bool>(&self, matched: &[u32], attrs: (Option<&str>, Option<&str>), style: ComputedStyle, parent: &ComputedStyle, cx: &Cx<'_>, input: Option<&[InputDeclaration]>) -> ComputedStyle {
        let own = match style.picture(Property::Zoom) {
            Value::Number(n) if n > 0.0 => n,
            Value::Length(Length::Percent(p)) if p > 0.0 => p / 100.0,
            _ => 1.0,
        };
        let all = parent.zoom() * own;
        if all == 1.0 && own == 1.0 {
            return style;
        }
        cx.zoom.set((all, own));
        let mut style = self.cascade_as::<0, PENDING>(matched, attrs.0, attrs.1, parent, cx, input);
        if style.2 != 0 || own != 1.0 {
            self.picture_pass::<PENDING>(matched, attrs, &mut style, parent, cx, input);
        } else {
            style.2 = inherited_pictures(parent.2);
        }
        cx.zoom.set((1.0, 1.0));
        style
    }
}

impl ComputedStyle {
    /// The factor of the lengths of the element: its `zoom` times the ones around it.
    #[inline]
    pub fn zoom(&self) -> f32 {
        if self.has(crate::rare::groups::ZOOM) && let Value::Number(n) = self.picture(Property::ZoomUsed) { n } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(doc: &bare_html::dom::Document, at: bare_html::dom::NodeId, id: &str) -> Option<bare_html::dom::NodeId> {
        if doc.attr(at, bare_html::dom::Atom::ID) == Some(id) {
            return Some(at);
        }
        doc.children(at).find_map(|c| find(doc, c, id))
    }

    fn style(css: &str, id: &str) -> ComputedStyle {
        let mut doc = bare_html::tree::parse("<div id=a><p id=b>x</p></div>");
        let mut rules = RuleSet::new((1000.0, 500.0));
        rules.add(&mut doc, css, crate::cascade::Origin::Author);
        let styles = rules.compute(&doc);
        let el = find(&doc, doc.root(), id).unwrap();
        styles.style(el).unwrap().clone()
    }

    #[test]
    fn lengths_take_the_factor_once() {
        let css = "#a { zoom: 2; width: 10px; padding: 1em; margin-left: calc(3px + 1em); line-height: 20px; text-indent: 4px } #b { height: 5rem; margin: 0 0 10% 1em; font-size: 50%; outline-offset: 3px }";
        let (a, b) = (style(css, "a"), style(css, "b"));
        assert_eq!((a.px(Property::FontSize), a.px(Property::Width), a.px(Property::PaddingTop), a.px(Property::MarginLeft)), (32.0, 20.0, 32.0, 38.0));
        assert_eq!((b.px(Property::FontSize), b.px(Property::Height), b.px(Property::MarginLeft), b.px(Property::LineHeight)), (16.0, 160.0, 16.0, 40.0));
        assert_eq!(b.get(Property::MarginBottom), Value::Length(Length::Percent(10.0)));
        assert_eq!(b.picture(Property::OutlineOffset), Value::Length(Length::Px(6.0)));
        assert_eq!(b.picture(Property::TextIndent), Value::Length(Length::Px(8.0)));
        assert_eq!((a.zoom(), b.zoom()), (2.0, 2.0));
        let twice = style("#a { zoom: 2 } #b { zoom: 150%; width: 10px }", "b");
        assert_eq!((twice.px(Property::FontSize), twice.px(Property::Width)), (48.0, 30.0));
        assert_eq!(style("#a { zoom: 1; width: 10px }", "a").px(Property::Width), 10.0);
    }
}
