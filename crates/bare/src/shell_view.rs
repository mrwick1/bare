//! What the window shows over the page (`docs/internal/design-no-bars.md`): the edge at the top (where am I), the box (search, address and commands), the
//! strip of the open pages and the ring. Nothing takes room from the page. This file has the places and the drawing; `shell.rs` has the state.
//! Places are CSS pixels of the window; `Out` scales them to the buffer.

use crate::shell_draw::{Out, put, width};
use bare_layout::font::{Face, Metrics};
use bare_paint::canvas::{IRect, Shape};
use bare_paint::glyphs::Glyphs;

/// The height of the edge.
pub const EDGE: i32 = 34;
/// The pointer shows the edge when it is this near to the top.
pub const REACH: f64 = 6.0;
/// The room for the three window buttons of a Mac.
const LIGHTS: i32 = if cfg!(target_os = "macos") { 76 } else { 6 };
const BUTTON: i32 = 32;
const SIZE: f32 = 13.0;
const LOAD: u32 = 0xFF1A_73E8;
/// The colours of the dots: a site always has the same one.
const DOTS: [u32; 8] = [0xFFE8_762C, 0xFF6B_4FBB, 0xFFB5_482A, 0xFF4A_7A8C, 0xFFC4_302B, 0xFF2F_8F5B, 0xFFB0_8900, 0xFF3A_6FD8];

/// The colours of the panels.
struct Look {
    panel: u32,
    ink: u32,
    dim: u32,
    line: u32,
    /// The picked row or page, and the text on it.
    pick: u32,
    on_pick: u32,
    field: u32,
}

fn look() -> Look {
    if bare_css::at_rules::prefers_dark() {
        Look { panel: 0xFF1D_232B, ink: 0xFFEE_F1F4, dim: 0xFF9A_A5B2, line: 0xFF46_505C, pick: 0xFFEE_F1F4, on_pick: 0xFF1D_232B, field: 0xFF34_5078 }
    } else {
        Look { panel: 0xFFFF_FFFF, ink: 0xFF1D_232B, dim: 0xFF59_636F, line: 0xFF98_A1AD, pick: 0xFF1D_232B, on_pick: 0xFFFF_FFFF, field: 0xFFC2_DBFF }
    }
}

/// The colour of the window while there is no page to show.
pub fn blank() -> u32 {
    look().panel
}

/// How far the current page has loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Load {
    #[default]
    Done,
    /// The document is on its way.
    Doc,
    /// The document shows; its `load` event has not run.
    Rest,
}

/// The site of a URL, as the edge shows it: the host, with the scheme when it is not `https`. Another URL shows as it is.
pub fn site(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://").filter(|(s, _)| matches!(*s, "http" | "https")) else { return url.to_string() };
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // A user name can look like a host (`https://bank.test@evil.test`).
    let host = host.rsplit('@').next().unwrap_or(host);
    if scheme == "https" { host.strip_prefix("www.").unwrap_or(host).to_string() } else { format!("http://{host}") }
}

fn dot_color(site: &str) -> u32 {
    let h = site.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    DOTS[(h % 8) as usize]
}

pub fn within(r: &IRect, x: f64, y: f64) -> bool {
    let (x, y) = (x.floor() as i32, y.floor() as i32);
    x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1
}

/// `text`, cut with `…` so that it is at most `max` wide.
fn cut(m: &Metrics, text: &str, max: i32) -> String {
    if text.chars().count() < 300 && width(m, text) <= max as f32 {
        return text.to_string();
    }
    let mut t: String = text.chars().take(300).collect();
    while !t.is_empty() && width(m, &t) + width(m, "…") > max as f32 {
        t.pop();
    }
    t + "…"
}

/// The top of a line of text in the middle of `r`.
fn row(m: &Metrics, r: &IRect) -> i32 {
    r.y0 + ((r.y1 - r.y0) as f32 - m.normal_line_height()).max(0.0) as i32 / 2
}

fn round(out: &mut Out, r: IRect, rad: f32, color: u32) {
    let (dev, clip) = (out.dev(r), out.canvas.bounds());
    out.canvas.fill_shape(&Shape::new(dev, [rad * out.scale; 8]), color, clip);
}

