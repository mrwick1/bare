//! The interactive page in the window: a `Browser` (with its `Session`, when it came from a URL), painted into the window
//! buffer, and the window events turned into DOM events.
//!
//! Flow of one input event (`Page::handle`): hit test the point on the current layout (`bare_paint::hit`, the same paint
//! order as the picture) -> `Browser::ui_*` (events and default actions: `browser_ui.rs`) -> if the page may look different,
//! let the session run what the listeners queued (microtasks, fetches, a navigation), mark the frame stale and ask for one
//! frame. A stale frame cascades and lays out the page again only when its render key moved (`Browser::render_key`: the
//! tree, its text, the window size, the sheets, and the `:hover`, `:active` and focus state that the rules read). When only
//! the user action state moved, the new cascade is compared with the old one (`Styles::change`): the same values keep the
//! frame, and a change of colors and the like keeps the layout and builds the display list again. A stale frame with the same
//! key builds the display list again only when the values, checkboxes and selects that it shows changed. A frame then paints, and draws what the paint crate does not yet: the text of the `<input>` and
//! `<textarea>` fields, the selection and the caret.
//!
//! The caret is steady (no blink), so an idle window wakes for nothing. Password text is shown as bullets.
//!
//! Timers (S5): `tick` runs the tasks that are due between input events (timers, animation frames, and the `fetch` calls and
//! navigations that they start), and the window sleeps until the next one (`App::tick`). A page with no queued task wakes for nothing.
//!
//! Gaps: a file path has no session, so only a URL window is interactive; checkbox and radio boxes and `<input>` button
//! labels are not drawn (the paint crate draws controls, S4 topic 3); a textarea wraps its lines at the box width (at a space, else at a
//! letter) and scrolls by `area_top`: the caret stays in view, and the wheel scrolls a focused textarea before the page. Up, Down, Home and
//! End move by visual line (`line_move`). Gaps there: the driver (`browser_drive.rs`) maps a press with no scroll; Up and Down do not keep
//! the x across moves. A long single-line value scrolls to keep the caret in view but a
//! click is mapped with the same scroll, so a click right after a scroll can be off by a few pixels at the field edge.

use crate::eng::Eng;
use crate::browser_any::{AnyBrowser, AnyFault};
use crate::browser::{Browser, Report, Survive};
use crate::browser_dom::input_kind;
use crate::browser_session::{Session, SessionConfig, SessionStop};
use crate::browser_ui::{Frame, KeyInput, Mods, Pointer, UiOutcome};
use bare_css::cascade::Change;
use bare_css::values::Property;
use bare_html::dom::{Document, NodeId};
use bare_layout::controls::{self, Vline, offset_at, wrap, x_of};
use bare_layout::font::Metrics;
use bare_layout::fragment::{Fragment, Kind};
use bare_paint::canvas::{Canvas, IRect};
use bare_paint::glyphs::Glyphs;
use bare_paint::display::argb;
use bare_paint::display::{each_in_band, extents, ALL};
use bare_paint::{Painter, Scroll, View};
use crate::browser_scroll::{Align, Geo};
use bare_window::{App, Control, Cursor, Event};
use std::time::{Duration, Instant};

pub use crate::browser_navigation_storage::StorageState;

/// The fragments and the page bars of a frame made from nothing.
type Fresh = (Vec<Fragment>, (bool, bool));

/// The render of a page, for `diagnose` (`Page::render_state`).
pub enum RenderState {
    Ok,
    NoFrame,
    WaitingSheet(Duration),
    Failed(String),
}

/// Where the page comes from. A session reloads on a link click; a bare browser (tests) does not.
pub enum Source {
    Session(Box<Session>),
    Browser(Box<AnyBrowser>),
}

/// The ticks of a page with a playing video: about 120 per second, so a frame shows within 8 ms of its time.
const VIDEO_TICK: Duration = Duration::from_millis(8);
/// The ticks of a page with a running animation.
const MOTION_TICK: Duration = Duration::from_millis(16);

impl Source {
    pub(crate) fn browser(&mut self) -> Option<&mut AnyBrowser> {
        match self {
            Source::Session(s) => s.browser(),
            Source::Browser(b) => Some(b),
        }
    }
}

/// What a window event did.
#[derive(Debug, Default, Clone, Copy)]
pub struct Handled {
    pub redraw: bool,
    pub cursor: Option<Cursor>,
}

/// Something that the live page waits for (`Page::pending`): a request, or work that is not one (then `method` and `url` are empty).
pub struct Waiting {
    /// `fetch`, `xhr`, `stream`, `script`, `stylesheet`, `preload` or `image`; or `inline script`, `navigation task` or `parser`.
    pub kind: &'static str,
    pub method: &'static str,
    pub url: String,
    pub age: Duration,
    /// It keeps `Page::idle` from being `Ok`.
    pub holds: bool,
    /// Empty while it is on the network. `not sent`: a queued request waits for the next network turn of the page thread to start.
    /// `reply in`: the reply waits for its turn. Both mean that the page thread is busy, or that a request before it is not done.
    pub state: &'static str,
}

/// The step budget of one task of a live page (`EvalLimits::default()` gives 100M).
const LIVE_TASK_STEPS: u64 = 500_000_000;

/// What the driver's `settle` remembers about the document `doc`, so that a wait is paid once: a request that had its wait, and a timer
/// loop that had its wait. `acts` counts the driver's actions on the page.
#[derive(Clone, Copy, Debug, Default)]
pub struct Patience {
    pub doc: usize,
    pub acts: u64,
    /// The start of the last settle that waited out its limit for requests: a request queued before it had its wait. The settle after it
    /// still waits for a request that is younger than 5 s.
    pub fetches: Option<Instant>,
    /// The state (`acts`, timers, ports) at the end of the last settle that waited out its limit for timers.
    pub looped: Option<(u64, usize, usize)>,
    /// The DOM changes that a frame of the page's animation loop makes, from a settle that waited out its limit for the loop, and the
    /// `acts` of the last settle that the loop did not hold.
    pub frames: Option<(u64, u64)>,
    pub moving: Option<Moving>,
}

/// A document that loads nothing and that its scripts keep changing: since when with no action and no still time of `STILL`.
#[derive(Clone, Copy, Debug)]
pub struct Moving {
    /// The document and the `acts` that it is for, and the revisions of the last change.
    of: (usize, u64),
    rev: (u64, u64),
    since: Instant,
    last: Instant,
}

/// A document with no change for this long does not move.
const STILL: Duration = Duration::from_millis(150);

pub struct Page {
    pub(crate) source: Source,
    pub(crate) frame: Option<Frame>,
    painter: Painter,
    /// The size of the window in CSS pixels, or the viewport of a headless page.
    size: (u32, u32),
    /// A window page: the device pixels for each CSS pixel, and the size of the window buffer in device pixels.
    scale: f32,
    dev: (u32, u32),
    /// The pixels of a headless page (`paint`), made at its first paint. A window page draws into the buffer of the window
    /// (`App::frame`) and keeps none: this stays empty unless a capture or `check_frames` asks for one.
    pub(crate) canvas: Canvas<'static>,
    /// Does the page draw into a window (`App::frame` ran)?
    pub(crate) windowed: bool,
    pointer: Pointer,
    /// Is the pointer in the window, and did the boxes move under it since it last moved?
    inside: bool,
    moved: bool,
    /// The document and the render key that `frame` was made for, and whether the page may have changed since.
    pub(crate) key: (usize, [u64; 8]),
    pub(crate) stale: bool,
    /// The key at which the last render stopped for a style sheet that is not supplied yet: no frame, and no new try until the key moves
    /// (a supplied sheet, a changed document or window). A try with the same inputs gives the same answer.
    waiting_sheet: Option<(usize, [u64; 8])>,
    /// When `waiting_sheet` was set, and when the last layout was made (`render_state`, `layout_age`): for `diagnose`.
    waiting_since: Option<Instant>,
    laid_at: Option<Instant>,
    /// The renders (cascade and layout) of the page so far, and the cascades that kept the layout. `kept`: the renders that
    /// styled and laid out only what changed (`Browser::refresh`); they are in `renders` too.
    pub renders: u64,
    pub restyles: u64,
    pub kept: u64,
    /// Is the display list of `frame` built, with the control state of now? A scroll draws it again with other offsets and builds nothing.
    built: bool,
    /// Is the display list made from the layout of `frame`? Then a change of the control state only builds it again when the
    /// state that it shows changed.
    listed: bool,
    /// The `<input>`, `<textarea>` and `<select>` boxes in `band`, with their fragments, found when the list is made.
    controls: Vec<(NodeId, u32)>,
    /// The part of the page (page pixels) that the display list holds: the window and one window size around it. A scroll that
    /// leaves it builds the list again.
    band: IRect,
    /// The `extents` of the fragments of `frame`, made when a band list or a hit test first needs them after a layout (then `ext.0`).
    ext: (bool, Vec<[f32; 4]>),
    /// Moves each time `frame` may have changed. The last hit test (the point, `epoch`, the offsets and the element) is kept for it.
    pub(crate) epoch: u64,
    last_hit: Option<(f64, f64, u64, Scroll, Option<NodeId>)>,
    /// Check each frame against a frame made from nothing (`check_frame`), and stop at the first difference. Set by
    /// `BARE_CHECK_FRAMES=1` and by the tests.
    pub check_frames: bool,
    /// Below this many fragments (default 4096), the display list holds the whole page, not a band around the window: the list is
    /// cheap, and a scroll never builds it again. The tests set 0, so that each page tests the band.
    pub whole: usize,
    /// The text fields of `frame` in `band`, with their fragments, found when its display list was built.
    inputs: Vec<(NodeId, u32)>,
    /// What the last frame of the window drew from (`Page::changed` compares it with the page now), and the display lists made so far.
    /// `None`: nothing was drawn, or what was drawn has no key (no frame yet, a next document on its way).
    shown: Option<Shown>,
    lists: u64,
    /// For each textarea that scrolled: how far down it is, and the caret that it kept in view last (`u32::MAX`: none yet).
    area_top: std::collections::HashMap<NodeId, (f32, u32)>,
    /// Listener errors and render errors, kept for tests. The first of each also goes to stderr, unless `quiet`.
    pub errors: Vec<String>,
    /// Print nothing (a test driver: it reports the errors itself, through its redacting filter).
    pub quiet: bool,
    /// A driver action may target an element with `aria-disabled="true"` (`force`); a disabled control is still refused.
    pub force_aria: bool,
    /// What the driver's `settle` remembers between two calls.
    pub patience: Patience,
    /// Nobody waits for the page now (`Page::rest`).
    rest: bool,
    /// The hook of `wake_on_done`: a wake tells the loop that a job ended.
    woken: Option<bare_net::parallel::EndHook>,
    /// `bare_net::parallel::ends` when the last `tick` began: a wait after the tick ends at once if a job ended since.
    seen: u64,
    /// A window shows the page: a running animation makes a frame every `MOTION_TICK`. Else a frame shows the animations when one is asked for.
    pub(crate) moving: bool,
    /// Saves the cookies and `localStorage` of the session to a profile (`open_in_with`): in `tick`, and when the page drops.
    pub(crate) saver: Option<crate::profile::Saver>,
    pub(crate) started: Instant,
    pub first_frame: Option<Duration>,
    /// The rounds of the window loop that hosts this page for a driver (`control::Remote`), since a job last took them.
    pub ticks: crate::control::Ticks,
    /// The pictures of the document (`images.rs`).
    pub(crate) images: crate::images::Images,
    /// The font faces of the document (`fonts.rs`).
    pub(crate) fonts: crate::fonts::Fonts,
    /// A page that wraps a child page of another page (`in_frame`): the number of its document, and its frame path (`f1>f0`). A top page: `(0, "")`.
    pub(crate) kid: (usize, String),
    /// The frames of the child pages that a driver looked at last (`in_frame`).
    pub(crate) views: Vec<crate::page_frame::View>,
}

