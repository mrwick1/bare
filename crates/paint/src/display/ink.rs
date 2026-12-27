//! What goes with a run of text: the lines of `text-decoration`, `text-shadow`, `-webkit-text-stroke` and `text-emphasis`.

use super::effects::{atoms, ink_of, width_of};
use super::*;
use crate::effect::{Effect, Op};
use bare_css::rare::Atom;

/// A run that `Builder::run` made: its left and right edge, the baseline, and the letters in `DisplayList::text`.
#[derive(Clone, Copy)]
pub(super) struct Run {
    /// `font-style: italic`.
    pub slant: bool,
    pub x: (f32, f32),
    /// The top of the text, not rounded.
    pub top: f32,
    pub baseline: i32,
    pub m: Metrics,
    pub at: u32,
    pub len: u32,
    pub spacing: (f32, f32),
}

/// Which lines the word asks for: under, over, through.
pub(super) fn lines_of(v: Value) -> [bool; 3] {
    let Value::Keyword(k) = v else { return [false; 3] };
    use Keyword::*;
    [
        matches!(k, Underline | UnderlineOverline | UnderlineLineThrough | UnderlineOverlineLineThrough),
        matches!(k, Overline | UnderlineOverline | OverlineLineThrough | UnderlineOverlineLineThrough),
        matches!(k, LineThrough | UnderlineLineThrough | OverlineLineThrough | UnderlineOverlineLineThrough),
    ]
}

