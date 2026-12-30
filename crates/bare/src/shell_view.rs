//! What the window shows over the page (`docs/internal/design-no-bars.md`): the edge at the top (where am I), the box (search, address and commands) and the
//! strip of the open pages. Nothing takes room from the page. This file has the places and the drawing; `shell.rs` has the state.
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