fn mods(m: bare_window::Mods) -> Mods {
    Mods { shift: m.shift, ctrl: m.ctrl, alt: m.alt, meta: m.meta }
}

/// Everything that a frame of the window is drawn from. `paint_at` reads the display list, the offsets, the size and scale, and the
/// state of each text field; the display list is made from the frame (`epoch`) and from the pictures and controls (`lists`). Two
/// frames with an equal `Shown` have the same pixels.
#[derive(Clone, PartialEq)]
struct Shown {
    doc: usize,
    epoch: u64,
    lists: u64,
    scroll: Scroll,
    dev: (u32, u32),
    scale: f32,
    /// For each text field in the band: its node, its value, its selection when it has the focus, and where a textarea is scrolled.
    fields: Vec<(NodeId, String, Option<(u32, u32, &'static str)>, Option<(f32, u32)>)>,
}

/// The geometry of the text of one field.
impl Field {
    /// The field at `s` device pixels for each CSS pixel.
    fn scaled(&self, s: f32) -> Field {
        let c = self.clip;
        let px = |v: i32| (v as f32 * s).round() as i32;
        let m = Metrics { size: self.m.size * s, ascent: self.m.ascent * s, descent: self.m.descent * s, ..self.m };
        Field { x: self.x * s, baseline: px(self.baseline), clip: IRect { x0: px(c.x0), y0: px(c.y0), x1: px(c.x1), y1: px(c.y1) }, m, scroll: self.scroll * s, w: self.w * s, h: self.h * s, rest: self.rest * s, line: self.line * s, lead: self.lead * s, text: self.text.clone(), ..*self }
    }
}

#[derive(Clone)]
struct Field {
    /// The left of the content box.
    x: f32,
    baseline: i32,
    clip: IRect,
    m: Metrics,
    color: u32,
    /// `caret-color`.
    caret: u32,
    /// What is drawn: the value, or bullets for a password.
    text: String,
    scroll: f32,
    /// A textarea: the lines of `text` are wrapped at `w` and drawn one under the other from the top of the box, scrolled by `top`.
    area: bool,
    /// The size of the content box (a textarea: without the scrollbar that layout reserves).
    w: f32,
    h: f32,
    /// A textarea: what `baseline` lost when it was cut to a whole pixel, the height of a line, and the room in it above the letters.
    rest: f32,
    line: f32,
    lead: f32,
}

impl Field {
    /// The top of the first line of a textarea.
    fn top(&self) -> f32 {
        self.baseline as f32 + self.rest - self.m.ascent - self.lead
    }
}

/// How far a textarea is scrolled, after its caret may have moved: from the scroll `top` and the caret `seen` last, the new pair. The caret
/// `end` comes into view if it is not the one seen last, and the scroll stays inside the text.
fn reveal(f: &Field, end: Option<u32>, (mut top, seen): (f32, u32)) -> (f32, u32) {
    let (lines, lh) = (wrap(&f.text, f.w, &f.m), f.line);
    if let Some(e) = end.filter(|&e| e != seen) {
        let i = line_of(&lines, e) as f32;
        if i * lh < top {
            top = i * lh;
        } else if (i + 1.0) * lh > top + f.h {
            top = (i + 1.0) * lh - f.h;
        }
    }
    (top.ceil().clamp(0.0, (lines.len() as f32 * lh - f.h).max(0.0).ceil()), end.unwrap_or(seen))
}

/// The line that holds the boundary `at`: a boundary where a line wraps belongs to the line after it.
fn line_of(lines: &[Vline], at: u32) -> usize {
    lines.iter().position(|l| at < l.end || (at == l.end && l.last)).unwrap_or(lines.len() - 1)
}

/// The box of `n` in `f`, if it has one.
fn box_of(f: &Frame, n: NodeId) -> Option<&Fragment> {
    f.layout.fragments.iter().find(|g| g.node == n && g.kind == Kind::Box)
}

/// The text field geometry of `n`, an `<input>` or a `<textarea>` with the box `frag`.
fn field(f: &Frame, doc: &Document, n: NodeId, frag: &Fragment, text: &str, focus_end: Option<u32>, top: f32) -> Option<Field> {
    let style = f.styles.style(n)?;
    let px = |p| style.px(p).max(0.0);
    let m = Metrics::of(style);
    let x = frag.rect.x + px(Property::BorderLeftWidth) + px(Property::PaddingLeft);
    let w = (frag.rect.w - px(Property::BorderLeftWidth) - px(Property::BorderRightWidth) - px(Property::PaddingLeft) - px(Property::PaddingRight)).max(0.0);
    let y0 = frag.rect.y + px(Property::BorderTopWidth) + px(Property::PaddingTop);
    let h = (frag.rect.h - px(Property::BorderTopWidth) - px(Property::BorderBottomWidth) - px(Property::PaddingTop) - px(Property::PaddingBottom)).max(0.0);
    let area = doc.is_html(n, "textarea");
    let line = m.line_height(style);
    let lead = controls::leading(&m, line);
    // The scrollbar of a textarea takes room inside its box: the text wraps before it.
    let (w, h) = match f.areas.get(n).filter(|_| area) {
        Some(a) => (w - (a.pad.w - a.client().0), h - (a.pad.h - a.client().1)),
        None => (w, h),
    };
    let baseline = if area { (y0 + lead + m.ascent - top).floor() } else { (y0 + controls::field_baseline(&m, style, h)).round() };
    let rest = if area { y0 + lead + m.ascent - top - baseline } else { 0.0 };
    let baseline = baseline as i32;
    let shown = if !area && input_kind(doc, n) == "password" { "•".repeat(text.chars().count()) } else { text.to_string() };
    let scroll = focus_end.filter(|_| !area).map_or(0.0, |e| (x_of(&shown, e, &m) - w + 1.0).max(0.0));
    // The line of an `<input>` can be taller than the content box: the padding shows it too.
    let (above, below) = if area { (0.0, 0.0) } else { (px(Property::PaddingTop), px(Property::PaddingBottom)) };
    let clip = IRect { x0: x.floor() as i32, y0: (y0 - above).floor() as i32, x1: (x + w).ceil() as i32, y1: (y0 + h + below).ceil() as i32 };
    Some(Field { x, baseline, clip, m, color: argb(style.color(Property::TextColor)), caret: bare_paint::display::caret_color(style), text: shown, scroll, area, w, h, rest, line, lead })
}

/// Move the geometry of field `n` to where it is drawn now: the page and the scroll containers around it have offsets, and
/// those containers clip it (a fixed box does not move with the page).
fn place(f: &Frame, doc: &Document, scroll: &Scroll, n: NodeId, fld: &mut Field) {
    let fixed = |n: NodeId| f.styles.style(n).is_some_and(|s| s.get(Property::Position) == bare_css::values::Value::Keyword(bare_css::values::Keyword::Fixed));
    let (mut chain, mut pinned) = (Vec::new(), fixed(n));
    let mut cur = doc.parent(n);
    while let Some(a) = cur.filter(|_| !pinned) {
        if f.areas.get(a).is_some() {
            chain.push(a);
        }
        pinned = fixed(a);
        cur = doc.parent(a);
    }
    // From the outermost box in: each clips what is inside it, at the place that the offsets outside it leave.
    let mut off = if pinned { (0, 0) } else { (scroll.x.round() as i32, scroll.y.round() as i32) };
    let mut clip: Option<IRect> = None;
    for &a in chain.iter().rev() {
        let area = f.areas.get(a).expect("listed");
        let c = area.client();
        let r = IRect { x0: area.pad.x.floor() as i32 - off.0, y0: area.pad.y.floor() as i32 - off.1, x1: (area.pad.x + c.0).ceil() as i32 - off.0, y1: (area.pad.y + c.1).ceil() as i32 - off.1 };
        clip = Some(clip.map_or(r, |k| k.intersect(r)));
        let o = scroll.of(a);
        off = (off.0 + o.0.round() as i32, off.1 + o.1.round() as i32);
    }
    fld.x -= off.0 as f32;
    fld.baseline -= off.1;
    let moved = IRect { x0: fld.clip.x0 - off.0, y0: fld.clip.y0 - off.1, x1: fld.clip.x1 - off.0, y1: fld.clip.y1 - off.1 };
    fld.clip = clip.map_or(moved, |k| moved.intersect(k));
}

/// The caret offset for a press at (`x`, `y`) in text field `n`, on the layout `fr`. `top`: how far a textarea is scrolled.
pub(crate) fn caret_in<E: Eng>(b: &mut Browser<E>, fr: &Frame, n: NodeId, x: f64, y: f64, top: f32) -> Option<u32> {
    let value = b.input_value(n)?;
    let focus_end = b.input_selection(n).map(|s| s.1);
    let doc = b.document();
    let doc = doc.borrow();
    let mut f = field(fr, &doc, n, box_of(fr, n)?, &value, focus_end, top)?;
    place(fr, &doc, &b.scroll(), n, &mut f);
    if f.area {
        // The visual line under the pointer (the last one for a point below the text), then the offset inside it.
        let lines = wrap(&f.text, f.w, &f.m);
        let line = ((y as f32 - f.top()) / f.line).floor().max(0.0) as usize;
        return Some(lines[line.min(lines.len() - 1)].stop(&f.text, x as f32 - f.x, &f.m));
    }
    Some(offset_at(&f.text, x as f32 - f.x + f.scroll, &f.m))
}

/// The window point of the boundary `at` of the text of field `n`, on the layout `fr`: the inverse of `caret_in`.
pub(crate) fn point_in<E: Eng>(b: &mut Browser<E>, fr: &Frame, n: NodeId, at: u32, top: f32) -> Option<(f64, f64)> {
    let value = b.input_value(n)?;
    let focus_end = b.input_selection(n).map(|s| s.1);
    let doc = b.document();
    let doc = doc.borrow();
    let mut f = field(fr, &doc, n, box_of(fr, n)?, &value, focus_end, top)?;
    place(fr, &doc, &b.scroll(), n, &mut f);
    if f.area {
        let lines = wrap(&f.text, f.w, &f.m);
        let i = line_of(&lines, at);
        let l = &lines[i];
        return Some(((f.x + x_of(&f.text[l.from..l.to], at.saturating_sub(l.start), &f.m)) as f64, (f.top() + (i as f32 + 0.5) * f.line) as f64));
    }
    Some(((f.x - f.scroll + x_of(&f.text, at, &f.m)) as f64, (f.baseline as f32 - f.m.ascent + f.m.normal_line_height() / 2.0) as f64))
}

/// The caret offset that `key` (Up, Down, Home or End) gives in textarea `n`, from the visual lines, on the layout `fr`. Up and Down keep
/// the x of the caret; on the first line Up goes to the start of the value, and on the last Down goes to its end. `None`: not a textarea.
pub(crate) fn line_move<E: Eng>(b: &mut Browser<E>, fr: &Frame, n: NodeId, key: &str) -> Option<u32> {
    let value = b.input_value(n)?;
    let sel = b.input_selection(n)?;
    let doc = b.document();
    let doc = doc.borrow();
    let f = field(fr, &doc, n, box_of(fr, n)?, &value, None, 0.0).filter(|f| f.area)?;
    let lines = wrap(&f.text, f.w, &f.m);
    let at = if sel.2 == "backward" { sel.0 } else { sel.1 };
    let i = line_of(&lines, at);
    let l = &lines[i];
    let x = || x_of(&f.text[l.from..l.to], at.saturating_sub(l.start), &f.m);
    Some(match key {
        "Home" => l.start,
        "End" => l.last_stop(&f.text),
        "ArrowUp" if i == 0 => 0,
        "ArrowUp" => lines[i - 1].stop(&f.text, x(), &f.m),
        _ if i + 1 == lines.len() => l.end,
        _ => lines[i + 1].stop(&f.text, x(), &f.m),
    })
}

/// How far textarea `n` can scroll, on the layout `fr`: the height of its visual lines less the height of its box.
pub(crate) fn area_max<E: Eng>(b: &mut Browser<E>, fr: &Frame, n: NodeId) -> Option<f32> {
    let value = b.input_value(n)?;
    let doc = b.document();
    let doc = doc.borrow();
    let f = field(fr, &doc, n, box_of(fr, n)?, &value, None, 0.0).filter(|f| f.area)?;
    Some((wrap(&f.text, f.w, &f.m).len() as f32 * f.line - f.h).max(0.0).ceil())
}

impl Page {
    pub fn new(source: Source, viewport: (u32, u32)) -> Page {
        Page::with_canvas(source, (viewport.0.max(1), viewport.1.max(1)), Canvas::new(0, 0))
    }

    fn with_canvas(source: Source, size: (u32, u32), canvas: Canvas<'static>) -> Page {
        Page {
            source,
            frame: None,
            painter: Painter::new(),
            size,
            scale: 1.0,
            dev: size,
            canvas,
            windowed: false,
            pointer: Pointer::default(),
            inside: false,
            moved: false,
            key: (0, [0; 8]),
            stale: false,
            waiting_sheet: None,
            waiting_since: None,
            laid_at: None,
            renders: 0,
            restyles: 0,
            kept: 0,
            built: false,
            listed: false,
            controls: Vec::new(),
            band: IRect { x0: 0, y0: 0, x1: 0, y1: 0 },
            ext: (false, Vec::new()),
            epoch: 0,
            patience: Patience::default(),
            rest: false,
            last_hit: None,
            check_frames: std::env::var_os("BARE_CHECK_FRAMES").is_some_and(|v| v == "1"),
            whole: 4096,
            inputs: Vec::new(),
            shown: None,
            lists: 0,
            area_top: Default::default(),
            errors: Vec::new(),
            quiet: false,
            force_aria: false,
            woken: None,
            seen: bare_net::parallel::ends(),
            moving: false,
            saver: None,
            started: bare_net::vclock::instant(),
            first_frame: None,
            ticks: Default::default(),
            images: Default::default(),
            fonts: Default::default(),
            kid: (0, String::new()),
            views: Vec::new(),
        }
    }

    /// Load `url` in a live session. It returns at once with no document: the ticks download it, parse it and run its scripts
    /// (`wait_load` runs them until `load`). Run it on a thread with a big stack: the VM recurses.
    pub fn open(url: &str, viewport: (u32, u32)) -> Result<Page, String> {
        Page::open_with(url, viewport, None)
    }

    /// `open` with the storage of an earlier session (`None`: empty storage, a new profile).
    pub fn open_with(url: &str, viewport: (u32, u32), storage: Option<crate::browser_navigation::WebStorage>) -> Result<Page, String> {
        let mut cfg = SessionConfig::new(url);
        cfg.storage = storage;
        Page::open_cfg(cfg, viewport)
    }

    /// `open` in a new session with empty storage that shares the connections and the HTTP cache of `net`, as a new tab of one browser
    /// does. A driver that opens many pages pays no new TLS handshake and no new download of the immutable scripts of an app.
    pub fn open_in(url: &str, viewport: (u32, u32), net: &bare_net::http::Client) -> Result<Page, String> {
        Page::open_in_with(url, viewport, net, None, None, None, None)
    }

    /// `open_in` that starts from a saved state (`None`: empty storage). The state is plain data, so it can go to a window thread.
    /// `profile`: save the cookies and `localStorage` there (`Saver`): at most once a second (`tick`), and when the page drops or
    /// opens another URL. `state` must be what the profile holds (`Profile::load`) or a state that replaces it: the page writes only
    /// what changes after the import.
    /// `emulation`: what the first document pretends to be, also on the wire (`set_emulation`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_in_with(url: &str, viewport: (u32, u32), net: &bare_net::http::Client, state: Option<&StorageState>, downloads: Option<crate::Downloads>, profile: Option<crate::profile::Profile>, emulation: Option<crate::emulation::Emulation>) -> Result<Page, String> {
        let (cfg, saver) = Page::config_in(url, net, state, downloads, profile, emulation)?;
        let mut page = Page::open_cfg(cfg, viewport)?;
        page.saver = saver;
        Ok(page)
    }

    /// Show an error page when a load fails (the window). Without it, `load_error` gives the cause.
    pub(crate) fn show_load_errors(&mut self) {
        if let Source::Session(s) = &mut self.source {
            s.show_load_errors();
        }
    }

    /// Give the first loaded document a candidate opener, before any script runs.
    pub fn set_popup_opener(&mut self, opener: crate::agent::PopupOpener) {
        if let Source::Session(s) = &mut self.source {
            s.popup_opener = Some(opener);
        }
    }

    /// Pretend to be a device (`emulation.rs`): the live document changes at once, and each document of this page later starts with
    /// it (`None`: the real browser). Call it right after `open`, before the first tick, to cover the first document. Gives the number of
    /// `change` events that fired. A page that holds no session cannot.
    pub fn set_emulation(&mut self, e: Option<crate::emulation::Emulation>) -> Result<usize, String> {
        match &mut self.source {
            Source::Session(s) => s.set_emulation(e),
            Source::Browser(_) => Err("this page has no session".into()),
        }
    }

    /// Change the size of the page, as a resize of its window does: the media lists fire `change`, and the next frame lays out again.
    pub fn set_size(&mut self, width: u32, height: u32) {
        App::resize(self, width, height);
    }

    fn config_in(url: &str, net: &bare_net::http::Client, state: Option<&StorageState>, downloads: Option<crate::Downloads>, profile: Option<crate::profile::Profile>, emulation: Option<crate::emulation::Emulation>) -> Result<(SessionConfig, Option<crate::profile::Saver>), String> {
        let mut cfg = SessionConfig::new(url);
        cfg.downloads = downloads;
        cfg.emulation = emulation.map(std::sync::Arc::new);
        let mut saver = None;
        // A tab that a page opened holds the profile of its opener, so it keeps it open and saves its changes.
        let profile = profile.or_else(|| state.and_then(|st| st.shared.as_ref()).and_then(|sh| sh.profile().cloned()));
        if state.is_some() || profile.is_some() {
            // A profile gives the live store that all its sessions share: the page never copies the files over it. A state that the caller
            // gives (a saved login) is added to that store.
            let store = match (state.is_some_and(|st| st.shared.is_some()), &profile) {
                (false, Some(p)) => p.storage()?,
                _ => crate::browser_navigation::WebStorage::for_state(state),
            };
            if let Some(st) = state {
                store.import(st).map_err(|e| format!("session state: {e:?}"))?;
            }
            // The saver starts here, before the first request: a reply can set a cookie on a network thread at any time after.
            saver = profile.map(|p| crate::profile::Saver::new(p, store.clone()));
            cfg.storage = Some(store);
        }
        let net = net.fork();
        cfg.client = Box::new(move || net.fork());
        Ok((cfg, saver))
    }

    /// The page ends and this thread opens `url`: keep the compiled scripts when it is a page of the same site.
    pub fn keep_codes(&self, url: &str) {
        if let Source::Session(s) = &self.source {
            s.keep_codes(url);
        }
    }

    /// `open_in` in this window, as the `open` of a driver: the old document ends first, and the call returns at once. The window (or the
    /// canvas of a headless page) keeps the pixels of the old page until the first frame of the new one. If the new session
    /// cannot start, no document is left.
    pub fn reopen_in(&mut self, url: &str, net: &bare_net::http::Client) -> Result<(), String> {
        self.reopen_in_with(url, net, None, None, None, None)
    }

    /// `reopen_in` that starts from a saved state (`None`: empty storage).
    #[allow(clippy::too_many_arguments)]
    pub fn reopen_in_with(&mut self, url: &str, net: &bare_net::http::Client, state: Option<&StorageState>, downloads: Option<crate::Downloads>, profile: Option<crate::profile::Profile>, emulation: Option<crate::emulation::Emulation>) -> Result<(), String> {
        let (cfg, saver) = Page::config_in(url, net, state, downloads, profile, emulation)?;
        self.release_frame();
        self.keep_codes(url);
        if let Source::Session(s) = &mut self.source {
            s.end_document();
        }
        let s = Page::live_session(cfg, self.viewport())?;
        let canvas = std::mem::replace(&mut self.canvas, Canvas::new(0, 0));
        let (ticks, woken, quiet, windowed, scale, dev) = (self.ticks, self.woken.take(), self.quiet, self.windowed, self.scale, self.dev);
        *self = Page::with_canvas(Source::Session(Box::new(s)), self.size, canvas);
        (self.ticks, self.woken, self.quiet, self.windowed, self.dev) = (ticks, woken, quiet, windowed, dev);
        App::scale(self, scale);
        self.saver = saver;
        Ok(())
    }

    /// `open_in` for a new page of a window that has many: it shares the `localStorage`, the cookies, the `indexedDB` stores and the
    /// permissions of `store`, and has its own `sessionStorage` (`WebStorage::new_session`). It saves nothing: the `Shell` owns the saver.
    pub(crate) fn open_shared(url: &str, viewport: (u32, u32), net: &bare_net::http::Client, store: &crate::browser_navigation::WebStorage) -> Result<Page, String> {
        let mut cfg = SessionConfig::new(url);
        cfg.storage = Some(store.new_session());
        let net = net.fork();
        cfg.client = Box::new(move || net.fork());
        Page::open_cfg(cfg, viewport)
    }

    /// Moves when the document, its tree or its text changed: a shell reads the title again only then (`title` walks the tree).
    pub(crate) fn doc_key(&mut self) -> (usize, u64, u64) {
        let id = self.doc_id();
        self.browser().map_or((id, 0, 0), |b| {
            let d = b.document();
            let d = d.borrow();
            (id, d.revision(), d.text_revision())
        })
    }

    /// `document.title` read from the tree: the text of the first `title` element, white space collapsed. Empty with no document or no title.
    pub fn title(&mut self) -> String {
        let Some(b) = self.browser() else { return String::new() };
        let doc = b.document();
        let doc = doc.borrow();
        let mut stack = vec![doc.root()];
        while let Some(n) = stack.pop() {
            if doc.is_html(n, "title") {
                let text: String = doc.children(n).filter_map(|c| if let bare_html::dom::NodeData::Text(sp) = *doc.data(c) { Some(doc.text(sp)) } else { None }).collect();
                return text.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            stack.extend(doc.children(n).collect::<Vec<_>>().into_iter().rev());
        }
        String::new()
    }

    pub(crate) fn open_cfg(cfg: SessionConfig, viewport: (u32, u32)) -> Result<Page, String> {
        Ok(Page::new(Source::Session(Box::new(Page::live_session(cfg, viewport)?)), viewport))
    }

    fn live_session(mut cfg: SessionConfig, viewport: (u32, u32)) -> Result<Session, String> {
        let url = cfg.url.clone();
        // The download starts on a worker, so a URL that no load can use fails here, at once, and not later in a tick.
        if crate::browser_doc_url::doc_url(&url).is_err() {
            return Err(format!("{url}: {}", crate::browser_doc_url::NOT_SUPPORTED));
        }
        cfg.viewport = Some((viewport.0 as f32, viewport.1 as f32));
        // A large app runs its first render in one task (Gmail needs more than 100M steps). Chrome has no step limit for a task;
        // the driver's wall-clock limits still apply.
        cfg.eval.max_steps = LIVE_TASK_STEPS;
        // A window runs for hours, not for one load: an input event adds a little time and a few tasks each.
        cfg.limits.max_time = Duration::from_secs(7 * 24 * 3600);
        cfg.limits.max_documents = usize::MAX;
        cfg.limits.max_tasks = usize::MAX;
        cfg.limits.max_rounds = usize::MAX;
        // The budgets of one page count over the whole life of the page (`resume_page`). A live page runs between calls, so they too
        // must not end it.
        cfg.page.max_time = cfg.limits.max_time;
        cfg.page.max_tasks = usize::MAX;
        cfg.page.max_rounds = usize::MAX;
        // Wait for no timer that is not due: the window cannot sleep inside an event.
        cfg.page.quiet = Duration::ZERO;
        // An input event or a tick is one turn of the event loop: it waits for no reply and no next document.
        cfg.live = true;
        let mut s = Session::new(cfg);
        if let SessionStop::LoadFailed(why) = s.run().stop {
            return Err(format!("{url}: {why}"));
        }
        Ok(s)
    }

    /// Run the ticks until the document is in and has fired `load`, as the old blocking `open` did. `Err`: the load failed, the page
    /// stopped, or `limit` passed.
    pub fn wait_load(&mut self, limit: Duration) -> Result<(), String> {
        let end = bare_net::vclock::instant() + limit;
        loop {
            match self.load_step(end) {
                Ok(done) => return done,
                Err(Some(next)) => self.nap(Some(next), Duration::ZERO, Duration::MAX),
                Err(None) => {}
            }
        }
    }

    /// One turn of `wait_load` that does not sleep. `Ok`: the wait is over, with its result. `Err(Some(t))`: nothing is due before `t`.
    /// `Err(None)`: a task ran, so call again at once. A caller that has other work (`Closing`) sleeps for itself.
    pub fn load_step(&mut self, end: Instant) -> Result<Result<(), String>, Option<Instant>> {
        let loaded = match &mut self.source {
            Source::Session(s) => s.loading().is_none() && s.browser().is_some_and(|b| b.loaded()),
            Source::Browser(_) => true,
        };
        if loaded {
            return Ok(Ok(()));
        }
        let (ran, next) = self.tick();
        if ran {
            // A page that always has work (a due timer, a turn that waits for a script) must still end at the limit.
            return if bare_net::vclock::instant() >= end { Ok(Err("the time limit passed before load".into())) } else { Err(None) };
        }
        match next.filter(|&n| n < end) {
            Some(next) => Err(Some(next)),
            None => Ok(Err(if bare_net::vclock::instant() < end && next.is_none() { self.no_document() } else { "the time limit passed before load".into() })),
        }
    }

    /// `wait_load` for a call of an agent. A document gets `limit` of waiting in all, counted from the time it came in, and not `limit` for each
    /// call: a frame that never answers holds `load` for good, and each call waited the whole `limit` again. A document on its way gets all of `limit`.
    pub fn wait_load_call(&mut self, limit: Duration) -> Result<(), String> {
        let age = match &self.source {
            Source::Session(s) if s.loading().is_none() => s.document_age().unwrap_or_default(),
            _ => Duration::ZERO,
        };
        self.wait_load(limit.saturating_sub(age))
    }

    /// Is a document on its way, or in but not shown yet? A live session loads it in the ticks after `open` and `navigate`.
    pub fn loading(&self) -> bool {
        matches!(&self.source, Source::Session(s) if s.loading().is_some())
    }

    /// Live: is the document in and `load` run, with no request, script or task waiting? `Err`: the number of requests that wait (0 while the
    /// document itself is on its way). Timers that are not due, and open event streams, do not count.
    pub fn idle(&mut self) -> Result<(), usize> {
        if self.loading() {
            return Err(0);
        }
        let Some(b) = self.browser() else { return Err(0) };
        let pending = b.pending_fetches();
        if pending == 0 && b.loaded() && b.live_work_of(false).is_none() { Ok(()) } else { Err(pending) }
    }

    /// What the live page waits for: the requests on their way and the work that holds it (`Waiting`). Those that hold it come first,
    /// then the oldest first. It walks the queues only when called: a driver calls it when a wait ends, not at each look.
    pub fn pending(&mut self) -> Vec<Waiting> {
        let mut out = Vec::new();
        // The document itself, while it is on its way: a page that is slow to answer holds the step before any script runs.
        if let Source::Session(s) = &self.source
            && let Some((url, method, age, done)) = s.document_waiting()
        {
            out.push(Waiting { kind: "document", method, url: url.to_string(), age, holds: true, state: if done { "reply in" } else { "" } });
        }
        if let Some(b) = self.browser() {
            b.waiting_requests(&mut out);
            b.waiting_loads(&mut out);
        }
        self.images.waiting(&mut out);
        self.fonts.waiting(&mut out);
        // `sort_by` takes a compare function, like `arr.sort((a, b) => ...)` in JavaScript; `then` breaks ties.
        out.sort_by(|a, b| b.holds.cmp(&a.holds).then(b.age.cmp(&a.age)));
        out
    }

    /// The HTTP status of the last document of a live session (0: none yet, or not live).
    pub fn http_status(&self) -> u16 {
        match &self.source {
            Source::Session(s) => s.status(),
            Source::Browser(_) => 0,
        }
    }

    /// Why the last document did not load, if it did not. The ticks of a live session load it after `open` and `navigate`.
    pub fn load_error(&self) -> Option<&str> {
        match &self.source {
            Source::Session(s) => match s.ended() {
                Some(SessionStop::LoadFailed(why)) => Some(why),
                _ => None,
            },
            Source::Browser(_) => None,
        }
    }

    /// Why the page stopped for good, if it did: a fatal error of the engine or the host, or a budget of the page or the
    /// session. The DOM stays and can be read, but no script, timer or input runs
    /// any more. A driver should fail a step that waits for a change with this text.
    pub fn stopped(&self) -> Option<String> {
        match &self.source {
            Source::Session(s) => match s.ended() {
                Some(SessionStop::Page(crate::Stop::Fatal(f))) => Some(format!("{f:?}")),
                Some(b @ (SessionStop::Page(crate::Stop::TaskBudget | crate::Stop::RoundBudget | crate::Stop::TimeBudget) | SessionStop::TaskBudget | SessionStop::RoundBudget | SessionStop::TimeBudget)) => Some(format!("the {b:?} ran out")),
                _ => None,
            },
            Source::Browser(_) => None,
        }
    }

    /// Why the page has no document (or no loaded one): the load failed, the document is on its way, or the page stopped.
    pub fn no_document(&self) -> String {
        match &self.source {
            Source::Session(s) => match s.ended() {
                Some(SessionStop::LoadFailed(why)) => format!("the document did not load: {why}"),
                Some(stop) => format!("the page stopped: {stop:?}"),
                None if s.loading().is_some() => "no document yet: it is loading".into(),
                None => "no document".into(),
            },
            Source::Browser(_) => "no document".into(),
        }
    }

    /// When the idle collection of this page is due (`Browser::idle_due`). A window loop wakes for it; `tick` does not count it as work.
    pub fn idle_wake(&mut self) -> Option<Instant> {
        self.browser().filter(|_| !bare_net::vclock::on()).and_then(|b| b.idle_due())
    }

    pub fn browser(&mut self) -> Option<&mut AnyBrowser> {
        self.fonts_here();
        self.source.browser()
    }

    /// A picture of a style arrived. Layout does not read it: the display list is made again from the same layout.
    pub(crate) fn relist(&mut self) {
        (self.listed, self.built, self.stale) = (false, false, true);
    }

    /// The next frame is made from nothing: the key matches no frame, so `refresh` is not tried.
    pub(crate) fn relayout(&mut self) {
        self.key = (0, [0; 8]);
    }

    /// The page changed outside the window events (a driver ran a script): the next frame checks the render key.
    pub fn touched(&mut self) {
        self.stale = true;
    }

    /// The pixels of a frame made from nothing (a new cascade, layout, display list and glyph cache), and its fragments and page
    /// bars. The kept frame, and the changes that the document logged for it, stay as they were.
    pub(crate) fn paint_fresh(&mut self) -> (Vec<u32>, Option<Fresh>) {
        let frame = self.frame.take();
        let painter = std::mem::replace(&mut self.painter, Painter::new());
        let (key, stale, built, listed, renders, inputs, controls, inside, band, ext, moved, (shown, lists, epoch)) =
            (self.key, self.stale, self.built, self.listed, self.renders, self.inputs.clone(), self.controls.clone(), self.inside, self.band, std::mem::take(&mut self.ext), self.moved, (self.shown.take(), self.lists, self.epoch));
        let damage = self.browser().map(|b| b.document().borrow().peek_damage());
        self.inside = false;
        let check = std::mem::replace(&mut self.check_frames, false);
        let px = self.paint().to_vec();
        let fresh = self.frame.take().map(|f| (f.layout.fragments, f.bars));
        if let (Some(d), Some(b)) = (damage, self.browser()) {
            b.document().borrow_mut().restore_damage(d);
        }
        (self.frame, self.painter, self.key, self.stale, self.built, self.listed, self.renders, self.inputs, self.controls, self.inside, self.band, self.ext, self.check_frames, self.moved, self.shown, self.lists, self.epoch) =
            (frame, painter, key, stale, built, listed, renders, inputs, controls, inside, band, ext, check, moved, shown, lists, epoch);
        (px, fresh)
    }

    /// Compare the frame of the window with a frame made from nothing: the pixels, the fragments and the page bars. The first
    /// difference, if any.
    pub fn check_frame(&mut self) -> Result<(), String> {
        let px = self.canvas.pixels.to_vec();
        self.check_pixels(&px)
    }

    /// `check_frame` for the pixels `px` of the frame.
    fn check_pixels(&mut self, px: &[u32]) -> Result<(), String> {
        let kept = self.frame.as_ref().map(|f| (f.layout.fragments.clone(), f.bars));
        let (fresh_px, fresh) = self.paint_fresh();
        if let Some(i) = px.iter().zip(&fresh_px).position(|(a, b)| a != b) {
            let n = px.iter().zip(&fresh_px).filter(|(a, b)| a != b).count();
            return Err(format!("{n} pixels differ from a frame made from nothing, the first at {},{}", i % self.size.0 as usize, i / self.size.0 as usize));
        }
        match (kept, fresh) {
            (Some((a, ab)), Some((b, bb))) => {
                if let Some(i) = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)) {
                    return Err(format!("fragment {i} of {} differs: {:?} and {:?} made from nothing", a.len(), a.get(i), b.get(i)));
                }
                if ab != bb {
                    return Err(format!("page bars {ab:?} and {bb:?} made from nothing"));
                }
                Ok(())
            }
            (None, None) => Ok(()),
            (a, b) => Err(format!("a frame: {}, made from nothing: {}", a.is_some(), b.is_some())),
        }
    }

