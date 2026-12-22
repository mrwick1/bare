//! The chrome band of the window: the tab row and the tool row above the page (`design-chrome.md`). The page draws in the rows below
//! the band and gets the rest of the window as its viewport. Places here are CSS pixels; `Out` scales them to the buffer.

use crate::shell_draw::{Out, put, width};
use bare_layout::font::{Face, Metrics};
use bare_paint::canvas::IRect;
use bare_paint::glyphs::Glyphs;

/// The height of the band in CSS pixels.
pub const TOP: u32 = 66;
/// The height of the tab row; the tool row is the rest.
const TABS: i32 = 30;
const TAB_MAX: i32 = 220;
const BUTTON: i32 = 32;
const SIZE: f32 = 13.0;

const BG: u32 = 0xFFDE_E1E6;
const TOOLS: u32 = 0xFFFF_FFFF;
const FIELD: u32 = 0xFFF1_F3F4;
const INK: u32 = 0xFF20_2124;
const DIM: u32 = 0xFF5F_6368;
const LINE: u32 = 0xFFDA_DCE0;
const LOAD: u32 = 0xFF1A_73E8;
const SELECT: u32 = 0xFFC2_DBFF;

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

/// What the band shows.
pub struct Bar<'a> {
    pub tabs: &'a [String],
    pub cur: usize,
    pub url: &'a str,
    /// The page is a bookmark: the star is filled.
    pub marked: bool,
    pub load: Load,
    /// The field is being edited: the caret (a char index), and whether the whole text is selected (the first key replaces it).
    pub edit: Option<(usize, bool)>,
}

/// The places of the parts of the band in a window `w` CSS pixels wide.
pub struct Places {
    pub tabs: Vec<IRect>,
    pub new_tab: IRect,
    /// Back, forward, reload.
    pub buttons: [IRect; 3],
    pub field: IRect,
    /// The star at the right end of the field.
    pub star: IRect,
}

pub fn places(w: i32, n: usize) -> Places {
    let tw = ((w - 8 - BUTTON) / n.max(1) as i32).clamp(1, TAB_MAX);
    let tabs = (0..n as i32).map(|i| IRect { x0: 4 + i * tw, y0: 4, x1: 4 + (i + 1) * tw, y1: TABS }).collect();
    let x = 4 + n as i32 * tw;
    let new_tab = IRect { x0: x, y0: 4, x1: x + BUTTON, y1: TABS };
    let b = |i: i32| IRect { x0: 4 + i * BUTTON, y0: TABS + 2, x1: 4 + (i + 1) * BUTTON, y1: TOP as i32 - 4 };
    let field = IRect { x0: 8 + 3 * BUTTON, y0: TABS + 4, x1: (w - 8).max(8 + 3 * BUTTON), y1: TOP as i32 - 6 };
    let star = IRect { x0: field.x1 - BUTTON, ..field };
    Places { tabs, new_tab, buttons: [b(0), b(1), b(2)], field, star }
}

/// A part of the band under the pointer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Tab(usize),
    Close(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Field,
    Star,
}

/// The width of the close cross at the right of a tab.
const CROSS: i32 = 20;

impl Places {
    /// The part at `(x, y)` CSS pixels, if any.
    pub fn hit(&self, x: f64, y: f64) -> Option<Hit> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let on = |r: &IRect| x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1;
        if let Some(i) = self.tabs.iter().position(on) {
            return Some(if x >= self.tabs[i].x1 - CROSS { Hit::Close(i) } else { Hit::Tab(i) });
        }
        let parts = [(self.new_tab, Hit::NewTab), (self.buttons[0], Hit::Back), (self.buttons[1], Hit::Forward), (self.buttons[2], Hit::Reload), (self.star, Hit::Star), (self.field, Hit::Field)];
        parts.into_iter().find(|(r, _)| on(r)).map(|(_, h)| h)
    }
}

/// The height of a row of the suggestions.
const ROW: i32 = 30;

/// Row `i` of the suggestions, in window CSS pixels: under the address field, over the page.
pub fn suggest_rect(field: IRect, i: usize) -> IRect {
    let y = TOP as i32 + i as i32 * ROW;
    IRect { x0: field.x0, y0: y, x1: field.x1, y1: y + ROW }
}

