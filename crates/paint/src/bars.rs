//! Scrollbars, in the classic look of Chrome on Linux (the Fluent theme, no overlay): a track, an arrow button at each end, and a thumb
//! with round ends. The sizes and the rounding are those of Chrome (`native_theme_fluent.cc`, `scrollbar_theme_fluent.cc`): the
//! track is 15 px thick, a button 18 px long, the thumb 9 px thick and at least 17 px long, and `scrollbar-width: thin` makes all of
//! them two thirds. Gaps: no hover or pressed colors, no dragging, no button repeat.

use crate::canvas::{Canvas, IRect, Shape};
use crate::display::argb;
use crate::gradient::Nest;
use bare_layout::scroll::Bar;

/// The sizes of a bar in whole device pixels, and its colors.
pub struct Look {
    pub width: i32,
    button: i32,
    /// The thickness of the thumb, and its least length.
    thick: i32,
    least: i32,
    pub track: u32,
    thumb: u32,
}

impl Look {
    /// `s`: the device pixels of a CSS pixel.
    pub fn new(bar: &Bar, s: f32) -> Look {
        let k = bar.width / bare_layout::block::SCROLLBAR * s;
        let size = |v: f32| (v * k).round() as i32;
        let (width, thick) = (size(15.0), size(9.0));
        // The thumb is in the middle: the room next to it is even.
        Look { width, button: size(18.0), thick: thick - (width - thick) % 2, least: (17.0 * k) as i32, track: argb(bar.track), thumb: argb(bar.thumb) }
    }

    /// The length of a button on a bar that is `len` long: a short bar is all buttons.
    fn button(&self, len: i32) -> i32 {
        if len < 2 * self.button { len / 2 } else { self.button }
    }

    /// The place of the thumb along a bar that is `len` long: its start and its end. `client` is what shows, `content` the whole,
    /// `offset` how far it is scrolled.
    fn thumb(&self, len: i32, client: f32, content: f32, offset: f32) -> (i32, i32) {
        // The bar counts in whole pixels, as `scrollHeight` does.
        let (client, content) = (client.round(), content.round());
        let from = self.button(len);
        let track = len - 2 * from;
        let t = if content > 0.0 { (track as f32 * client / content).round() as i32 } else { track };
        let t = t.max(self.least).min(track);
        let max = content - client;
        let at = if max > 0.0 { (track - t) as f32 * (offset / max).clamp(0.0, 1.0) } else { 0.0 };
        let start = from + if at > 0.0 && at < 1.0 { 1 } else { at as i32 };
        (start, start + t)
    }

    /// Draw one bar into `r`. `vertical`: a bar on the right edge. `clip` cuts all of it.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, canvas: &mut Canvas, clip: IRect, r: IRect, vertical: bool, client: f32, content: f32, offset: f32) {
        // Work along the bar (`a`) and across it (`b`) and turn the two into x and y at the end.
        let len = if vertical { r.y1 - r.y0 } else { r.x1 - r.x0 };
        let rect = |a0: i32, a1: i32, b0: i32, b1: i32| {
            if vertical { IRect { x0: r.x0 + b0, y0: r.y0 + a0, x1: r.x0 + b1, y1: r.y0 + a1 } } else { IRect { x0: r.x0 + a0, y0: r.y0 + b0, x1: r.x0 + a1, y1: r.y0 + b1 } }
        };
        canvas.fill(rect(0, len, 0, self.width).intersect(clip), self.track);
        let button = self.button(len);
        for end in [false, true] {
            // The box of the arrow: a square of 9 px in the middle of the button, then 1 px towards the end of the bar.
            let k = button.max(self.width) as f32 / 18.0;
            let side = (9.0 * k).ceil() as i32;
            let side = (side + (button.min(self.width) - side) % 2).min(button).min(self.width);
            let shift = k.round() as i32;
            let a = (button - side).div_euclid(2) + if end { len - button + shift } else { -shift };
            let b = (self.width - side) / 2;
            // The triangle: `high` px from its tip to its base. A pixel is in it when its middle is.
            let high = side / 2 + 1;
            // Chrome rounds the place of the base in one direction for the up arrow and in the other for the left one.
            let gap = if vertical { high / 2 - 1 } else { side - high / 2 - high };
            for i in 0..high {
                let half = (i as f32 + 0.5) / high as f32 * side as f32 / 2.0;
                let mid = side as f32 / 2.0;
                let (b0, b1) = ((mid - half - 0.5).ceil() as i32, (mid + half - 0.5).ceil() as i32);
                let row = if vertical { side - gap - high + i } else { gap + i };
                let row = if end { side - 1 - row } else { row };
                canvas.fill(rect(a + row, a + row + 1, b + b0, b + b1).intersect(clip), self.thumb);
            }
        }
        let (a, z) = self.thumb(len, client, content, offset);
        if z > a {
            let b = (self.width - self.thick) / 2;
            // Chrome draws the shortest thumb once and stretches its middle, so each end has the numbers of that small picture.
            let (short, half) = ((self.thick + 1).min(z - a), self.thick / 2 + 1);
            let page = canvas.nest;
            let ends = if short < z - a { [(a, a, a + half), (z - short, z - half, z)] } else { [(a, a, z), (a, z, z)] };
            for (at, from, to) in ends {
                let r = rect(at, at + short, b, b + self.thick);
                canvas.nest = Nest::surface(r);
                canvas.fill_shape(&Shape::new(r, [self.thick as f32 / 2.0; 8]), self.thumb, rect(from, to, b, b + self.thick).intersect(clip));
            }
            canvas.nest = page;
            canvas.fill(rect(ends[0].2, ends[1].1, b, b + self.thick).intersect(clip), self.thumb);
        }
    }
}