    /// The size of the frame: the viewport given at the open, or the window size after a `resize`.
    pub fn viewport(&self) -> (u32, u32) {
        self.size
    }

    /// The layout of the last frame, made now if the page changed. A stale frame with the same render key keeps its layout.
    #[track_caller]
    pub fn frame_now(&mut self) -> Option<&Frame> {
        let _caller = crate::force::tag_at(std::panic::Location::caller());
        self.frame_pass();
        // The first pass styled a document that has `@font-face` rules: the set is made now, so text is laid out again with its faces (and
        // the faces that it needs are asked for).
        if self.fonts_ready_after() {
            self.frame_pass();
        }
        self.fonts_asked();
        self.frame.as_ref()
    }

    fn frame_pass(&mut self) {
        // A script changed the faces (`document.fonts.add()`): the text needs a new layout.
        self.stale |= self.fonts_moved();
        crate::force::frame(self.frame.is_none() || self.stale);
        let window = self.moving;
        if let Some(b) = self.browser() {
            // What an animation shows now is a change of the page.
            self.stale |= b.motion_step(window);
        }
        if self.frame.is_none() || self.stale {
            self.stale = false;
            self.built = false;
            // The focus fixup rule: a focused element that left the document or became inert gives the focus to the viewport (`:focus-within`).
            if let Some(b) = self.browser() {
                let _ = b.active_element();
            }
            self.fonts_ready();
            // The version of the face set is part of the key: a face that loaded changes the width of text, so all is laid out again.
            let doc = self.frame_doc();
            let key = self.browser().map(|b| (doc, b.render_key()));
            if self.frame.is_none() && key.is_some() && key == self.waiting_sheet {
                return;
            }
            if self.frame.is_none() || key != Some(self.key) {
                self.epoch += 1;
                // The same document, window and sheets: the frame is updated for what changed (`Browser::refresh`).
                let near = key.is_some_and(|k| k.0 == self.key.0 && k.1[2..4] == self.key.1[2..4]);
                let Page { source, frame, .. } = self;
                let quick = match (source.browser(), frame.as_mut()) {
                    (Some(b), Some(f)) if near => b.refresh(f),
                    _ => Ok(None),
                };
                match quick {
                    Ok(Some(Change::Same)) => self.key = key.expect("a browser"),
                    Ok(Some(Change::Paint)) => {
                        self.key = key.expect("a browser");
                        self.listed = false;
                        self.restyles += 1;
                    }
                    Ok(Some(Change::Move | Change::Layout)) => {
                        self.key = (doc, self.browser().expect("a browser").render_key());
                        (self.listed, self.ext.0, self.moved) = (false, false, true);
                        self.renders += 1;
                        self.kept += 1;
                        self.laid_at = Some(Instant::now());
                    }
                    Err(e) => {
                        self.frame = None;
                        self.render_failed(&e, key);
                    }
                    Ok(None) => self.render_all(doc, key),
                }
            }
        }
    }