/// Draw the suggestions (URL and title) under the field, on the page canvas (its top is at `TOP`). `pick` is filled.
pub fn draw_suggest(out: &mut Out, glyphs: &mut Glyphs, field: IRect, list: &[(String, String)], pick: Option<usize>) {
    let m = Metrics::new(SIZE, Face::Sans);
    for (i, (url, title)) in list.iter().enumerate() {
        let r = suggest_rect(field, i);
        let r = IRect { y0: r.y0 - TOP as i32, y1: r.y1 - TOP as i32, ..r };
        out.fill(r, if pick == Some(i) { SELECT } else { TOOLS });
        out.fill(IRect { y0: r.y1 - 1, ..r }, LINE);
        let y = r.y0 + ((ROW as f32 - m.normal_line_height()) / 2.0) as i32;
        let tw = if title.is_empty() { 0 } else { (width(&m, title).ceil() as i32).min((r.x1 - r.x0) / 2) };
        put(out, glyphs, IRect { x1: r.x0 + 10 + tw, ..r }, (r.x0 + 10) as f32, y, &m, INK, title);
        let ux = r.x0 + 10 + tw + if tw > 0 { 16 } else { 0 };
        put(out, glyphs, IRect { x0: ux, ..r }, ux as f32, y, &m, LOAD, url);
    }
    if !list.is_empty() {
        let y1 = suggest_rect(field, list.len() - 1).y1 - TOP as i32;
        out.fill(IRect { x0: field.x0, y0: 0, x1: field.x0 + 1, y1 }, LINE);
        out.fill(IRect { x0: field.x1 - 1, y0: 0, x1: field.x1, y1 }, LINE);
    }
}

/// Draw the error page of a document that did not load on the page canvas: a heading, the URL and the reason, on white.
pub fn draw_failed(out: &mut Out, glyphs: &mut Glyphs, url: &str, why: &str) {
    let (w, h) = ((out.canvas.width as f32 / out.scale).round() as i32, (out.canvas.height as f32 / out.scale).round() as i32);
    let all = IRect { x0: 0, y0: 0, x1: w, y1: h };
    out.fill(all, TOOLS);
    let (head, m) = (Metrics::new(20.0, Face::SansBold), Metrics::new(SIZE, Face::Sans));
    let row = m.normal_line_height().ceil() as i32 + 6;
    let text = IRect { x0: 40, x1: w - 40, ..all };
    put(out, glyphs, text, 40.0, 60, &head, INK, "This page could not load");
    put(out, glyphs, text, 40.0, 100, &m, DIM, url);
    put(out, glyphs, text, 40.0, 100 + row, &m, INK, why);
}

/// A closed contour of `Out` CSS points in device pixels, for `fill_poly`.
fn poly(out: &mut Out, pts: &[(f32, f32)], color: u32) {
    let s = out.scale;
    let pts: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x * s, y * s)).collect();
    let clip = out.canvas.bounds();
    out.canvas.fill_poly(&pts, color, clip);
}

/// An arrow in button `r`, pointing left (`dir` 1) or right (-1).
fn arrow(out: &mut Out, r: IRect, dir: f32) {
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
    let (h, t) = (6.0 * dir, 1.0);
    poly(out, &[(cx - h, cy), (cx, cy - 6.0), (cx, cy - 2.0 * t), (cx + h, cy - t), (cx + h, cy + t), (cx, cy + 2.0 * t), (cx, cy + 6.0)], DIM);
}

/// A circle open at the top right with a head at its end: reload.
fn reload(out: &mut Out, r: IRect) {
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0);
    let (ro, ri) = (6.5, 4.5);
    let a = |i: i32| (-40.0 + i as f32 * 25.0f32).to_radians();
    let mut pts: Vec<(f32, f32)> = (0..=12).map(|i| (cx + ro * a(i).cos(), cy + ro * a(i).sin())).collect();
    pts.extend((0..=12).rev().map(|i| (cx + ri * a(i).cos(), cy + ri * a(i).sin())));
    poly(out, &pts, DIM);
    let (ex, ey) = (cx + 5.5 * a(0).cos(), cy + 5.5 * a(0).sin());
    poly(out, &[(ex - 4.0, ey - 1.0), (ex + 3.0, ey - 5.0), (ex + 2.0, ey + 3.0)], DIM);
}

