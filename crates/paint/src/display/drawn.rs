//! The shapes of an `<svg>` (`svg::Shape`) as items of the display list.

use super::{DisplayList, Item, snap};
use crate::canvas::IRect;
use crate::effect::{Effect, Mask};
use crate::svg::Shape;
use bare_css::values::Keyword;

/// The box of points in page pixels, in `b`.
fn around(pts: &[(f32, f32)], b: IRect) -> IRect {
    let r = pts.iter().filter(|p| !p.0.is_nan()).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, p| [r[0].min(p.0), r[1].min(p.1), r[2].max(p.0), r[3].max(p.1)]);
    IRect { x0: r[0].floor() as i32, y0: r[1].floor() as i32, x1: r[2].ceil() as i32, y1: r[3].ceil() as i32 }.intersect(b)
}

impl DisplayList {
    fn points_of(&mut self, pts: &[(f32, f32)]) -> (u32, u32) {
        let at = self.points.len() as u32;
        self.points.extend_from_slice(pts);
        (at, pts.len() as u32)
    }

    pub(super) fn open_effect(&mut self, r: IRect, e: Effect) -> usize {
        self.items.push(Item::PushEffect { r, at: self.effects.len() as u32, len: 0 });
        self.effects.push(e);
        self.items.len() - 1
    }

    pub(super) fn close_effect(&mut self, from: usize) {
        let n = (self.items.len() - from - 1) as u32;
        if let Item::PushEffect { len, .. } = &mut self.items[from] {
            *len = n;
        }
        self.items.push(Item::PopEffect);
    }

    /// Add a shape of the `<svg>` that draws in the box `b`. `open`: the places of the clips, the masks and the layers that are open.
    pub(super) fn svg_shape(&mut self, shape: Shape<'_>, b: IRect, open: &mut Vec<usize>) {
        match shape {
            Shape::Poly(pts, color, evenodd) => {
                let (at, n) = self.points_of(pts);
                self.items.push(Item::Poly { at, n, color, evenodd });
            }
            Shape::Path(segs, color, how) => {
                let at = self.segs.len() as u32;
                self.segs.extend_from_slice(segs);
                self.items.push(Item::Path { at, n: segs.len() as u32, color, how });
            }
            Shape::Text { x, baseline, size, color, face, text } => {
                let at = self.text.len() as u32;
                self.text.push_str(text);
                self.items.push(Item::Text { x, baseline: snap(baseline), size, color, at, len: text.len() as u32, face });
            }
            Shape::Shade(pts, evenodd, server) => {
                let r = around(pts, b);
                if r.is_empty() {
                    return;
                }
                let (at, n) = self.points_of(pts);
                let from = self.open_effect(r, Effect { clip: Some((at, n, evenodd)), ..Effect::default() });
                let paint = crate::gradient::Paint::of_svg(&server, r, &mut self.ramp);
                self.items.push(Item::Gradient { r, at: self.gradients.len() as u32 });
                self.gradients.push(paint);
                self.close_effect(from);
            }
            Shape::ShadePath(segs, how, server) => {
                let Some(b) = how.bounds(segs).map(|r| {
                    IRect { x0: r[0] as i32, y0: r[1] as i32, x1: r[2] as i32, y1: r[3] as i32 }.intersect(b)
                }) else { return };
                if b.is_empty() {
                    return;
                }
                let at = self.segs.len() as u32;
                self.segs.extend_from_slice(segs);
                let mut paint = crate::gradient::Paint::of_svg(&server, b, &mut self.ramp);
                paint.path = Some((at, segs.len() as u32, how));
                self.items.push(Item::Gradient { r: b, at: self.gradients.len() as u32 });
                self.gradients.push(paint);
            }
            Shape::Clip(pts, evenodd, path) => {
                let r = around(pts, b);
                let (at, n) = self.points_of(pts);
                let path = path.map(|(segs, how)| {
                    self.segs.extend_from_slice(&segs);
                    ((self.segs.len() - segs.len()) as u32, segs.len() as u32, how)
                });
                open.push(self.open_effect(r, Effect { clip: Some((at, n, evenodd)), path, ..Effect::default() }));
            }
            Shape::Mask => open.push(self.items.len()),
            Shape::Masked { luminance, region: (region, soft) } => {
                let Some(at) = open.pop() else { return };
                let from = self.hidden.len() as u32;
                self.hidden.extend(self.items.drain(at..));
                let mask = Mask { from, to: self.hidden.len() as u32, luminance, op: Keyword::Add };
                let (at, n) = self.points_of(&region);
                // The region hides what is out of it, but it does not cut the curves.
                let r = soft.map_or(b, |p| around(&p, b));
                let soft = soft.map(|p| self.points_of(&p));
                open.push(self.open_effect(r, Effect { clip: Some((at, n, false)), hard: true, soft, masks: vec![mask], ..Effect::default() }));
            }
            Shape::Fade(alpha) => {
                open.push(self.items.len());
                self.items.push(Item::PushLayer { r: b, alpha });
            }
            Shape::End => match open.pop() {
                Some(at) => self.close_layer(at),
                None => {}
            },
        }
    }

    /// End the layer that `PushLayer` opened at `items[at]`, or the effect. A layer around one shape of one color is no layer: the color takes its strength, as
    /// in Chrome (but not for text). The two do not give the same pixels, and the color is cheaper.
    /// A layer with all of its strength is a surface (`Builder::surface`), and stays.
    pub(super) fn close_layer(&mut self, at: usize) {
        let Item::PushLayer { alpha, .. } = self.items[at] else { return self.close_effect(at) };
        if alpha < 255
            && let [one] = &mut self.items[at + 1..]
            && let Item::Rect { color, .. } | Item::Fill { color, .. } | Item::Ring { color, .. } | Item::Path { color, .. } = one
        {
            let a = ((*color >> 24) * u32::from(alpha) + 127) / 255;
            *color = *color & 0xff_ffff | a << 24;
            self.items.remove(at);
        } else {
            self.items.push(Item::PopLayer);
        }
    }
}