    /// The document and the version of its face set.
    fn frame_doc(&mut self) -> usize {
        self.doc_id() + ((self.fonts.link.version() as usize) << 32)
    }

    /// The loop of this page sleeps until `wake` is called from another thread. Then a reply or a next document in flight does not make
    /// `tick` ask for a call every 4 ms: the worker that ends the job calls `wake` (`bare_net::parallel::on_end`). `tick` then asks
    /// for a call each second only, in case a wake was lost. Each page has its own hook, until the page drops or the next call.
    pub fn wake_on_done(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.woken = Some(bare_net::parallel::on_end(wake));
    }

    /// The page is about to close: fire its hide events (`Browser::hide`), then run it until the requests that its handlers queued
    /// are done, for at most `limit`. Chrome lets a `keepalive` request or a beacon outlive the document; bare waits for every request
    /// made in the handlers, since its queue does not keep the `keepalive` flag. A page that is stopped or still loading closes at once.
    pub fn hide(&mut self, limit: Duration) {
        let Some(wait) = self.hide_start() else { return };
        while self.hide_waits(wait, limit) {
            let (ran, next) = self.tick();
            if !ran {
                let Some(next) = next else { return };
                self.nap(Some(next), Duration::ZERO, Duration::from_millis(5));
            }
        }
    }