/// A round panel with a line around it.
fn panel(out: &mut Out, r: IRect, rad: f32, l: &Look) {
    round(out, r, rad, l.line);
    round(out, IRect { x0: r.x0 + 1, y0: r.y0 + 1, x1: r.x1 - 1, y1: r.y1 - 1 }, rad - 1.0, l.panel);
}

fn dot(out: &mut Out, x: i32, r: &IRect, site: &str) {
    let y = (r.y0 + r.y1) / 2 - 5;
    round(out, IRect { x0: x, y0: y, x1: x + 10, y1: y + 10 }, 3.0, dot_color(site));
}

/// A closed contour in CSS points.
fn poly(out: &mut Out, pts: &[(f32, f32)], color: u32) {
    let pts: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x * out.scale, y * out.scale)).collect();
    let clip = out.canvas.bounds();
    out.canvas.fill_poly(&pts, color, clip);
}

/// An arrow in `r`, to the left (`dir` 1) or to the right (-1).
fn arrow(out: &mut Out, r: IRect, dir: f32, color: u32) {
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
    let h = 6.0 * dir;
    poly(out, &[(cx - h, cy), (cx, cy - 6.0), (cx, cy - 1.0), (cx + h, cy - 1.0), (cx + h, cy + 1.0), (cx, cy + 1.0), (cx, cy + 6.0)], color);
}

/// A five-point star: full for a bookmark, else a dim one.
fn star(out: &mut Out, r: IRect, color: u32) {
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0 + 0.5);
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|i| {
            let (a, d) = ((-90.0 + i as f32 * 36.0f32).to_radians(), if i % 2 == 0 { 7.5 } else { 3.4 });
            (cx + d * a.cos(), cy + d * a.sin())
        })
        .collect();
    poly(out, &pts, color);
}

/// What the edge shows.
pub struct Edge<'a> {
    pub url: &'a str,
    pub title: &'a str,
    pub marked: bool,
    pub pages: usize,
}

/// A part of the edge under the pointer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Back,
    Forward,
    Site,
    Star,
    Pages,
    /// No part: a press moves the window.
    Rest,
}

/// The parts of the edge, in a window `w` wide. The name of the site opens the box; the free part moves the window.
pub struct EdgePlaces {
    pub back: IRect,
    pub forward: IRect,
    pub site: IRect,
    pub star: IRect,
    pub pages: IRect,
}

impl Edge<'_> {
    /// The text for the site and for the title.
    fn names(&self) -> (String, &str) {
        if self.url == "about:blank" { ("Search or type an address".into(), "") } else { (site(self.url), if self.title == self.url { "" } else { self.title }) }
    }

    pub fn places(&self, w: i32) -> EdgePlaces {
        let (m, bold) = (Metrics::new(SIZE, Face::Sans), Metrics::new(SIZE, Face::SansBold));
        let at = |x0: i32, x1: i32| IRect { x0, y0: 0, x1: x1.max(x0), y1: EDGE };
        let (site, title) = self.names();
        let x = LIGHTS + 2 * BUTTON;
        let need = 6 + 18 + width(&bold, &site).ceil() as i32 + if title.is_empty() { 0 } else { 14 + width(&m, title).ceil() as i32 } + 8;
        // One page needs no count.
        let count = if self.pages > 1 { width(&m, &self.count()).ceil() as i32 + 20 } else { 0 };
        let right = w - 6 - count;
        // Some of the edge stays free, to move the window with it.
        let end = (x + need).min(right - BUTTON - 40).max(x);
        EdgePlaces { back: at(LIGHTS, LIGHTS + BUTTON), forward: at(LIGHTS + BUTTON, x), site: at(x, end), star: at(right - BUTTON, right), pages: at(right, w - 6) }
    }

    fn count(&self) -> String {
        format!("{} pages", self.pages)
    }

    pub fn hit(&self, w: i32, x: f64, y: f64) -> Hit {
        let p = self.places(w);
        let parts = [(p.back, Hit::Back), (p.forward, Hit::Forward), (p.star, Hit::Star), (p.pages, Hit::Pages), (p.site, Hit::Site)];
        parts.iter().find(|(r, _)| within(r, x, y)).map_or(Hit::Rest, |p| p.1)
    }

    pub fn draw(&self, out: &mut Out, glyphs: &mut Glyphs, w: i32) {
        let (l, m, bold) = (look(), Metrics::new(SIZE, Face::Sans), Metrics::new(SIZE, Face::SansBold));
        let p = self.places(w);
        out.fill(IRect { x0: 0, y0: 0, x1: w, y1: EDGE }, l.panel);
        out.fill(IRect { x0: 0, y0: EDGE - 1, x1: w, y1: EDGE }, l.line);
        arrow(out, p.back, 1.0, l.dim);
        arrow(out, p.forward, -1.0, l.dim);
        let (site, title) = self.names();
        dot(out, p.site.x0 + 6, &p.site, &site);
        let x = p.site.x0 + 24;
        let t = cut(&bold, &site, p.site.x1 - x);
        put(out, glyphs, p.site, x as f32, row(&bold, &p.site), &bold, l.ink, &t);
        let x = x + width(&bold, &t).ceil() as i32 + 14;
        if x + 20 < p.site.x1 && !title.is_empty() {
            put(out, glyphs, p.site, x as f32, row(&m, &p.site), &m, l.dim, &cut(&m, title, p.site.x1 - x));
        }
        star(out, p.star, if self.marked { LOAD } else { l.line });
        put(out, glyphs, p.pages, p.pages.x0 as f32 + 10.0, row(&m, &p.pages), &m, l.ink, &self.count());
    }
}

