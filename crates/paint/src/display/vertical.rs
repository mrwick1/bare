//! The letters of vertical text (`writing-mode`). Layout gives each text its place on the page (`bare_layout::flow`). Here the text is drawn as
//! horizontal text into a bitmap, and the bitmap is turned by a quarter: each pixel goes to one pixel. A letter that stands
//! (`text-orientation: upright`) is drawn as it is, one below the other.

use super::*;
use bare_css::flow::{Flow, combined};
use bare_layout::font::STANDING;
use bare_layout::fragment::Rect;

impl Builder<'_> {
    /// Draw the text or the list marker `f` when it is vertical. `false`: it is horizontal text.
    #[cold]
    #[inline(never)]
    pub(super) fn vertical(&mut self, f: &Fragment, j: usize) -> bool {
        let style = self.tree.style(f.node);
        let flow = if style.has(groups::LAYOUT) && !combined(style) { Flow::of(style) } else { Flow::Horizontal };
        if flow == Flow::Horizontal {
            return false;
        }
        let r = f.rect;
        if r.w <= 0.0 || r.h <= 0.0 {
            return true;
        }
        if let FragmentKind::Text { start, end } = f.kind && flow != Flow::Up && style.picture(Property::TextOrientation) == Value::Keyword(Keyword::Upright) {
            self.standing(f, style, start as usize, end as usize);
            return true;
        }
        // The text as it is with its corner at the corner of `f`, and the matrix that lays it down there.
        let flat = Fragment { rect: Rect { x: r.x.round(), y: r.y.round(), w: r.h, h: r.w }, ..*f };
        let (x, y) = (flat.rect.x, flat.rect.y);
        let mut m = [0.0f32; 9];
        m[8] = 1.0;
        // `(u, v)` from the corner goes to `(w - v, u)`, and to `(v, h - u)` for text that goes up.
        let (w, h) = (r.w.round(), r.h.round());
        if flow == Flow::Up {
            (m[1], m[2]) = (-1.0, 1.0);
            (m[4], m[5]) = (x - y, y + h + x);
        } else {
            (m[1], m[2]) = (1.0, -1.0);
            (m[4], m[5]) = (x + w + y, y - x);
        }
        let Some(inverse) = bare_css::transform::invert(m) else { return true };
        let v = self.view;
        let far = |a: i32| a.clamp(-(1 << 24), 1 << 24) as f32;
        let seen = out_box(bare_css::transform::bounds(inverse, [far(v.x0), far(v.y0), far(v.x1), far(v.y1)]));
        // Room for a letter that leans over its place, a shadow and an underline.
        let room = 2 * style.px(Property::FontSize).ceil() as i32 + 16;
        let area = IRect { x0: x as i32 - room, y0: y as i32 - room, x1: (x + r.h) as i32 + room, y1: (y + r.w) as i32 + room }.intersect(seen);
        if area.is_empty() || i64::from(area.x1 - area.x0) * i64::from(area.y1 - area.y0) > MAX_TURN {
            return true;
        }
        let at = self.list.lines.len();
        self.list.lines.push(Item::PushTransform { r: area, at: self.list.mats.len() as u32, len: 0 });
        self.list.mats.push((m, (0, 0)));
        let outer = (std::mem::replace(&mut self.view, area), std::mem::take(&mut self.clips), self.ellipsis.take(), self.clamp.take());
        match f.kind {
            FragmentKind::Text { start, end } => self.text(&flat, j, start as usize, end as usize),
            FragmentKind::Marker { number } => self.marker(&flat, number),
            _ => {}
        }
        (self.view, self.clips, self.ellipsis, self.clamp) = outer;
        let len = (self.list.lines.len() - at - 1) as u32;
        if len == 0 {
            self.list.lines.pop();
            self.list.mats.pop();
            return true;
        }
        if let Item::PushTransform { len: l, .. } = &mut self.list.lines[at] {
            *l = len;
        }
        self.list.lines.push(Item::PopTransform);
        true
    }

    /// Letters that stand one below the other, each in the middle of the line.
    fn standing(&mut self, f: &Fragment, style: &ComputedStyle, start: usize, end: usize) {
        let NodeData::Text(span) = *self.doc.data(f.node) else { return };
        if style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) {
            return;
        }
        let full = self.doc.text(span);
        let word_start = full[..start].chars().next_back().is_none_or(char::is_whitespace);
        let shown = text::shown(&full[start..end], WhiteSpace::of(style), Transform::of(style), word_start);
        let m = Metrics::of(style);
        let (letter, word) = font::spacing(self.tree.styles.spaced(), style);
        let mut part = *f;
        part.rect.h = m.px(STANDING);
        for c in shown.chars() {
            if !font::has_width(c) {
                continue;
            }
            if c != ' ' {
                let w = m.px(font::width_of(m.face, c));
                (part.rect.x, part.rect.w) = (f.rect.x + (f.rect.w - w) / 2.0, w);
                let at = self.list.text.len();
                self.list.text.push(c);
                self.run(&part, style, m, at);
            }
            part.rect.y += part.rect.h + letter + if c == ' ' { word } else { 0.0 };
        }
    }
}