    /// The first half of `hide`: fire the events. Gives the time (real, page) to measure the wait from, or `None` when there is nothing to wait for.
    pub fn hide_start(&mut self) -> Option<(Instant, Instant)> {
        let t = (Instant::now(), bare_net::vclock::instant());
        self.browser().is_some_and(|b| b.hide().is_ok()).then_some(t)
    }

    /// Does `hide` still wait: a job or a request of the handlers is not done, and `limit` has not passed since `wait` (`hide_start`).
    pub fn hide_waits(&mut self, wait: (Instant, Instant), limit: Duration) -> bool {
        bare_net::vclock::since(wait.1) < limit && self.browser().is_some_and(|b| b.pending_jobs() > 0 || b.fetches_since(wait.0) > 0)
    }

    /// Wait for the page to change. The caller got `next` from `tick`: the time of the next task, or `None`. Sleep until `next` (at most `cap`), or
    /// `default` for `None`. On the benchmark clock (`bare_net::vclock`) nothing sleeps: the clock moves to that time, and that waits in real time
    /// only for the replies that are due by then. The clock always moves, so a loop that waits on a limit reaches it.
    pub fn nap(&mut self, next: Option<Instant>, default: Duration, cap: Duration) {
        if bare_net::vclock::on() {
            let now = bare_net::vclock::instant();
            let want = next.unwrap_or(now + default);
            let target = now.checked_add(cap).map_or(want, |limit| want.min(limit));
            bare_net::vclock::advance_to(bare_net::vclock::ms_of(target).max(bare_net::vclock::now() + 0.001));
        } else {
            self.pause(next.map_or(default, |t| t.saturating_duration_since(Instant::now()).min(cap)));
        }
    }

    /// Sleep for `span` in real time, or until a job ends after the last `tick` began (`bare_net::parallel::wait_end`). Gives true for an end.
    pub fn pause(&self, span: Duration) -> bool {
        let now = Instant::now();
        bare_net::parallel::wait_end(self.seen, now.checked_add(span).unwrap_or(now + Duration::from_secs(86_400)))
    }

    /// Run the tasks that are due now (timers, animation frames, and the `fetch` calls and navigations that they start), as a browser
    /// does between input events. Gives whether a task ran (the next frame checks the render key then) and when the next task is due.
    /// `None`: no task is queued, or the page stopped for good (a fatal error), so only an input event can change it.
    /// A live page (a session) runs one slice of work in a tick, and a reply or a next document that is on its way is queued work: the
    /// tick asks to be called again in 4 ms (1 s when `wake_on_done` was called).
    pub fn tick(&mut self) -> (bool, Option<Instant>) {
        // Before the look at the work: a job that ends after this point makes the wait that follows return at once.
        self.seen = bare_net::parallel::ends();
        // A picture that arrived is a change of the page: the next call (a capture waits for the pictures) sees it.
        let (arrived, finished) = self.images_step();
        self.stale |= arrived;
        // A script waits for the fonts (`document.fonts.ready`): the frame after a change asks for the next faces, and tells it that the text is laid out.
        if self.fonts.link.owes_frame() {
            self.frame_now();
        }
        // A playing video: its newest frame is a change, and the next tick comes at the frame rate.
        let (frame, playing) = self.browser().map_or((false, false), |b| b.media_frames());
        self.stale |= frame;
        let ran = self.work().0;
        if ran {
            self.settle();
            // A turn takes time on the benchmark clock, also when the loader could not go on (a download waits for a slot that a reply that is not
            // due yet would free). Without it that page would turn for ever: time moves only here, and in the waits.
            if bare_net::vclock::on() {
                bare_net::vclock::advance_by(bare_net::vclock::TASK_MS);
            }
        }
        let (now, next) = self.work();
        // An idle page with lazy pictures looks where they are. The ones near the window go on their way.
        let look = self.lazy_due(now);
        let due = look.is_some_and(|t| t <= bare_net::vclock::instant());
        let finished = finished || due && self.load_near();
        let next = if now || finished { Some(bare_net::vclock::instant()) } else { next.into_iter().chain(look.filter(|_| !due)).min() };
        // Evacuation: a page that has been idle long enough collects once. It collects at the end of a tick that ran a task too: no
        // frame is on the stack then, and a page with timers is never without a task. Work that is due does not stop it either: a page
        // with an open fetch (a long poll) always has network work. The collection is not work of the page: a wait for a quiet page
        // does not wait for it. A window loop wakes for it (`Page::idle_wake`). The idle time is wall time, so a page on the
        // benchmark clock does not wait for it.
        if let Some(b) = self.browser().filter(|_| !bare_net::vclock::on())
            && let Err(e) = b.idle_collect()
        {
            self.note(format!("idle collect: {e:?}"));
        }
        // A change of the profile that waits for its second is due work too, so an idle loop calls again.
        let due = self.saver.as_mut().and_then(|s| s.tick(bare_net::vclock::instant()));
        let next = if let (Some(n), Some(d)) = (next, due) { Some(n.min(d)) } else { next.or(due) };
        let next = if self.moving && self.browser().is_some_and(|b| b.motion_step(true)) {
            self.stale = true;
            let at = bare_net::vclock::instant() + MOTION_TICK;
            Some(next.map_or(at, |n| n.min(at)))
        } else {
            next
        };
        let next = if playing { Some(next.map_or(Instant::now() + VIDEO_TICK, |n| n.min(Instant::now() + VIDEO_TICK))) } else { next };
        self.patience.moving = self.movement();
        (ran || finished || frame, next)
    }

    /// The movement of the page after this tick (`Patience::moving`). `None`: the page loads something.
    fn movement(&mut self) -> Option<Moving> {
        if self.idle().is_err() || self.images.pending() || self.fonts.pending() {
            return None;
        }
        let (now, of, rev) = (bare_net::vclock::instant(), (self.generation(), self.patience.acts), (self.revision(), self.text_revision()));
        Some(match self.patience.moving.filter(|m| m.of == of) {
            Some(m) if m.rev == rev => m,
            Some(m) if now.duration_since(m.last) < self.still() => Moving { rev, last: now, ..m },
            _ => Moving { of, rev, since: now, last: now },
        })
    }

    /// Since when the scripts of the page change it, with no action, no load and no still time. `None`: the document is still, or it loads.
    pub fn moving_since(&self) -> Option<Instant> {
        self.patience.moving.filter(|m| bare_net::vclock::since(m.last) < self.still()).map(|m| m.since)
    }

    /// A document with no change for this long does not move. A page that rests draws a frame only each 250 ms.
    fn still(&self) -> Duration {
        if self.rest { STILL + Duration::from_millis(250) } else { STILL }
    }

    /// Nobody waits for the page (`on`), or somebody does again (`Browser::rest_frames`). A page that loads does not rest.
    pub fn rest(&mut self, on: bool) {
        let Some(b) = self.browser().filter(|b| !on || b.loaded()) else { return };
        b.rest_frames(on);
        if self.rest && !on && self.moving_since().is_some() {
            // It moves: its next frame comes now.
            self.patience.moving.iter_mut().for_each(|m| m.last = bare_net::vclock::instant());
        }
        self.rest = on;
    }

    /// Write the changes of the profile now (`open_in_with`).
    pub fn save_profile(&mut self) {
        if let Some(s) = &mut self.saver {
            s.flush();
        }
    }

    /// Can a tick do something now, and when is the next task due (or the next look at the network)?
    fn work(&mut self) -> (bool, Option<Instant>) {
        let poll = if self.woken.is_some() { Duration::from_secs(1) } else { Duration::from_millis(4) };
        let (stopped, loading) = match &self.source {
            Source::Session(s) => (s.ended().is_some(), s.loading()),
            Source::Browser(b) => (b.sched_stats().halted, None),
        };
        // The next look at the network: after `poll`, or on the benchmark clock when the first reply that is on its way is due.
        let look = || match bare_net::vclock::next_task_due() {
            Some(t) if bare_net::vclock::on() => bare_net::vclock::instant() + Duration::from_secs_f64((t - bare_net::vclock::now()).max(0.0) / 1000.0),
            _ => Instant::now() + poll,
        };
        if let Some(done) = loading {
            return (done, Some(look()));
        }
        let images = self.images.pending() || self.fonts.pending();
        let Some(b) = self.browser().filter(|_| !stopped) else { return (false, images.then(look)) };
        // A script that ran outside a task (an agent `eval`) can leave promise jobs or `import()` calls queued: they are work for now.
        if b.has_download_request() || b.pending_jobs() > 0 || b.has_dynamic_imports() {
            return (true, Some(bare_net::vclock::instant()));
        }
        let (due, now) = (b.next_scheduled_due(), b.now());
        let net = if b.live() { b.live_work() } else { (b.pending_fetches() > 0).then_some(true) };
        let at = due.map(|d| bare_net::vclock::instant() + Duration::from_secs_f64((d - now).max(0.0) / 1000.0));
        let at = if net == Some(false) || images { Some(at.map_or(look(), |a| a.min(look()))) } else { at };
        (due.is_some_and(|d| d <= now) || net == Some(true), at)
    }