/// The line at the top of the page while it loads. It does not move by itself, so a page that loads costs no frame for it.
pub fn draw_load(out: &mut Out, w: i32, load: Load) {
    let part = match load {
        Load::Done => return,
        Load::Doc => w / 3,
        Load::Rest => w * 2 / 3,
    };
    out.fill(IRect { x0: 0, y0: 0, x1: part, y1: 2 }, LOAD);
}

/// One row of the box: what it says, a note at the right, and the site for the dot (none for a command).
pub struct Row {
    pub label: String,
    pub note: String,
    pub site: Option<String>,
}

const FIELD: i32 = 60;
const ROW: i32 = 40;

/// The box in a window of `w` by `h` with `n` rows: the panel and the field.
fn box_place(w: i32, h: i32, n: usize) -> (IRect, IRect) {
    let bw = 560.min(w - 40).max(1);
    let (x, y) = ((w - bw) / 2, (h / 8).min(76));
    let rows = if n == 0 { 0 } else { n as i32 * ROW + 12 };
    let field = IRect { x0: x, y0: y, x1: x + bw, y1: y + FIELD };
    (IRect { y1: field.y1 + rows, ..field }, field)
}

/// How many rows fit in a window `h` high.
pub fn box_rows(h: i32) -> usize {
    ((h - (h / 8).min(76) - FIELD - 32) / ROW).max(0) as usize
}

/// Row `i` of the box.
pub fn box_row(w: i32, h: i32, i: usize) -> IRect {
    let f = box_place(w, h, 0).1;
    let y = f.y1 + 6 + i as i32 * ROW;
    IRect { x0: f.x0 + 6, y0: y, x1: f.x1 - 6, y1: y + ROW }
}

/// Is `(x, y)` on the box?
pub fn on_box(w: i32, h: i32, n: usize, x: f64, y: f64) -> bool {
    within(&box_place(w, h, n).0, x, y)
}

/// What the box shows: its text, the caret (a char index), whether all the text is selected (the first key replaces it), the rows and the pick.
pub struct Asks<'a> {
    pub text: &'a str,
    pub caret: usize,
    pub all: bool,
    pub rows: &'a [&'a Row],
    pub pick: Option<usize>,
}