impl Builder<'_> {
    /// The boxes around the text node `n` whose lines run through its text, the inner first (CSS Text Decoration 3, 2.1): a line goes on into the boxes
    /// in the flow, and not into a float, a positioned box or an inline-block. The answer for the last parent is kept: the runs of one
    /// parent come one after the other.
    #[inline(never)]
    pub(super) fn decorations(&mut self, n: NodeId) {
        let parent = self.doc.parent(n);
        if self.deco.0 == parent {
            return;
        }
        self.deco.0 = parent;
        self.deco.1.clear();
        let mut up = parent;
        while let Some(e) = up.filter(|&e| self.tree.styles.style(e).is_some()) {
            if self.tree.style(e).get(Property::TextDecoration) != Value::Keyword(Keyword::None) {
                self.deco.1.push(e);
            }
            if matches!(self.tree.kind(e), Kind::Float | Kind::OutOfFlow | Kind::Atomic) {
                break;
            }
            up = self.doc.flat_parent(e);
        }
    }

    /// The lines of the boxes in `self.deco` along the run, with their shadows. Chrome draws an underline and an overline under the letters, and a
    /// line-through (`last`) over them.
    #[inline(never)]
    pub(super) fn deco_lines(&mut self, r: &Run, last: bool, shadow: Option<(Value, &ComputedStyle)>) {
        if let Some((v, style)) = shadow {
            self.ink_shadows(r, v, style, |b, (dx, dy), color| {
                let ink = b.ink.replace(color);
                let moved = Run { x: (r.x.0 + dx, r.x.1 + dx), top: r.top + dy, baseline: r.baseline + snap(dy), ..*r };
                b.deco_lines(&moved, last, None);
                b.ink = ink;
            });
        }
        for k in 0..self.deco.1.len() {
            let style = self.tree.style(self.deco.1[k]);
            let [under, over, through] = lines_of(style.get(Property::TextDecoration));
            let Metrics { size, ascent, .. } = Metrics::of(style);
            // As in Chrome: a tenth of the font size, cut down to whole pixels. A wave keeps the fraction.
            let mut exact = (size / 10.0).max(1.0);
            let auto = exact as i32;
            let (mut color, mut thick, mut kind, mut offset, mut below) = (argb(style.color(Property::TextColor)), auto, Keyword::Solid, None, false);
            if style.has(groups::TEXT) {
                let set = style.pictures();
                let px = |v: Value| match v {
                    Value::Length(Length::Px(x)) => Some(x),
                    Value::Length(Length::Percent(p)) => Some(p * size / 100.0),
                    Value::Length(Length::Calc(i)) => {
                        let (px, pct) = bare_css::cascade::picture_calc(i);
                        Some(px + pct * size / 100.0)
                    }
                    _ => None,
                };
                if let Value::Color(c) = set.get(Property::TextDecorationColor) {
                    color = argb(c);
                }
                if let Value::Keyword(k) = set.get(Property::TextDecorationStyle) {
                    kind = k;
                }
                if let Some(t) = px(set.get(Property::TextDecorationThickness)) {
                    thick = (t.round() as i32).max(1);
                    exact = t.max(1.0);
                }
                offset = px(set.get(Property::TextUnderlineOffset)).map(snap);
                below = match set.get(Property::TextUnderlinePosition) {
                    Value::Keyword(k) => k == Keyword::Under,
                    v => atoms(self.tree.styles, v).is_some_and(|l| l.iter().any(|a| a.word() == "under")),
                };
            }
            color = self.ink.unwrap_or(color);
            // The underline starts half its thickness below the baseline. The middle of the strike-through is two thirds of the
            // ascent under the top of the text.
            let ink = !matches!(style.pictures().find(Property::TextDecorationSkipInk), Some(Value::Keyword(Keyword::None)));
            if under && !last {
                let from = if below { snap(r.m.descent) } else { offset.map_or((exact / 2.0).ceil() as i32, |_| 0) };
                let from = from + offset.unwrap_or(0);
                let gaps = if ink { self.gaps(r, from, exact) } else { Vec::new() };
                self.deco_line(r, r.baseline + from, (thick, exact), kind, color, 1, &gaps);
            }
            if through && last {
                let y = r.top + r.m.ascent - ascent / 3.0 - exact / 2.0;
                self.deco_line(r, font::floor(y + 0.5) as i32, (thick, exact), kind, color, 0, &[]);
            }
            if over && !last {
                let from = -snap(r.m.ascent);
                let gaps = if ink { self.gaps(r, from, exact) } else { Vec::new() };
                self.deco_line(r, r.baseline + from, (thick, exact), kind, color, -1, &gaps);
            }
        }
    }

    /// `text-decoration-skip-ink`: the pixels that a line `from` rows under the baseline leaves free, because a letter crosses the line there.
    /// The letter keeps the thickness of the line free at each side, as in Chrome (`TextPainter::ClipDecorationLine`).
    fn gaps(&self, r: &Run, from: i32, exact: f32) -> Vec<(i32, i32)> {
        // A crossing of less than half a pixel does not count. The thickness is the exact one, also when the line covers whole rows.
        // The letters stand on a whole pixel row, but the line counts from its place that is not rounded.
        let from = r.top + r.m.ascent + (from - r.baseline) as f32;
        let band = (from + 0.5, from + exact - 0.5);
        let (text, by) = (&self.list.text[r.at as usize..(r.at + r.len) as usize], exact.min(13.0));
        let mut out = Vec::new();
        let Some(chain) = r.m.face.chain() else {
            built_gaps(text, r, r.x.0, band, by, &mut out);
            return out;
        };
        crate::web_parts(chain, text, r.x.0, r.m.size, r.spacing, |x, part| {
            match part {
                crate::WebPart::Built(text) => built_gaps(text, &Run { m: Metrics { face: r.m.face.built_in(), ..r.m }, ..*r }, x, band, by, &mut out),
                crate::WebPart::Glyph(n, id, _) => out.extend(crate::glyphs::gap_web(n, id, r.m.size, r.slant, band).map(|(x0, x1)| (snap(x + x0 - by), snap(x + x1 + by)))),
            }
            true
        });
        out
    }

    /// One line at the row `y`, with holes at `gaps`. `side`: where the second one of a `double` line goes.
    fn deco_line(&mut self, r: &Run, y: i32, (thick, exact): (i32, f32), kind: Keyword, color: u32, side: i32, gaps: &[(i32, i32)]) {
        if !gaps.is_empty() && !matches!(kind, Keyword::Solid | Keyword::Double) {
            let (mut from, end) = (font::floor(r.x.0) as i32, font::floor(r.x.1) as i32 + 1);
            for &(x0, x1) in gaps.iter().chain([&(end, end)]) {
                if x0 > from {
                    let reach = 3 * thick + 3;
                    self.list.lines.push(Item::PushClip(IRect { x0: from, y0: y - reach, x1: x0, y1: y + thick + reach }));
                    let at = self.list.lines.len();
                    self.deco_line(r, y, (thick, exact), kind, color, side, &[]);
                    // The piece between two gaps can be out of the line.
                    if self.list.lines.len() == at {
                        self.list.lines.pop();
                    } else {
                        self.list.lines.push(Item::PopClip);
                    }
                }
                from = from.max(x1);
            }
            return;
        }
        let line = IRect { x0: snap(r.x.0), y0: y, x1: snap(r.x.1), y1: y + thick };
        match kind {
            Keyword::Double => {
                self.soft(r.x, line, color, gaps);
                let by = if side < 0 { -(thick + 1) } else { thick + 1 };
                self.soft(r.x, IRect { y0: y + by, y1: y + by + thick, ..line }, color, gaps);
            }
            Keyword::Dotted | Keyword::Dashed => self.dashes(true, line, true, thick, color, kind == Keyword::Dotted),
            Keyword::Wavy => {
                // The curve of Blink (`decoration_line_painter.cc`): one cubic for each wave, both control points in its middle, one under the
                // line and one over it.
                if color >> 24 == 0 || line.intersect(self.view).is_empty() {
                    return;
                }
                let t = exact;
                let (step, control) = (0.5 + (2.0 * t + 0.5).round(), 0.5 + (3.0 * t + 0.5).round());
                let long = 2.0 * step;
                let mid = y as f32 + if side == 0 { t / 2.0 } else { side as f32 * (t + 1.0) };
                let at = self.list.points.len();
                let n = (((r.x.1 - r.x.0) / long * 8.0).ceil() as usize).clamp(1, 20_000);
                self.list.points.extend((0..=n).map(|i| {
                    let (wave, u) = ((i / 8) as f32, (i % 8) as f32 / 8.0);
                    let x = 3.0 * u * (1.0 - u) * step + long * u * u * u;
                    ((r.x.0 + wave * long + x).min(r.x.1), mid + 3.0 * u * (1.0 - u) * (1.0 - 2.0 * u) * control)
                }));
                // Short pieces: a stroke looks at each of its points for each pixel of its box.
                for from in (0..n).step_by(8) {
                    let points = (n - from).min(8) as u32 + 1;
                    self.list.lines.push(Item::Stroke { at: (at + from) as u32, n: points, width: t, color });
                }
            }
            _ => self.soft(r.x, line, color, gaps),
        }
    }

    /// A solid line from `x.0` to `x.1` in the rows of `line`, with holes at `gaps`. It covers a part of the pixel at each end: the color there is
    /// as strong as that part, as in Chrome.
    fn soft(&mut self, x: (f32, f32), line: IRect, color: u32, gaps: &[(i32, i32)]) {
        let mut part = |x0: i32, x1: i32, cover: f32| {
            let color = color & 0xff_ffff | (((color >> 24) as f32 * cover) as u32) << 24;
            let mut from = x0;
            for &(g0, g1) in gaps {
                self.rect(true, IRect { x0: from, x1: g0.min(x1), ..line }, color);
                from = from.max(g1);
            }
            self.rect(true, IRect { x0: from, x1, ..line }, color);
        };
        let (x0, x1) = (font::floor(x.0), font::floor(x.1));
        if x0 == x1 {
            return part(x0 as i32, x0 as i32 + 1, x.1 - x.0);
        }
        let cut = x.0 > x0;
        if cut {
            part(x0 as i32, x0 as i32 + 1, x0 + 1.0 - x.0);
        }
        part(x0 as i32 + cut as i32, x1 as i32, 1.0);
        if x.1 > x1 {
            part(x1 as i32, x1 as i32 + 1, x.1 - x1);
        }
    }

    fn letters_at(&mut self, r: &Run, (dx, dy): (f32, f32), color: u32) {
        if r.spacing != (0.0, 0.0) {
            self.list.lines.push(Item::Spacing { letter: r.spacing.0, word: r.spacing.1 });
        }
        if r.slant {
            self.list.lines.push(Item::Slant);
        }
        self.list.lines.push(Item::Text { x: r.x.0 + dx, baseline: r.baseline + snap(dy), size: r.m.size, color, at: r.at, len: r.len, face: r.m.face });
    }

    /// `text-shadow`, the last one first.
    #[inline(never)]
    pub(super) fn text_shadows(&mut self, r: &Run, v: Value, style: &ComputedStyle) {
        self.ink_shadows(r, v, style, |b, by, color| b.letters_at(r, by, color));
    }

    /// Each shadow of `text-shadow`, the last one first: `draw` gets its offset and its color.
    fn ink_shadows(&mut self, r: &Run, v: Value, style: &ComputedStyle, draw: impl Fn(&mut Self, (f32, f32), u32)) {
        for s in atoms(self.tree.styles, v).unwrap_or(&[]).rsplit(|a| *a == Atom::Comma) {
            let mut n = s.iter().filter_map(|a| a.px(0.0));
            let (dx, dy, blur) = (n.next().unwrap_or(0.0), n.next().unwrap_or(0.0), n.next().unwrap_or(0.0));
            let color = ink_of(s, style);
            if color >> 24 == 0 {
                continue;
            }
            let at = self.list.lines.len();
            draw(self, (dx, dy), color);
            if blur > 0.0 {
                let ops = vec![Op::Blur(blur / 2.0)];
                let by = crate::effect::reach(&ops) + r.m.size * 0.3;
                let y = r.baseline as f32 + dy;
                let b = out_box([r.x.0 + dx - by, y - r.m.ascent - by, r.x.1 + dx + by, y + r.m.descent + by]);
                self.through(true, at, b, Effect { ops, ..Effect::default() });
            }
        }
    }

    /// `-webkit-text-stroke`: a line along the outline of each letter.
    #[inline(never)]
    pub(super) fn text_stroke(&mut self, r: &Run, style: &ComputedStyle) {
        let set = style.pictures();
        let w = width_of(set, Property::TextStrokeWidth);
        let color = match set.get(Property::TextStrokeColor) {
            Value::Color(c) => argb(c),
            _ => argb(style.color(Property::TextColor)),
        };
        if w <= 0.0 || color >> 24 == 0 {
            return;
        }
        let text = self.list.text[r.at as usize..(r.at + r.len) as usize].to_string();
        let mut x = r.x.0;
        for (c, wide) in letters(&text, r) {
            let mut out = Vec::new();
            crate::glyphs::flatten(r.m.face, c, 6, |u, v| (x + (u - if r.slant { v * crate::glyphs::LEAN } else { 0.0 }) * r.m.size, r.baseline as f32 + v * r.m.size), &mut out);
            for line in out.split(|p| p.0.is_nan()).filter(|l| l.len() > 1) {
                let at = self.list.points.len() as u32;
                self.list.points.extend_from_slice(line);
                self.list.points.push(line[0]);
                self.list.lines.push(Item::Stroke { at, n: line.len() as u32 + 1, width: w, color });
            }
            x += wide;
        }
    }

    /// `text-emphasis`: a mark over or under each letter.
    #[inline(never)]
    pub(super) fn emphasis(&mut self, r: &Run, v: Value, style: &ComputedStyle) {
        let set = style.pictures();
        let one;
        let list = match v {
            Value::Keyword(k) => {
                one = [Atom::Word(k.name().into())];
                &one[..]
            }
            v => atoms(self.tree.styles, v).unwrap_or(&[]),
        };
        let color = match set.get(Property::TextEmphasisColor) {
            Value::Color(c) => argb(c),
            _ => argb(style.color(Property::TextColor)),
        };
        if color >> 24 == 0 {
            return;
        }
        let has = |w: &str| list.iter().any(|a| a.word() == w);
        let under = match set.get(Property::TextEmphasisPosition) {
            Value::Keyword(k) => k == Keyword::Under,
            v => atoms(self.tree.styles, v).is_some_and(|l| l.iter().any(|a| a.word() == "under")),
        };
        let own = list.iter().find_map(|a| if let Atom::Str(s) = a { s.chars().next() } else { None });
        // The marks have half the size of the text. The place is the middle of their line.
        let size = r.m.size / 2.0;
        let y = if under { r.baseline as f32 + r.m.descent + size * 0.6 } else { r.baseline as f32 - r.m.ascent - size * 0.6 };
        let text = self.list.text[r.at as usize..(r.at + r.len) as usize].to_string();
        let mut x = r.x.0;
        for (c, wide) in letters(&text, r) {
            let mid = x + wide / 2.0;
            x += wide;
            if c.is_whitespace() || c.is_ascii_punctuation() || wide == 0.0 {
                continue;
            }
            if let Some(mark) = own {
                let at = self.list.text.len() as u32;
                self.list.text.push(mark);
                let w = font::width_of(r.m.face, mark) as f32 * size / r.m.face.per_em();
                self.list.lines.push(Item::Text { x: mid - w / 2.0, baseline: snap(y + size * 0.35), size, color, at, len: mark.len_utf8() as u32, face: r.m.face });
                continue;
            }
            let points: Vec<(f32, f32)> = if has("triangle") {
                let h = size * 0.4;
                vec![(mid, y - h), (mid + h, y + h), (mid - h, y + h), (mid, y - h)]
            } else if has("sesame") {
                vec![(mid - size * 0.12, y - size * 0.12), (mid + size * 0.12, y + size * 0.12)]
            } else {
                vec![(mid, y)]
            };
            let wide = match points.len() {
                1 if has("circle") || has("double-circle") => size * 0.8,
                1 => size * 0.4,
                2 => size * 0.3,
                _ => size * 0.12,
            };
            let at = self.list.points.len() as u32;
            let n = points.len() as u32;
            self.list.points.extend(points);
            if n == 4 && !has("open") {
                self.list.lines.push(Item::Poly { at, n: 3, color, evenodd: false });
                continue;
            }
            if n == 1 && (has("open") || has("double-circle")) {
                // A ring of 24 lines.
                let ring = self.list.points.len() as u32;
                let q = wide / 2.0;
                self.list.points.extend((0..=24).map(|i| {
                    let (s, c) = (std::f32::consts::TAU * i as f32 / 24.0).sin_cos();
                    (mid + q * s, y - q * c)
                }));
                self.list.lines.push(Item::Stroke { at: ring, n: 25, width: (size * 0.08).max(0.7), color });
                if has("double-circle") {
                    self.list.lines.push(Item::Stroke { at, n: 1, width: wide * 0.55, color });
                }
                continue;
            }
            self.list.lines.push(Item::Stroke { at, n, width: wide, color });
        }
    }
}

