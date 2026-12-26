//! The drag of the grip that `resize` puts in the corner of a box. A child module of `browser_ui.rs`.
//!
//! As in Chrome: a press in the last 15px of the padding box sends the normal events but does not move the focus. Each move then writes the new
//! `width` and `height` in the `style` attribute of the element. The size of the border box is 15px or more. `min-width` and `max-width` apply in
//! the layout, not in the text that is written.
//!
//! Gaps: `inline` and `block` are for horizontal text; a page that scrolls during the drag does not move the grip with it; the pointer shows no
//! resize cursor.

use super::*;
use bare_css::values::{Keyword, Property, Value};

/// The side of the grip, and the smallest border box that a drag makes.
const GRIP: f32 = 15.0;

/// A drag that runs.
pub(crate) struct Resize {
    pub el: NodeId,
    /// The point of the press.
    from: (f64, f64),
    /// The border box at the press.
    size: (f32, f32),
    /// The directions that `resize` lets change: the width, the height.
    axes: (bool, bool),
}

impl<E: Eng> Dom<E> {
    /// The drag that a press at `at` over `target` starts, if it falls on a grip.
    pub(super) fn grip_at(&self, it: &mut E::Vm, target: NodeId, at: (f64, f64)) -> R<E, Option<Resize>> {
        let chain = self.chain(Some(target));
        // Almost no element has `resize`: the styles say so with no layout.
        let styles = self.cascade_now(it)?;
        if !chain.iter().any(|&el| styles.style(el).is_some_and(|s| s.pictures().find(Property::Resize).is_some())) {
            return Ok(None);
        }
        drop(styles);
        self.with_geo(it, |g, s| {
            chain.into_iter().find_map(|el| {
                let style = g.styles.style(el)?;
                let axes = match style.pictures().find(Property::Resize)? {
                    Value::Keyword(Keyword::Horizontal | Keyword::Inline) => (true, false),
                    Value::Keyword(Keyword::Vertical | Keyword::Block) => (false, true),
                    Value::Keyword(Keyword::Both) => (true, true),
                    _ => return None,
                };
                if matches!(style.get(Property::OverflowX), Value::Keyword(Keyword::Visible | Keyword::Clip)) {
                    return None;
                }
                let r = g.client_rect(s, el)?;
                let (x, y) = (r.x + r.w - style.px(Property::BorderRightWidth) - at.0 as f32, r.y + r.h - style.px(Property::BorderBottomWidth) - at.1 as f32);
                ((0.0..=GRIP).contains(&x) && (0.0..=GRIP).contains(&y)).then_some(Resize { el, from: at, size: (r.w, r.h), axes })
            })
        })
    }

    /// The pointer is at `p`: write the size that the drag gives, if a drag runs.
    pub(super) fn resize_to(&self, it: &mut E::Vm, p: &Pointer) -> R<E, ()> {
        let Some((el, size, axes)) = self.st.borrow().ui.resize.as_ref().map(|r| (r.el, (r.size.0 + (p.x - r.from.0) as f32, r.size.1 + (p.y - r.from.1) as f32), r.axes)) else { return Ok(()) };
        let now = self.with_geo(it, |g, s| {
            let (style, r) = (g.styles.style(el)?, g.client_rect(s, el)?);
            let edges = |ps: [Property; 4]| if style.get(Property::BoxSizing) == Value::Keyword(Keyword::BorderBox) { 0.0 } else { ps.iter().map(|&p| style.px(p).max(0.0)).sum::<f32>() };
            let w = edges([Property::BorderLeftWidth, Property::BorderRightWidth, Property::PaddingLeft, Property::PaddingRight]);
            let h = edges([Property::BorderTopWidth, Property::BorderBottomWidth, Property::PaddingTop, Property::PaddingBottom]);
            Some((r, w, h))
        })?;
        let Some((r, ew, eh)) = now else { return Ok(()) };
        for (on, name, new, old, edge) in [(axes.0, "width", size.0, r.w, ew), (axes.1, "height", size.1, r.h, eh)] {
            let new = new.max(GRIP).round();
            if on && new != old {
                self.style_set(it, el, name, &format!("{}px", (new - edge).max(0.0)), "")?;
            }
        }
        Ok(())
    }
}