    /// A new cascade, and a new layout unless only values that layout does not read changed. `refresh` could not update the frame.
    fn render_all(&mut self, mut doc: usize, key: Option<(usize, [u64; 8])>) {
        // Only the `:hover`, `:active`, focus or form state moved: the tree is the same, so a cascade whose values layout does not read keeps the layout.
        let mut user_only = self.frame.is_some() && key.is_some_and(|k| k.0 == self.key.0 && k.1[..4] == self.key.1[..4]);
        let mut styles = self.browser().map(|b| b.restyle());
        // The rules are known now, and so are their `@font-face` rules: the first layout has the set, and asks for the files that it needs.
        if matches!(styles, Some(Ok(_))) && self.fonts_ready_after() {
            styles = self.browser().map(|b| b.restyle());
            doc = self.frame_doc();
            // This frame sees the new set: it owes no other pass.
            self.fonts_moved();
            (self.stale, user_only) = (false, false);
        }
        if self.fonts.hold && self.frame.is_none() && let Some(Ok(new)) = &styles && self.fonts_first(new) {
            return;
        }
        let change = match (&styles, &self.frame) {
            (Some(Ok(new)), Some(f)) if user_only => f.styles.change(new),
            _ => Change::Layout,
        };
        match (styles, change) {
            (Some(Ok(new)), Change::Same | Change::Paint) => {
                // The new styles have the same values, or differ only in what layout does not read: the layout stays.
                let Page { source, frame, .. } = self;
                if let (Some(b), Some(f)) = (source.browser(), frame.as_mut()) {
                    b.restyle_frame(f, new);
                }
                self.key = key.expect("a browser");
                if change == Change::Paint {
                    self.listed = false;
                    self.restyles += 1;
                }
            }
            (Some(Ok(new)), _) => {
                let old = self.frame.take();
                match self.browser().map(|b| b.render_with(new, old).map(|f| (f, b.render_key()))) {
                    Some(Ok((f, k))) => {
                        self.frame = Some(f);
                        (self.listed, self.ext.0) = (false, false);
                        self.key = (doc, k);
                        self.renders += 1;
                        self.laid_at = Some(Instant::now());
                        self.moved = true;
                    }
                    Some(Err(e)) => self.render_failed(&e, key),
                    None => {}
                }
            }
            (Some(Err(e)), _) => {
                self.frame = None;
                self.render_failed(&e, key);
            }
            (None, _) => self.frame = None,
        }
    }

    /// A render stopped. A style sheet that is not supplied yet is not a failure while the session runs: the page waits for it, quietly,
    /// and the key says when to try again. It is a line of the console only if the session has ended (the sheet will never come).
    fn render_failed(&mut self, e: &AnyFault, key: Option<(usize, [u64; 8])>) {
        if e.is_missing_sheet() {
            if self.waiting_sheet != key || self.waiting_since.is_none() {
                self.waiting_since = Some(Instant::now());
            }
            self.waiting_sheet = key;
            if matches!(&self.source, Source::Session(s) if s.ended().is_none()) {
                return;
            }
        }
        self.note(format!("render: {e:?}"));
    }

    fn note(&mut self, text: String) {
        if self.errors.is_empty() && !self.quiet {
            eprintln!("bare: {text}");
        }
        self.errors.push(text);
    }

    /// The element under the window point: one hit test for each point, frame and set of offsets (a click asks three times).
    #[track_caller]
    pub(crate) fn hit(&mut self, x: f64, y: f64) -> Option<NodeId> {
        self.frame_now()?;
        let Page { source, frame, ext, epoch, last_hit, .. } = self;
        let b = source.browser()?;
        let scroll = b.scroll();
        if let Some((hx, hy, g, s, n)) = last_hit
            && (*hx, *hy, *g) == (x, y, *epoch)
            && *s == *scroll
        {
            return *n;
        }
        let doc = b.document();
        let doc = doc.borrow();
        let f = frame.as_ref()?;
        if !ext.0 {
            extents(&f.styles, &f.layout, &mut ext.1);
            ext.0 = true;
        }
        let ext = &ext.1;
        let n = bare_paint::hit::hit_test_within(&doc, &f.styles, &f.layout, &f.areas, &scroll, ext, x as f32, y as f32);
        *last_hit = Some((x, y, *epoch, scroll.clone(), n));
        n
    }

    /// After the boxes moved under a still pointer, Chrome sends a "fake mouse move": `:hover` and the boundary events follow the new
    /// layout. Once for each frame, so a listener that changes the page again cannot loop.
    #[track_caller]
    pub(crate) fn rehover(&mut self) {
        self.frame_now();
        if !(self.inside && self.moved) {
            return;
        }
        self.moved = false;
        let p = self.pointer;
        let to = self.hit(p.x, p.y);
        if let Some(r) = self.browser().map(|b| b.ui_pointer_settle(to, p)) {
            self.outcome(r);
        }
    }

    /// The caret offset for a press at `x` in text field `n`.
    fn caret_at(&mut self, n: NodeId, x: f64, y: f64) -> Option<u32> {
        self.frame_now()?;
        let top = self.area_top.get(&n).map_or(0.0, |t| t.0);
        let Page { source, frame, .. } = self;
        crate::any!(source.browser()?, b => caret_in(b, frame.as_ref()?, n, x, y, top))
    }

    /// The caret offset for Up, Down, Home or End in the focused textarea, from its visual lines. `None`: another key or element.
    fn line_target(&mut self, key: &str, m: Mods) -> Option<u32> {
        if !matches!(key, "ArrowUp" | "ArrowDown" | "Home" | "End") || m.ctrl || m.alt || m.meta {
            return None;
        }
        self.frame_now()?;
        let n = self.browser()?.active_element().ok().flatten()?;
        let Page { source, frame, .. } = self;
        crate::any!(source.browser()?, b => line_move(b, frame.as_ref()?, n, key))
    }

    /// Scroll the focused textarea under the pointer by the wheel, if it can move that way. Gives whether it did.
    fn area_wheel(&mut self, target: Option<NodeId>, dy: f32) -> bool {
        let Some(n) = target else { return false };
        if self.frame_now().is_none() || self.browser().and_then(|b| b.active_element().ok().flatten()) != Some(n) {
            return false;
        }
        let Page { source, frame, area_top, .. } = self;
        let Some(max) = source.browser().and_then(|b| crate::any!(b, b => area_max(b, frame.as_ref()?, n))) else { return false };
        let (top, seen) = area_top.get(&n).copied().unwrap_or((0.0, u32::MAX));
        let to = (top + dy).clamp(0.0, max).round();
        area_top.insert(n, (to, seen));
        to != top
    }

    /// Is there a frame, does layout wait for a style sheet (and since when), or did the last render fail (its line)? Read-only.
    pub fn render_state(&self) -> RenderState {
        if self.frame.is_some() {
            return RenderState::Ok;
        }
        if let Some(t) = self.waiting_since.filter(|_| self.waiting_sheet.is_some()) {
            return RenderState::WaitingSheet(t.elapsed());
        }
        match self.errors.iter().rev().find(|e| e.starts_with("render:")) {
            Some(e) => RenderState::Failed(e.clone()),
            None => RenderState::NoFrame,
        }
    }

    /// The time since the last layout was made, if there was one.
    pub fn layout_age(&self) -> Option<Duration> {
        self.laid_at.map(|t| t.elapsed())
    }

    /// The external style sheets that the document links and the page does not have yet (at most 16), and whether more are missing.
    pub fn missing_sheets(&mut self) -> (Vec<String>, bool) {
        match self.browser().map(|b| b.style_availability()) {
            Some(Ok(crate::browser_computed::StyleAvailability::MissingExternal { hrefs, more })) => (hrefs, more),
            _ => (Vec::new(), false),
        }
    }

    /// The open WebSockets: the URL and the age of each.
    pub fn sockets(&mut self) -> Vec<(String, Duration)> {
        let Some(b) = self.browser() else { return Vec::new() };
        let v = b.dom.fetch.sockets.borrow().iter().map(|k| (k.url.clone(), k.since.elapsed())).collect();
        v
    }

    /// What asked for each document of the session, and how many it loaded (`Session::loads`). A page without a session: none.
    pub fn loads(&self) -> (usize, Vec<&'static str>) {
        match &self.source {
            Source::Session(s) => (s.documents(), s.loads().to_vec()),
            Source::Browser(_) => (0, Vec::new()),
        }
    }

    /// Which document is the page now? A node of an old one means nothing after a navigation.
    pub(crate) fn doc_id(&mut self) -> usize {
        match &self.source {
            Source::Session(s) => s.documents(),
            Source::Browser(_) => self.kid.0,
        }
    }

    fn cursor_over(&mut self, n: Option<NodeId>) -> Cursor {
        let Some(n) = n else { return Cursor::Default };
        let Some(b) = self.browser() else { return Cursor::Default };
        let text = b.is_text_input(n);
        let doc = b.document();
        let doc = doc.borrow();
        if text {
            return Cursor::Text;
        }
        let mut cur = Some(n);
        while let Some(c) = cur {
            let button = doc.is_html(c, "button") || (doc.is_html(c, "input") && !matches!(input_kind(&doc, c), "text" | "search" | "tel" | "url" | "email" | "password" | "number" | "hidden"));
            let link = doc.is_html(c, "a") && doc.find_atom("href").is_some_and(|a| doc.attr(c, a).is_some());
            if button || link {
                return Cursor::Pointer;
            }
            cur = doc.parent(c);
        }
        Cursor::Default
    }

    /// The document is about to end. Drop the frame (styles, layout, display list) that was made for it. The pixels of the
    /// old page stay on screen (or in the canvas) until the new one has its first paint. Then the old document and the new one never share the heap.
    pub(crate) fn release_frame(&mut self) {
        self.frame = None;
        self.painter.list = Default::default();
        self.area_top.clear();
        self.views.clear();
        (self.built, self.listed, self.controls, self.inputs, self.ext, self.last_hit, self.key) = (false, false, Vec::new(), Vec::new(), (false, Vec::new()), None, (0, [0; 8]));
    }

    /// Run what a listener queued, then forget the layout. A link click ends the document: the session loads the next.
    pub(crate) fn settle(&mut self) {
        // The tasks of the page loop (timers, network, messages) run between tasks and keep no value of the host: they are not the
        // script of a driver that the quiet gate of the idle collection waits for (`Realm::evac_quiet`). A page with timers at 10 Hz
        // or more would never be quiet otherwise.
        let ran = self.browser().and_then(|b| b.last_ran());
        self.settle_tasks();
        if let (Some(ran), Some(b)) = (ran, self.browser()) {
            b.put_ran(ran);
        }
    }

    fn settle_tasks(&mut self) {
        // A next document that is in replaces the old one in this call: the frame of the old one goes first.
        if matches!(&self.source, Source::Session(s) if s.loading() == Some(true)) {
            self.release_frame();
        }
        let fatal = match &mut self.source {
            Source::Session(s) => match s.resume(&[]).stop {
                SessionStop::Page(crate::Stop::Fatal(f)) => Some(format!("{f:?}")),
                SessionStop::LoadFailed(why) => Some(why),
                _ => None,
            },
            Source::Browser(b) => match b.run_tasks() {
                Ok(_) => None,
                Err(e) => match b.survive(e, "task") {
                    Survive::Aborted => None,
                    Survive::Fatal => Some(format!("{e:?}")),
                },
            },
        };
        if let Some(f) = fatal {
            self.note(format!("page: {f}"));
        }
        self.stale = true;
    }

