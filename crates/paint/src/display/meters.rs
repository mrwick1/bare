//! The bars of `<progress>`, `<meter>` and `<input type=range>`, and the color of `<input type=color>`, with the numbers of Chrome
//! (`native_theme_base.cc`, `theme_painter_default.cc` and `html.css`). A box that the page styles has the plain look of `html.css`.
//!
//! Gaps: no vertical bar, no ticks of a `<datalist>`, no animation of a `<progress>` with no value, and none of the pseudo-elements that style
//! the parts (`::-webkit-slider-thumb` and the others).

use super::*;

/// The line around a track, also over its colored part.
const LINE: u32 = 0x8076_7676;

/// Colors at places from 0 to 1, from the top to the bottom.
type Shade = [(f32, u32); 5];

impl Builder<'_> {
    pub(super) fn bar(&mut self, f: &Fragment, style: &ComputedStyle, c: Control, native: bool) {
        let doc = self.doc;
        let get = |name: &str| doc.find_atom(name).and_then(|a| doc.attr(f.node, a));
        let num = |name: &str| get(name).and_then(|s| s.trim().parse::<f32>().ok()).filter(|n| n.is_finite());
        let edge = |a, b| style.px(a).max(0.0) + style.px(b).max(0.0);
        // The content box, not rounded.
        let (x, y) = (f.rect.x + edge(Property::BorderLeftWidth, Property::PaddingLeft), f.rect.y + edge(Property::BorderTopWidth, Property::PaddingTop));
        let (w, h) = (f.rect.x + f.rect.w - edge(Property::BorderRightWidth, Property::PaddingRight) - x, f.rect.y + f.rect.h - edge(Property::BorderBottomWidth, Property::PaddingBottom) - y);
        let area = |x: f32, y: f32, w: f32, h: f32| IRect { x0: snap(x), y0: snap(y), x1: snap(x + w), y1: snap(y + h) };
        let back = style.get(Property::Direction) == Value::Keyword(Keyword::Rtl);
        let live = self.list.files.iter().find(|t| t.0 == f.node).map(|t| t.1.clone());
        let b = border_box(f);
        match c {
            Control::Color => {
                let v = live.as_deref().or(get("value")).unwrap_or("");
                let rgb = v.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0);
                let (top, bottom) = controls::swatch(h);
                let r = area(x + 2.0, y + top, (w - 4.0).max(2.0), bottom - top);
                self.rect(false, r, 0xff77_7777);
                self.rect(false, IRect { x0: r.x0 + 1, y0: r.y0 + 1, x1: r.x1 - 1, y1: r.y1 - 1 }, 0xff00_0000 | rgb);
            }
            Control::Range => {
                let (min, max, v, _) = controls::slide(live.as_deref().or(get("value")).unwrap_or(""), get);
                let part = if max > min { ((v - min) / (max - min)) as f32 } else { 0.0 };
                let at = x + (w - 16.0) * if back { 1.0 - part } else { part };
                let thumb = area(at, y + (h - 16.0) / 2.0, 16.0, 16.0);
                let off = bare_css::form::disabled(doc, f.node) == Some(true);
                let (blue, fill, line) = if off { (0xffcb_cbcb, 0x4def_efef, 0x4d76_7676) } else { self.track_colors(style) };
                if native {
                    let middle = thumb.x0 + 4;
                    let done = if back { IRect { x0: middle, ..b } } else { IRect { x1: middle, ..b } };
                    self.track(b, (fill, blue, line), done);
                }
                self.round_box((thumb.x0 as f32 + 0.5, thumb.y0 as f32 + 0.5, 15.0, 15.0), 7.5, false, blue);
            }
            Control::Progress => {
                let max = num("max").filter(|&m| m > 0.0).unwrap_or(1.0);
                let part = get("value").map(|_| num("value").unwrap_or(0.0).clamp(0.0, max) / max);
                if native {
                    let all = b.x1 - b.x0;
                    // One with no value has a piece that goes from one end to the other. It stands at its start here.
                    let done = part.map_or(all / 5, |p| ((all as f32 * p) as i32).max(if p > 0.0 { 2 } else { 0 }));
                    let done = if back { IRect { x0: b.x1 - done, ..b } } else { IRect { x1: b.x0 + done, ..b } };
                    let (blue, fill, line) = self.track_colors(style);
                    let thick = (b.y1 - b.y0) as f32 / 2.0;
                    if part.is_some() {
                        self.cut_track(b, thick, (fill, blue, line), done);
                    } else {
                        self.pill(b, 0.0, thick, fill, false);
                        self.pill(done, 0.0, thick, blue, false);
                        self.pill(b, 0.0, thick, line, true);
                    }
                } else {
                    self.rect(false, area(x, y, w, h), 0xff80_8080);
                    let done = w * part.unwrap_or(0.0);
                    self.rect(false, area(if back { x + w - done } else { x }, y, done, h), 0xff00_8000);
                }
            }
            Control::Meter => {
                let min = num("min").unwrap_or(0.0);
                let max = num("max").unwrap_or(1.0).max(min);
                let low = num("low").unwrap_or(min).clamp(min, max);
                let high = num("high").unwrap_or(max).clamp(low, max);
                let best = num("optimum").unwrap_or((min + max) / 2.0).clamp(min, max);
                let v = num("value").unwrap_or(0.0).clamp(min, max);
                // 0: in the good part of the range. 1: in the one next to it. 2: farther away.
                let far = match () {
                    _ if best < low => usize::from(v > low) + usize::from(v > high),
                    _ if best > high => usize::from(v < high) + usize::from(v < low),
                    _ => usize::from(v < low || v > high),
                };
                // The bar has the middle half of the height.
                let quarter = |n: f32| font::floor(h * 64.0 / n) / 64.0;
                let (top, tall) = (y + quarter(4.0), quarter(2.0));
                let part = if max > min { (v - min) / (max - min) } else { 0.0 };
                let done = |x: f32, w: f32| area(if back { x + w * (1.0 - part) } else { x }, top, w * part, tall);
                let all = area(x, top, w, tall);
                if native {
                    let s = Shape::new(all, [20.0; 8]);
                    let inner = s.inset(1, 1, 1, 1);
                    self.open_edge(false, s, Bleed::Shared);
                    self.fill(false, Bleed::Shared.background(s), 0xffef_efef);
                    let shape = self.list.shapes.len() as u32;
                    self.list.shapes.extend([Shape::square(all), inner]);
                    self.list.items.push(Item::Ring { shape, color: 0x4d76_7676 });
                    self.close_edge(false, Some(s), Bleed::Shared);
                    let done = done(x + 1.0, (w - 2.0).max(0.0));
                    self.cut(false, inner);
                    self.rect(false, done, [0xff10_7c10, 0xffff_b900, 0xffd8_3b01][far]);
                    self.uncut(false, inner);
                } else {
                    let shades: [[u32; 4]; 3] = [[0xaadd77, 0xcceeaa, 0x77aa33, 0xaadd77], [0xffee77, 0xffffcc, 0xddbb33, 0xffee77], [0xff7777, 0xffcccc, 0xdd4444, 0xff7777]];
                    let stops = |[a, b, c, d]: [u32; 4]| [(0.0, a), (0.2, b), (0.45, c), (0.55, c), (1.0, d)];
                    self.shade(all, stops([0xdddddd, 0xeeeeee, 0xcccccc, 0xdddddd]));
                    self.shade(done(x, w), stops(shades[far]));
                }
            }
            _ => {}
        }
    }

    /// The color of the full part of a track, of the rest of it and of its line: `accent-color`, and a dark track where that one is light.
    fn track_colors(&self, style: &ComputedStyle) -> (u32, u32, u32) {
        let accent = match style.pictures().find(Property::AccentColor) {
            Some(Value::Color(a)) => a,
            Some(Value::Keyword(Keyword::CurrentColor)) => style.color(Property::TextColor),
            _ => Color { r: 0, g: 0x75, b: 0xff, a: 255 },
        };
        if luminance(accent) <= 0.3 { (argb(accent), 0xffef_efef, LINE) } else { (argb(accent), 0xff3b_3b3b, 0xff85_8585) }
    }

    /// The track of a slider in `b`. The part in `done` has the second color.
    fn track(&mut self, b: IRect, (fill, blue, line): (u32, u32, u32), done: IRect) {
        self.pill(b, 1.0, 8.0, fill, false);
        self.list.items.push(Item::PushClip(done));
        self.pill(b, 1.0, 8.0, blue, false);
        self.list.items.push(Item::PopClip);
        self.pill(b, 1.0, 8.0, line, true);
    }

    /// The track of a `<progress>`. Chrome cuts the full part and the line by the shape of the track, so what it covers in part gets paler twice.
    fn cut_track(&mut self, b: IRect, thick: f32, (fill, blue, line): (u32, u32, u32), done: IRect) {
        self.pill(b, 0.0, thick, fill, false);
        let room = ((b.y1 - b.y0) as f32 - thick) / 2.0;
        let rows = font::floor(room) as i32;
        // How much of the first and the last row is out.
        let out = room - rows as f32;
        let q = thick.min((b.x1 - b.x0) as f32) / 2.0;
        let r = IRect { y0: b.y0 + rows, y1: b.y1 - rows, ..b };
        let s = Shape { under: [out, 0.0, out, 0.0], ..Shape::new(r, std::array::from_fn(|i| if i % 2 == 0 { q } else { q + out })) };
        // `cut` works on the corners. Between them, the first and the last row get their share here.
        let more = i32::from(out > 0.0);
        let (y0, y1) = (r.y0 + more, r.y1 - more);
        let (x0, x1) = (b.x0 + q.ceil() as i32, b.x1 - q.ceil() as i32);
        let share = 1.0 - out;
        // Two more: Skia rounds up each time, and here the two shares are one number.
        let pale = |c: u32, k: f32| (c & 0xff_ffff) | (((c >> 24) as f32 * k).ceil() as u32 + if k < 1.0 { 2 } else { 0 }).min(255) << 24;
        self.cut(false, s);
        self.rect(false, IRect { y0, y1, ..done }, blue);
        let mut parts = vec![(IRect { y0, y1, ..b }, 1.0)];
        for row in [IRect { y1: y0, ..r }, IRect { y0: y1, ..r }] {
            for (cols, k) in [(IRect { x1: x0, ..row }, 1.0), (IRect { x0, x1, ..row }, share), (IRect { x0: x1, ..row }, 1.0)] {
                if !cols.is_empty() {
                    self.rect(false, IRect { y0: row.y0, y1: row.y1, ..done }.intersect(cols), pale(blue, share * k));
                    parts.push((cols, k));
                }
            }
        }
        self.uncut(false, s);
        self.cut(false, s);
        for (r, k) in parts {
            self.list.items.push(Item::PushClip(r));
            self.pill(b, 0.0, thick, if k < 1.0 { pale(line, k) } else { line }, true);
            self.list.items.push(Item::PopClip);
        }
        self.uncut(false, s);
    }

    /// A bar with round ends. `line`: only a line of 1 px at its edge.
    fn pill(&mut self, b: IRect, by: f32, thick: f32, color: u32, line: bool) {
        let half = if line { 0.5 } else { 0.0 };
        let by = by + half;
        let thick = thick.min((b.y1 - b.y0) as f32);
        let r = (b.x0 as f32 + by, (b.y0 + b.y1) as f32 / 2.0 - thick / 2.0 + half, (b.x1 - b.x0) as f32 - 2.0 * by, thick - 2.0 * half);
        if r.2 <= 0.0 || r.3 <= 0.0 {
            return;
        }
        self.round_box(r, r.2.min(r.3) / 2.0, line, color);
    }

    /// A box with the corner radius `q`: its inside, or a line of 1 px along it.
    pub(super) fn round_box(&mut self, r: (f32, f32, f32, f32), q: f32, line: bool, color: u32) {
        let (segs, how) = crate::svg::round_box(r, q, line);
        self.list.items.push(Item::Path { at: self.list.segs.len() as u32, n: segs.len() as u32, color, how });
        self.list.segs.extend(segs);
    }

    fn shade(&mut self, r: IRect, stops: Shade) {
        for y in r.y0..r.y1 {
            let t = ((y - r.y0) as f32 + 0.5) / (r.y1 - r.y0) as f32;
            let i = (1..4).find(|&i| t < stops[i].0).unwrap_or(4);
            let ((a, from), (b, to)) = (stops[i - 1], stops[i]);
            let mix = |k: u32| {
                let (p, q) = ((from >> k & 255) as f32, (to >> k & 255) as f32);
                ((p + (q - p) * (t - a) / (b - a)).round() as u32) << k
            };
            self.rect(false, IRect { y0: y, y1: y + 1, ..r }, 0xff00_0000 | mix(16) | mix(8) | mix(0));
        }
    }
}