pub fn draw_box(out: &mut Out, glyphs: &mut Glyphs, (w, h): (i32, i32), a: &Asks) {
    let l = look();
    out.fill(IRect { x0: 0, y0: 0, x1: w, y1: h }, 0x471D_232B);
    let (all, field) = box_place(w, h, a.rows.len());
    panel(out, all, 12.0, &l);
    let big = Metrics::new(21.0, Face::Sans);
    let (inner, y) = (IRect { x0: field.x0 + 20, x1: field.x1 - 20, ..field }, row(&big, &field));
    let line = IRect { y0: y, y1: y + big.normal_line_height().ceil() as i32, ..inner };
    if a.text.is_empty() {
        put(out, glyphs, inner, inner.x0 as f32, y, &big, l.dim, "Search, address or command");
    }
    let head: String = a.text.chars().take(a.caret).collect();
    let at = width(&big, &head).round() as i32;
    // A long text moves to the left, so that the caret stays in the field. A selected one shows its start.
    let x = inner.x0 - if a.all { 0 } else { (at - (inner.x1 - inner.x0 - 2)).max(0) };
    if a.all && !a.text.is_empty() {
        out.fill(IRect { x0: x, x1: x + width(&big, a.text).ceil() as i32, ..line }.intersect(inner), l.field);
    } else {
        out.fill(IRect { x0: x + at, x1: x + at + 2, ..line }.intersect(inner), l.ink);
    }
    put(out, glyphs, inner, x as f32, y, &big, l.ink, a.text);
    if !a.rows.is_empty() {
        out.fill(IRect { x0: field.x0 + 1, y0: field.y1 - 1, x1: field.x1 - 1, y1: field.y1 }, l.line);
    }
    let (m, small) = (Metrics::new(14.0, Face::Sans), Metrics::new(12.5, Face::Sans));
    for (i, r) in a.rows.iter().enumerate() {
        let b = box_row(w, h, i);
        let on = a.pick == Some(i);
        if on {
            round(out, b, 7.0, l.pick);
        }
        if let Some(s) = &r.site {
            dot(out, b.x0 + 14, &b, s);
        }
        let note = cut(&small, &r.note, (b.x1 - b.x0) / 3);
        let nx = b.x1 - 14 - width(&small, &note).ceil() as i32;
        put(out, glyphs, b, nx as f32, row(&small, &b), &small, if on { l.on_pick } else { l.dim }, &note);
        put(out, glyphs, b, b.x0 as f32 + 36.0, row(&m, &b), &m, if on { l.on_pick } else { l.ink }, &cut(&m, &r.label, nx - 12 - b.x0 - 36));
    }
}

/// The picture of a page in the strip, in CSS pixels.
const PIC: (i32, i32) = (114, 70);
const MINI: i32 = 124;
const GAP: i32 = 6;

/// The picture of a page in the strip: buffer pixels, row by row.
pub struct Pic {
    w: usize,
    h: usize,
    pixels: Vec<u32>,
}

impl Pic {
    /// The top of a frame of `w` by `h` buffer pixels, as wide as a picture. Each pixel is the mean of 9 of the frame, so a big window costs no more.
    pub fn of(frame: &[u32], w: usize, h: usize, scale: f32) -> Pic {
        let px = |v: i32| (v as f32 * scale).round() as usize;
        let (pw, ph) = (px(PIC.0), px(PIC.1));
        let step = w as f32 / pw as f32;
        let mut pixels = vec![blank(); pw * ph];
        for y in 0..ph {
            for x in 0..pw {
                let (mut sum, mut n) = ([0u32; 3], 0);
                for (i, j) in (0..9).map(|k| (k % 3, k / 3)) {
                    let at = |v: usize, k: usize| ((v as f32 + (k as f32 + 0.5) / 3.0) * step) as usize;
                    let (sx, sy) = (at(x, i), at(y, j));
                    if sx < w && sy < h {
                        let p = frame[sy * w + sx];
                        for (s, c) in sum.iter_mut().zip([p >> 16, p >> 8, p]) {
                            *s += c & 0xFF;
                        }
                        n += 1;
                    }
                }
                if n > 0 {
                    pixels[y * pw + x] = 0xFF00_0000 | (sum[0] / n) << 16 | (sum[1] / n) << 8 | sum[2] / n;
                }
            }
        }
        Pic { w: pw, h: ph, pixels }
    }
}