    /// The outcome of an input: the input ends the idle period of the page (`Browser::note_input`).
    pub(crate) fn after(&mut self, r: Result<UiOutcome, AnyFault>) -> bool {
        if let Some(b) = self.browser() {
            b.note_input();
        }
        self.outcome(r)
    }

    /// The outcome of a dispatch that the page made, not the user (a fake mouse move, `scroll` events): it keeps the idle period.
    pub(crate) fn outcome(&mut self, r: Result<UiOutcome, AnyFault>) -> bool {
        let out = match r {
            Ok(o) => o,
            Err(e) => {
                // A script budget ends only this task (the console has the error); the page takes the next input.
                match self.browser().map(|b| b.survive(e, "event handler")) {
                    Some(Survive::Aborted) => {}
                    _ => self.note(format!("input: {e:?}")),
                }
                // The call may have changed the page before it stopped.
                UiOutcome { reports: Vec::new(), changed: true, intercepted: None }
            }
        };
        for Report { event_type, message, .. } in out.reports {
            self.note(format!("listener of {event_type}: {message}"));
        }
        if out.changed {
            self.settle();
        }
        out.changed
    }

    /// Driver: the pointer, with the left button as `buttons` says, is at (`x`, `y`) while an HTML drag runs or starts.
    fn drag_pointer(&mut self, x: f64, y: f64, buttons: u16) -> Pointer {
        self.pointer = Pointer { x, y, buttons, ..self.pointer };
        self.pointer
    }

    /// Driver: the press on `src` became an HTML drag at (`x`, `y`) (`Browser::ui_drag_start`). Gives whether it runs.
    pub(crate) fn drag_start(&mut self, src: NodeId, x: f64, y: f64) -> bool {
        let p = self.drag_pointer(x, y, 1);
        if let Some(r) = self.browser().map(|b| b.ui_drag_start(src, p)) {
            self.after(r);
        }
        self.browser().is_some_and(|b| b.dragging())
    }

    /// Driver: the pointer of an HTML drag is at (`x`, `y`): the events of the drag go to the element there.
    pub(crate) fn drag_over(&mut self, x: f64, y: f64) {
        self.frame_now();
        let target = self.hit(x, y);
        let p = self.drag_pointer(x, y, 1);
        if let Some(r) = self.browser().map(|b| b.ui_drag_over(target, p)) {
            self.after(r);
        }
    }

    /// Driver: the button of an HTML drag went up at (`x`, `y`).
    pub(crate) fn drag_end(&mut self, x: f64, y: f64) {
        let p = self.drag_pointer(x, y, 0);
        if let Some(r) = self.browser().map(|b| b.ui_drag_end(p)) {
            self.after(r);
        }
    }

    /// One tap of a finger at (`x`, `y`) on a page with touch (`Browser::ui_tap`). Gives whether to draw a frame.
    pub(crate) fn tap(&mut self, x: f64, y: f64, count: u32, m: bare_window::Mods) -> bool {
        self.pointer = Pointer { x, y, buttons: 0, mods: mods(m) };
        let target = self.hit(x, y);
        let p = self.pointer;
        let r = self.browser().map(|b| b.ui_tap(target, p, count));
        r.is_some_and(|r| self.after(r))
    }

    /// One window event. Gives whether to draw a frame and the cursor shape.
    pub fn handle(&mut self, event: Event) -> Handled {
        let mut h = Handled::default();
        match event {
            Event::PointerMove { x, y, buttons, mods: m } => {
                self.pointer = Pointer { x, y, buttons, mods: mods(m) };
                let target = self.hit(x, y);
                (self.inside, self.moved) = (true, false);
                let (p, doc) = (self.pointer, self.doc_id());
                let r = self.browser().map(|b| b.ui_pointer_move(target, p));
                if let Some(r) = r {
                    h.redraw = self.after(r);
                }
                // A drag that started in a text field selects text, also outside the field.
                if buttons & 1 != 0
                    && let Some(n) = self.browser().and_then(|b| b.selecting())
                    && let Some(c) = self.caret_at(n, x, y)
                    && let Some(r) = self.browser().map(|b| b.ui_drag_select(c))
                {
                    h.redraw |= self.after(r);
                }
                h.cursor = Some(if self.doc_id() == doc { self.cursor_over(target) } else { Cursor::Default });
            }
            Event::PointerButton { x, y, button, buttons, pressed, mods: m } => {
                self.pointer = Pointer { x, y, buttons, mods: mods(m) };
                let target = self.hit(x, y);
                let caret = match target {
                    Some(n) if pressed && button == 0 && self.browser().is_some_and(|b| b.is_text_input(n)) => self.caret_at(n, x, y),
                    _ => None,
                };
                let (p, doc) = (self.pointer, self.doc_id());
                let r = self.browser().map(|b| b.ui_pointer_button(target, p, button, pressed, caret));
                if let Some(r) = r {
                    h.redraw = self.after(r);
                }
                // The back and forward buttons of a mouse.
                if !pressed && (button == 3 || button == 4) {
                    h.redraw |= self.history_go(if button == 3 { -1 } else { 1 });
                }
                // The page under the pointer may have changed, or be another document.
                h.cursor = Some(if self.doc_id() == doc { self.cursor_over(target) } else { Cursor::Default });
            }
            Event::PointerLeave => {
                self.inside = false;
                let p = self.pointer;
                let r = self.browser().map(|b| b.ui_pointer_leave(p));
                if let Some(r) = r {
                    h.redraw = self.after(r);
                }
            }
            Event::Wheel { x, y, dx, dy, .. } => {
                // Only a scroll container can take the wheel before the page: with none, the hit test would find nothing to use.
                let target = if self.frame_now().is_some_and(|f| !f.areas.list.is_empty()) { self.hit(x, y) } else { None };
                if self.area_wheel(target, dy as f32) {
                    h.redraw = true;
                } else if self.scroll_with(|g, s| g.wheel(s, target, dx as f32, dy as f32)) {
                    h.redraw = true;
                    self.send_scroll_events();
                }
            }
            Event::Key { key, code, pressed, repeat, text, mods: m } => {
                let tab = pressed && key == "Tab";
                let key_name = key.clone();
                let before = if tab { self.browser().and_then(|b| b.active_element().ok().flatten()) } else { None };
                let k = KeyInput { key, code: code.to_string(), text, repeat, mods: mods(m) };
                let caret = if pressed { self.line_target(&k.key, k.mods) } else { None };
                let r = self.browser().map(|b| b.ui_key_at(k, pressed, caret));
                if let Some(r) = r {
                    h.redraw = self.after(r);
                }
                // Alt and an arrow; on a Mac Command and a bracket (Option and an arrow goes by word there).
                let go = if cfg!(target_os = "macos") { (m.meta, "[", "]") } else { (m.alt, "ArrowLeft", "ArrowRight") };
                if pressed && go.0 && (key_name == go.1 || key_name == go.2) {
                    h.redraw |= self.history_go(if key_name == go.1 { -1 } else { 1 });
                }
                if pressed {
                    if let Some(k) = self.browser().and_then(|b| b.take_scroll_key()) {
                        h.redraw |= self.scroll_with(|g, s| g.key(s, k));
                    }
                    // Tab to a field that is out of the window: scroll it in (Chrome centers it when none of it shows).
                    let now = if tab { self.browser().and_then(|b| b.active_element().ok().flatten()) } else { None };
                    if let Some(n) = now.filter(|&n| Some(n) != before) {
                        h.redraw |= self.scroll_with(|g, s| g.reveal(s, n, Align::IfNeeded, Align::IfNeeded));
                    }
                    self.send_scroll_events();
                }
            }
            // The answer to a paste key (`take_paste_request`): fire `paste` with it.
            Event::Clipboard { items } => {
                if let Some(r) = self.browser().map(|b| b.ui_paste(items)) {
                    h.redraw = self.after(r);
                }
            }
        }
        h
    }

    /// What the last copy or cut put on the clipboard (MIME type and bytes), once.
    pub(crate) fn take_clipboard(&mut self) -> Option<Vec<(String, Vec<u8>)>> {
        self.browser().and_then(|b| b.take_clipboard())
    }

    /// Whether a paste key waits for the clipboard, once.
    pub(crate) fn take_paste_request(&mut self) -> bool {
        self.browser().is_some_and(|b| b.take_paste_request())
    }

    /// Paint the page into its own canvas (headless). The canvas keeps the last frame while the next document is on its way.
    pub fn paint(&mut self) -> &[u32] {
        let mut canvas = std::mem::replace(&mut self.canvas, Canvas::new(0, 0));
        if (canvas.width, canvas.height) != self.size {
            canvas = Canvas::new(self.size.0, self.size.1);
        }
        self.paint_into(&mut canvas);
        self.canvas = canvas;
        &self.canvas.pixels
    }

    /// Paint the page into `canvas` (of the size of the page), then the fields. The display list is built once for a frame; a scroll
    /// draws it again. All of the canvas is drawn. `false`: a next document is on its way, and nothing was drawn (the last frame stays).
    pub(crate) fn paint_into(&mut self, canvas: &mut Canvas) -> bool {
        self.paint_at(canvas, false)
    }

    /// `paint_into`, with the page at its top (`top`: the offsets as if nothing were scrolled) or where it is scrolled to.
    pub(crate) fn paint_at(&mut self, canvas: &mut Canvas, top: bool) -> bool {
        self.pass(Some(canvas), top, false)
    }

    /// Would the next frame of the window look different from the last one? A task that ran changes the picture only when this is true,
    /// so a page with a loop that changes nothing asks for no frame. `true` when in doubt: nothing was drawn yet, or the page has no
    /// frame (a next document on its way, or none).
    pub(crate) fn changed(&mut self) -> bool {
        self.pass(None, false, false)
    }