/// A five-point star: filled for a bookmark, an outline otherwise.
fn star(out: &mut Out, r: IRect, filled: bool) {
    let (cx, cy) = ((r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0 + 0.5);
    let pts = |ro: f32| -> Vec<(f32, f32)> {
        (0..10).map(|i| {
            let (a, d) = ((-90.0 + i as f32 * 36.0f32).to_radians(), if i % 2 == 0 { ro } else { ro * 0.45 });
            (cx + d * a.cos(), cy + d * a.sin())
        }).collect()
    };
    poly(out, &pts(7.5), if filled { LOAD } else { DIM });
    if !filled {
        poly(out, &pts(5.5), FIELD);
    }
}

/// Draw the band into `out`, which is the band only: `TOP` CSS pixels high.
pub fn draw(out: &mut Out, glyphs: &mut Glyphs, bar: &Bar) {
    let w = (out.canvas.width as f32 / out.scale).round() as i32;
    let m = Metrics::new(SIZE, Face::Sans);
    let p = places(w, bar.tabs.len());
    out.fill(IRect { x0: 0, y0: 0, x1: w, y1: TABS }, BG);
    out.fill(IRect { x0: 0, y0: TABS, x1: w, y1: TOP as i32 }, TOOLS);
    let row = |r: IRect| r.y0 + ((r.y1 - r.y0) as f32 - m.normal_line_height()).max(0.0) as i32 / 2;
    for (i, (r, t)) in p.tabs.iter().zip(bar.tabs).enumerate() {
        if i == bar.cur {
            out.fill(IRect { y1: TABS, ..*r }, TOOLS);
        } else if i + 1 != bar.cur {
            out.fill(IRect { x0: r.x1 - 1, y0: r.y0 + 5, y1: r.y1 - 5, ..*r }, LINE);
        }
        let x = IRect { x0: r.x1 - CROSS, ..*r };
        let text = IRect { x1: x.x0, ..*r };
        put(out, glyphs, IRect { x0: text.x0 + 8, ..text }, (text.x0 + 8) as f32, row(text), &m, INK, t);
        put(out, glyphs, x, x.x0 as f32 + 5.0, row(x), &m, DIM, "×");
    }
    put(out, glyphs, p.new_tab, p.new_tab.x0 as f32 + (BUTTON as f32 - width(&m, "+")) / 2.0, row(p.new_tab), &m, INK, "+");
    arrow(out, p.buttons[0], 1.0);
    arrow(out, p.buttons[1], -1.0);
    reload(out, p.buttons[2]);
    out.fill(p.field, FIELD);
    let tx = p.field.x0 + 10;
    match bar.edit {
        Some((_, true)) if !bar.url.is_empty() => {
            let r = IRect { x0: tx, y0: p.field.y0 + 4, x1: tx + width(&m, bar.url).ceil() as i32, y1: p.field.y1 - 4 }.intersect(p.field);
            out.fill(r, SELECT);
        }
        Some((caret, _)) => {
            let head: String = bar.url.chars().take(caret).collect();
            let x = tx + width(&m, &head).round() as i32;
            out.fill(IRect { x0: x, y0: p.field.y0 + 4, x1: x + 1, y1: p.field.y1 - 4 }.intersect(p.field), INK);
        }
        None => {}
    }
    let text = IRect { x1: p.star.x0, ..p.field };
    put(out, glyphs, text, tx as f32, row(text), &m, INK, bar.url);
    star(out, p.star, bar.marked);
    out.fill(IRect { x0: 0, y0: TOP as i32 - 1, x1: w, y1: TOP as i32 }, LINE);
    let part = match bar.load {
        Load::Done => 0,
        Load::Doc => w / 3,
        Load::Rest => w * 2 / 3,
    };
    out.fill(IRect { x0: 0, y0: TOP as i32 - 2, x1: part, y1: TOP as i32 }, LOAD);
}