/// The pages that the strip shows, of `n`: as many as fit in the width, with page `at` among them.
pub fn strip_shown(w: i32, n: usize, at: usize) -> std::ops::Range<usize> {
    let fit = (((w - 40 + GAP) / (MINI + GAP)).max(1) as usize).min(n);
    let first = (at + 1).saturating_sub(fit);
    first..first + fit
}

/// Page `i` of the strip in a window of `w` by `h`.
pub fn strip_page(w: i32, h: i32, shown: &std::ops::Range<usize>, i: usize) -> IRect {
    let all = shown.len() as i32 * (MINI + GAP) - GAP;
    let x = (w - all) / 2 + (i - shown.start) as i32 * (MINI + GAP);
    IRect { x0: x, y0: h - 26 - 103, x1: x + MINI, y1: h - 26 }
}

/// Draw the strip: the site and the picture of each page that shows (no picture: it is not made yet, or the page has not loaded).
pub fn draw_strip(out: &mut Out, glyphs: &mut Glyphs, (w, h): (i32, i32), pages: &[(String, Option<&Pic>)], at: usize) {
    let (l, m) = (look(), Metrics::new(12.0, Face::Sans));
    let shown = strip_shown(w, pages.len(), at);
    let (a, b) = (strip_page(w, h, &shown, shown.start), strip_page(w, h, &shown, shown.end - 1));
    panel(out, IRect { x0: a.x0 - 8, y0: a.y0 - 8, x1: b.x1 + 8, y1: b.y1 + 8 }, 12.0, &l);
    for i in shown.clone() {
        let r = strip_page(w, h, &shown, i);
        let (site, pic) = &pages[i];
        if i == at {
            round(out, r, 8.0, l.pick);
        }
        let p = IRect { x0: r.x0 + 5, y0: r.y0 + 5, x1: r.x0 + 5 + PIC.0, y1: r.y0 + 5 + PIC.1 };
        out.fill(IRect { x0: p.x0 - 1, y0: p.y0 - 1, x1: p.x1 + 1, y1: p.y1 + 1 }, l.line);
        out.fill(p, l.panel);
        if let Some(pic) = pic {
            let (d, cw, ch) = (out.dev(p), out.canvas.width as usize, out.canvas.height as usize);
            let (x, y) = (d.x0.max(0) as usize, d.y0.max(0) as usize);
            let n = pic.w.min(cw.saturating_sub(x));
            for (k, line) in pic.pixels.chunks_exact(pic.w).enumerate().take(pic.h.min(ch.saturating_sub(y))) {
                out.canvas.pixels[(y + k) * cw + x..][..n].copy_from_slice(&line[..n]);
            }
        }
        let lab = IRect { x0: r.x0 + 5, y0: p.y1 + 4, x1: r.x1 - 5, y1: r.y1 - 2 };
        dot(out, lab.x0, &lab, site);
        put(out, glyphs, lab, lab.x0 as f32 + 16.0, row(&m, &lab), &m, if i == at { l.on_pick } else { l.ink }, &cut(&m, site, lab.x1 - lab.x0 - 16));
    }
}

/// One thing that the ring offers: the site for the dot (none for a command), and its direction from the middle (0 is right, down is positive).
pub struct Spoke {
    pub label: String,
    pub site: Option<String>,
    pub angle: f32,
}

const EIGHTH: f32 = std::f32::consts::FRAC_PI_4;
pub const RIGHT: f32 = 0.0;
pub const DOWN_RIGHT: f32 = EIGHTH;
pub const DOWN: f32 = 2.0 * EIGHTH;
pub const DOWN_LEFT: f32 = 3.0 * EIGHTH;
pub const LEFT: f32 = 4.0 * EIGHTH;
pub const UP_LEFT: f32 = -3.0 * EIGHTH;
pub const UP: f32 = -2.0 * EIGHTH;
pub const UP_RIGHT: f32 = -EIGHTH;
const PILL: (i32, i32) = (168, 38);
const HUB: (i32, i32) = (150, 40);
/// The height from one row of the ring to the next. There are five.
const STEP: i32 = 58;
/// From the middle to the inner end of a spoke at the side, and of one beside the top or the bottom.
const SIDE: i32 = 103;
const SLANT: i32 = 68;
/// How much farther the pointer goes to the side than up for the same angle: the ring is wider than it is high.
const WIDE: f32 = 1.6;