    /// The pass of `paint_at` over the page: bring the frame and its display list up to date, then draw into `canvas` (`record`: it is
    /// a frame of the window, so keep what it drew from). With no `canvas`, draw nothing and say whether the frame would differ.
    fn pass(&mut self, mut canvas: Option<&mut Canvas>, top: bool, record: bool) -> bool {
        self.rehover();
        self.frame_now();
        let mut drew = true;
        let (doc_no, epoch, (dev, scale)) = (self.doc_id(), self.epoch, (self.dev, self.scale));
        let Page { source, frame, painter, built, listed, controls, inputs, band, ext, whole, area_top, size, shown: last, lists, .. } = self;
        let b = source.browser();
        if let (Some(b), Some(f)) = (b, frame.as_ref()) {
            let focus = b.active_element().ok().flatten();
            let scroll = if top { Scroll::default() } else { b.scroll().clone() };
            let doc = b.document();
            let doc = doc.borrow();
            // What the window shows, in page pixels. The list holds a band around it: a scroll that leaves the band builds it again.
            let (w, h) = (size.0 as i32, size.1 as i32);
            let shown = IRect { x0: scroll.x.round() as i32, y0: scroll.y.round() as i32, x1: scroll.x.round() as i32 + w, y1: scroll.y.round() as i32 + h };
            if shown.intersect(*band) != shown {
                (*built, *listed) = (false, false);
            }
            if !*built {
                if !ext.0 {
                    extents(&f.styles, &f.layout, &mut ext.1);
                    ext.0 = true;
                }
                let ext = &ext.1;
                // The state of the controls that the list shows: paint draws the placeholder of an empty field, the option of a select
                // and the mark of a checkbox or a radio. The text of a field, the selection and the caret are drawn here.
                if !*listed {
                    *band = if f.layout.fragments.len() < *whole { ALL } else { IRect { x0: shown.x0 - w, y0: shown.y0 - h, x1: shown.x1 + w, y1: shown.y1 + h } };
                    controls.clear();
                    each_in_band(&f.styles, &f.layout, ext, *band, |j, g| {
                        if g.kind == Kind::Box && ["input", "textarea", "select"].iter().any(|t| doc.is_html(g.node, t)) {
                            controls.push((g.node, j as u32));
                        }
                    });
                }
                let (mut chosen, mut ticked, mut files) = (Vec::new(), Vec::new(), Vec::new());
                inputs.clear();
                for &(n, j) in controls.iter() {
                    if doc.is_html(n, "select") {
                        chosen.push((n, b.selected_option(n)));
                    } else if b.is_text_input(n) {
                        inputs.push((n, j));
                    } else if matches!(input_kind(&doc, n), "checkbox" | "radio") {
                        ticked.push((n, b.input_checked(n)));
                    } else if matches!(input_kind(&doc, n), "range" | "color") {
                        files.push((n, b.input_value(n).unwrap_or_default()));
                    } else if let Some(t) = b.input_file_text(n) {
                        files.push((n, t));
                    }
                }
                let hosted: Vec<_> = inputs.iter().map(|&(n, _)| (n, b.input_value(n).is_some_and(|v| !v.is_empty()))).collect();
                let list = &mut painter.list;
                if !*listed || hosted != list.hosted || chosen != list.chosen || ticked != list.ticked || files != list.files {
                    (list.hosted, list.chosen, list.ticked, list.files) = (hosted, chosen, ticked, files);
                    painter.build_band(&doc, &f.styles, &f.layout, &f.areas, *band, ext);
                    *listed = true;
                    *lists += 1;
                }
                *built = true;
            }
            // The text, the selection and the caret of each field, in page pixels. Paint draws them at the place of the field in
            // the order of painting (`Item::Field`), so a box that paints over the field covers them.
            let mut drawn = Vec::with_capacity(inputs.len());
            let mut states = Vec::with_capacity(inputs.len());
            for &(n, j) in inputs.iter() {
                let value = b.input_value(n).unwrap_or_default();
                let sel = b.edit_selection(n);
                let focused = focus == Some(n);
                let end = sel.filter(|_| focused).map(|s| if s.2 == "backward" { s.0 } else { s.1 });
                let frag = &f.layout.fragments[j as usize];
                let Some(mut fld) = field(f, &doc, n, frag, &value, end, area_top.get(&n).map_or(0.0, |t| t.0)) else { continue };
                if fld.area {
                    // Keep the caret in view when it moved. Else the scroll stays where the wheel put it.
                    let kept = area_top.get(&n).copied().unwrap_or((0.0, u32::MAX));
                    let now = reveal(&fld, end, kept);
                    if now != kept {
                        area_top.insert(n, now);
                        fld = field(f, &doc, n, frag, &value, end, now.0).expect("made above");
                    }
                }
                states.push((n, value, sel.filter(|_| focused), area_top.get(&n).copied()));
                drawn.push((n, fld, sel.filter(|_| focused)));
            }
            let now = Shown { doc: doc_no, epoch, lists: *lists, scroll: scroll.clone(), dev, scale, fields: states };
            let Some(canvas) = canvas.as_deref_mut() else { return last.as_ref() != Some(&now) };
            if record {
                *last = Some(now);
            }
            let fields = |n: NodeId, canvas: &mut Canvas, glyphs: &mut Glyphs, clip: IRect, off: (i32, i32), s: f32| {
                for (_, fld, sel) in drawn.iter().filter(|d| d.0 == n) {
                    let mut fld = if s == 1.0 { fld.clone() } else { fld.scaled(s) };
                    fld.x += off.0 as f32;
                    fld.baseline += off.1;
                    fld.clip = IRect { x0: fld.clip.x0 + off.0, y0: fld.clip.y0 + off.1, x1: fld.clip.x1 + off.0, y1: fld.clip.y1 + off.1 }.intersect(clip);
                    Page::draw_field(glyphs, canvas, &fld, *sel);
                }
            };
            painter.draw_view(canvas, Some(&View { scroll: &scroll, areas: &f.areas, bars: f.bars, fields: Some(&fields) }));
        } else if canvas.is_none() {
            // No frame, or a next document on its way: the frame of the window is not a picture of a frame, so ask for one.
            return true;
        } else if !matches!(source, Source::Session(s) if s.loading().is_some()) {
            canvas.as_deref_mut().expect("a canvas").pixels.fill(0xFFFF_FFFF);
            *last = None;
        } else {
            // A next document on its way: the last frame of the old one stays.
            drew = false;
        }
        self.first_frame.get_or_insert_with(|| bare_net::vclock::since(self.started));
        if drew
            && self.check_frames
            && let Some(canvas) = &canvas
            && let Err(e) = self.check_pixels(&canvas.pixels)
        {
            panic!("BARE_CHECK_FRAMES: {e}");
        }
        drew
    }

    /// Run `f` on the page geometry and a copy of the offsets; keep the offsets when it says that it moved something.
    #[track_caller]
    pub(crate) fn scroll_with(&mut self, f: impl FnOnce(&Geo, &mut Scroll) -> bool) -> bool {
        self.frame_now();
        let Page { source, frame, size, .. } = self;
        let (Some(b), Some(fr)) = (source.browser(), frame.as_ref()) else { return false };
        let mut s = b.scroll().clone();
        let moved = {
            let doc = b.document();
            let doc = doc.borrow();
            f(&Geo { doc: &doc, styles: &fr.styles, layout: &fr.layout, areas: &fr.areas, window: (size.0 as f32, size.1 as f32), bars: fr.bars, extents: None }, &mut s)
        };
        if moved {
            b.set_scroll(s);
            self.moved = true;
        }
        moved
    }

    /// Go back (`-1`) or forward (`1`) in the history: inside the document, or to the neighbor document of the session.
    pub(crate) fn history_go(&mut self, delta: i32) -> bool {
        let r = self.browser().map(|b| {
            b.note_input();
            b.history_go(delta)
        });
        if let Some(Err(e)) = r {
            self.note(format!("history: {e:?}"));
            return false;
        }
        self.settle();
        true
    }

    /// Would `history_go(-1)` and `history_go(1)` go anywhere?
    pub(crate) fn history_ends(&mut self) -> (bool, bool) {
        let n = self.browser().map(|b| b.navigation_stats()).unwrap_or_default();
        let past = |d| matches!(&self.source, Source::Session(s) if s.has_document(d));
        (n.history_index > 0 || past(-1), n.history_index + 1 < n.history_len || past(1))
    }

    /// Send the `scroll` events that a scroll queued, now (one for each target), instead of at the next task.
    pub(crate) fn send_scroll_events(&mut self) {
        if self.browser().is_some_and(|b| b.scroll_pending()) {
            let r = self.browser().map(|b| b.ui_scroll_events());
            if let Some(r) = r {
                self.outcome(r);
            }
        }
    }

    /// The visual lines of a textarea, with the selection and the caret on the lines they fall on.
    fn draw_area(glyphs: &mut Glyphs, canvas: &mut Canvas, f: &Field, sel: Option<(u32, u32, &str)>) {
        let line = f.m.normal_line_height();
        let lines = wrap(&f.text, f.w, &f.m);
        let caret = sel.filter(|s| s.0 == s.1).map(|s| line_of(&lines, s.0));
        for (i, l) in lines.iter().enumerate() {
            let baseline = f.baseline + (f.rest + i as f32 * f.line).round() as i32;
            let top = (baseline as f32 - f.m.ascent).round() as i32;
            // A line that is above or below the box is not drawn.
            if top + line as i32 <= f.clip.y0 || top >= f.clip.y1 {
                continue;
            }
            let text = &f.text[l.from..l.to];
            let at = |u: u32| (f.x + x_of(text, u - l.start, &f.m)).round() as i32;
            if let Some((s, e, _)) = sel {
                let (lo, hi) = (s.max(l.start), e.min(l.end));
                if lo < hi {
                    canvas.fill(IRect { x0: at(lo), y0: top, x1: at(hi), y1: top + line as i32 }.intersect(f.clip), 0xFFB3_D7FF);
                } else if caret == Some(i) {
                    canvas.fill(IRect { x0: at(s), y0: top, x1: at(s) + 1, y1: top + line as i32 }.intersect(f.clip), f.caret);
                }
            }
            bare_paint::text(canvas, glyphs, f.clip, f.x, baseline, f.m.size, f.color, f.m.face, (0.0, 0.0), text);
        }
    }

    fn draw_field(glyphs: &mut Glyphs, canvas: &mut Canvas, f: &Field, sel: Option<(u32, u32, &str)>) {
        if f.area {
            return Page::draw_area(glyphs, canvas, f, sel);
        }
        let x0 = f.x - f.scroll;
        let line = f.m.normal_line_height();
        let top = (f.baseline as f32 - f.m.ascent).round() as i32;
        if let Some((s, e, _)) = sel.filter(|s| s.0 != s.1) {
            let (a, b) = (x_of(&f.text, s, &f.m), x_of(&f.text, e, &f.m));
            canvas.fill(IRect { x0: (x0 + a).round() as i32, y0: top, x1: (x0 + b).round() as i32, y1: top + line as i32 }.intersect(f.clip), 0xFFB3_D7FF);
        }
        bare_paint::text(canvas, glyphs, f.clip, x0, f.baseline, f.m.size, f.color, f.m.face, (0.0, 0.0), &f.text);
        if let Some((s, _, _)) = sel.filter(|s| s.0 == s.1) {
            let cx = (x0 + x_of(&f.text, s, &f.m)).round() as i32;
            canvas.fill(IRect { x0: cx, y0: top, x1: cx + 1, y1: top + line as i32 }.intersect(f.clip), f.caret);
        }
    }
}

impl App for Page {
    fn scale(&mut self, scale: f32) {
        let old = std::mem::replace(&mut self.scale, scale);
        self.painter.set_scale(scale);
        if let Source::Session(s) = &mut self.source
            && let Err(e) = s.set_window_scale(scale, old)
        {
            self.note(format!("scale: {e}"));
        }
    }

    /// `width` and `height` are device pixels. The page viewport is that size in CSS pixels.
    fn resize(&mut self, width: u32, height: u32) {
        self.dev = (width, height);
        let css = |v: u32| ((v as f32 / self.scale).round() as u32).max(1);
        let (width, height) = (css(width), css(height));
        self.size = (width, height);
        let r = match &mut self.source {
            Source::Session(s) => s.set_viewport(width as f32, height as f32),
            Source::Browser(_) => self.browser().map_or(Ok(()), |b| b.set_viewport(width as f32, height as f32).map(drop).map_err(|e| format!("{e:?}"))),
        };
        if let Err(e) = r {
            self.note(format!("viewport: {e}"));
        }
        // The window size is in the render key: the next frame cascades (`@media`, `vw`) and lays out again.
        self.settle();
    }

    fn frame(&mut self, _: &mut Control, out: &mut [u32]) -> bool {
        self.windowed = true;
        self.pass(Some(&mut Canvas::over(self.dev.0, self.dev.1, out)), false, true)
    }

    fn tick(&mut self, ctl: &mut Control) -> Option<Instant> {
        let (ran, next) = Page::tick(self);
        if ran && self.changed() {
            ctl.redraw();
        }
        next
    }

    fn event(&mut self, event: Event, ctl: &mut Control) {
        let h = self.handle(event);
        if let Some(c) = h.cursor {
            ctl.set_cursor(c);
        }
        if h.redraw {
            ctl.redraw();
        }
        if let Some(data) = self.take_clipboard() {
            ctl.set_clipboard(data.into_iter().map(|(m, b)| (m, b.into())).collect());
        }
        if self.take_paste_request() {
            ctl.read_clipboard(&[bare_window::clipboard::TEXT, bare_window::clipboard::IMAGE]);
        }
    }
}