/// `Builder::gaps` for text of a built-in face that starts at `x`.
fn built_gaps(text: &str, r: &Run, mut x: f32, band: (f32, f32), by: f32, out: &mut Vec<(i32, i32)>) {
    for (c, wide) in letters(text, r) {
        // Most letters stand on the baseline: an underline never meets them.
        let stands = band.0 > r.m.size * 0.03 && matches!(c, ' ' | '.' | ':' | '0'..='9' | 'a'..='f' | 'h' | 'i' | 'k'..='o' | 'r'..='x' | 'z' | 'A'..='I' | 'K'..='P' | 'R'..='Z');
        if !stands && let Some((x0, x1)) = crate::glyphs::gap(r.m.face, c, r.m.size, r.slant, band) {
            out.push((snap(x + x0 - by), snap(x + x1 + by)));
        }
        x += wide;
    }
}

/// The letters of `text` with their widths in pixels, the spacing of the run in them.
fn letters<'t>(text: &'t str, r: &Run) -> impl Iterator<Item = (char, f32)> + 't {
    let (m, (letter, word)) = (r.m, r.spacing);
    font::widths(r.m.face, text).map(move |(c, w)| (c, m.px(w) + if w != 0 { letter } else { 0.0 } + if c == ' ' || c == '\u{a0}' { word } else { 0.0 }))
}