/// The sizes of the ring in a window: the middle for a press at `at`, the width of a spoke and the height of a row. All of it stays in the window
/// when there is room.
fn ring_place((w, h): (i32, i32), at: (f64, f64)) -> ((i32, i32), i32, i32) {
    let (wide, step) = ((w / 2 - SIDE - 8).clamp(40, PILL.0), ((h / 2 - PILL.1 / 2 - 8) / 2).clamp(20, STEP));
    let mid = |at: f64, size: i32, room: i32| if size < 2 * room { size / 2 } else { (at.round() as i32).clamp(room, size - room) };
    ((mid(at.0, w, SIDE + wide + 8), mid(at.1, h, 2 * step + PILL.1 / 2 + 8)), wide, step)
}

fn pill((cx, cy): (i32, i32), (w, h): (i32, i32)) -> IRect {
    let (x0, y0) = (cx - w / 2, cy - h / 2);
    IRect { x0, y0, x1: x0 + w, y1: y0 + h }
}

/// The place of the spoke at `angle` that is `wide` (at most `PILL.0`). The inner ends make the ring, so its shape does not follow the labels.
fn spoke_place(((cx, cy), max, step): ((i32, i32), i32, i32), angle: f32, wide: i32) -> IRect {
    let (dx, dy) = (angle.cos(), angle.sin());
    let wide = wide.min(max);
    let (inner, rows) = if dx.abs() < 0.1 { (-wide / 2, 2) } else if dy.abs() < 0.1 { (SIDE, 0) } else { (SLANT, 1) };
    let x0 = if dx < -0.1 { cx - inner - wide } else { cx + inner };
    let y0 = cy + rows * step * if dy < 0.0 { -1 } else { 1 } - PILL.1 / 2;
    IRect { x0, y0, x1: x0 + wide, y1: y0 + PILL.1 }
}

/// The place of the spoke at `angle`, with the longest label.
pub fn ring_spoke(size: (i32, i32), at: (f64, f64), angle: f32) -> IRect {
    spoke_place(ring_place(size, at), angle, PILL.0)
}

/// The spoke that a release at `p` takes: the one under the pointer, or else the one in the direction of the move. The direction counts from the
/// press, so that a short move does the same thing near a corner, where the ring is not around the pointer.
pub fn ring_hot(size: (i32, i32), at: (f64, f64), spokes: &[&Spoke], p: (f64, f64)) -> Option<usize> {
    if let Some(i) = spokes.iter().position(|s| within(&ring_spoke(size, at, s.angle), p.0, p.1)) {
        return Some(i);
    }
    let (dx, dy) = ((p.0 - at.0) as f32 / WIDE, (p.1 - at.1) as f32);
    if dx.hypot(dy) < 36.0 || within(&pill(ring_place(size, at).0, HUB), p.0, p.1) {
        return None;
    }
    // One of eight directions: one with nothing to offer does nothing, and does not give its neighbor.
    let eighth = |a: f32| (a / EIGHTH).round().rem_euclid(8.0) as i32;
    spokes.iter().position(|s| eighth(s.angle) == eighth(dy.atan2(dx)))
}

/// `color` with the part `a` of its opacity.
fn fade(color: u32, a: f32) -> u32 {
    ((color >> 24) as f32 * a).round() as u32 * 0x100_0000 | color & 0xFF_FFFF
}

/// The colour between `a` and `b`.
fn blend(a: u32, b: u32, t: f32) -> u32 {
    [24, 16, 8, 0].into_iter().fold(0, |c, k| {
        let (a, b) = ((a >> k & 255) as f32, (b >> k & 255) as f32);
        c | ((a + (b - a) * t).round() as u32) << k
    })
}

/// `color` over the pixel `d` with the opacity `a` (0 to 256).
fn over(d: u32, color: u32, a: u32) -> u32 {
    let part = |mask: u32| ((d & mask) * (256 - a) + (color & mask) * a) >> 8 & mask;
    0xFF00_0000 | part(0xFF_00FF) | part(0xFF00)
}

/// A panel with round ends and a soft shadow. Each pixel gets both at once, from its distance to the panel: a fill for each step of the shadow took 7 ms
/// for the nine panels of the ring.
fn soft(out: &mut Out, r: IRect, color: u32, a: f32) {
    let (s, d) = (out.scale, out.dev(r));
    let (rad, reach) = ((d.y1 - d.y0) as f32 / 2.0, 7.0 * s);
    let (cx, cy, half) = ((d.x0 + d.x1) as f32 / 2.0, (d.y0 + d.y1) as f32 / 2.0, ((d.x1 - d.x0) as f32 / 2.0 - rad).max(0.0));
    let pad = (reach + 2.0 * s).ceil() as i32;
    let all = IRect { x0: d.x0 - pad, y0: d.y0 - pad, x1: d.x1 + pad, y1: d.y1 + pad }.intersect(out.canvas.bounds());
    if all.is_empty() {
        return;
    }
    let w = out.canvas.width as usize;
    for y in all.y0..all.y1 {
        let dy = y as f32 + 0.5 - cy;
        let line = &mut out.canvas.pixels[y as usize * w..][all.x0 as usize..all.x1 as usize];
        for (x, p) in (all.x0..).zip(line) {
            let dx = ((x as f32 + 0.5 - cx).abs() - half).max(0.0);
            let far = |dy: f32| (dx * dx + dy * dy).sqrt() - rad;
            let fill = (0.5 - far(dy)).clamp(0.0, 1.0);
            if fill < 1.0 || a < 1.0 {
                let shade = 1.0 - (far(dy - 2.0 * s) / reach).clamp(0.0, 1.0);
                *p = over(*p, 0, (shade * shade * 0.24 * a * 256.0) as u32);
            }
            *p = over(*p, color, (fill * a * 256.0) as u32);
        }
    }
}

/// Draw the ring of a press at `at`: the site in the middle and the spokes around it. `grow` is how far it has opened, and `heat` how much each
/// spoke is the picked one (0 to 1).
pub fn draw_ring(out: &mut Out, glyphs: &mut Glyphs, size: (i32, i32), at: (f64, f64), site: &str, spokes: &[&Spoke], grow: f32, heat: &[f32]) {
    let (l, m, bold) = (look(), Metrics::new(SIZE, Face::Sans), Metrics::new(SIZE, Face::SansBold));
    // Fast at first, then slow.
    let a = 1.0 - (1.0 - grow).powi(3);
    out.fill(IRect { x0: 0, y0: 0, x1: size.0, y1: size.1 }, fade(0x381D_232B, a));
    let place = ring_place(size, at);
    let (cx, cy) = place.0;
    for (s, &t) in spokes.iter().zip(heat) {
        let lead = if s.site.is_some() { 16 } else { 0 };
        let label = cut(&m, &s.label, place.1 - 28 - lead);
        let r = spoke_place(place, s.angle, width(&m, &label).ceil() as i32 + lead + 28);
        // It comes out of the middle.
        let part = 0.4 * (1.0 - a);
        let (dx, dy) = ((((r.x0 + r.x1) / 2 - cx) as f32 * part).round() as i32, (((r.y0 + r.y1) / 2 - cy) as f32 * part).round() as i32);
        let r = IRect { x0: r.x0 - dx, y0: r.y0 - dy, x1: r.x1 - dx, y1: r.y1 - dy };
        soft(out, r, blend(l.panel, l.pick, t), a);
        if let Some(s) = &s.site {
            let y = (r.y0 + r.y1) / 2 - 5;
            round(out, IRect { x0: r.x0 + 14, y0: y, x1: r.x0 + 24, y1: y + 10 }, 5.0, fade(dot_color(s), a));
        }
        put(out, glyphs, r, (r.x0 + 14 + lead) as f32, row(&m, &r), &m, fade(blend(l.ink, l.on_pick, t), a), &label);
    }
    let hub = pill(place.0, HUB);
    soft(out, hub, l.panel, a);
    let label = cut(&bold, site, HUB.0 - 28);
    put(out, glyphs, hub, cx as f32 - width(&bold, &label) / 2.0, row(&bold, &hub), &bold, fade(l.ink, a), &label);
}
