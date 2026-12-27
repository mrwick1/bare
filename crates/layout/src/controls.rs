//! Form controls: the size and the text of `<input>`, `<select>` and `<textarea>`, with the numbers of Chrome on Linux.
//!
//! The controls are boxes of the UA style sheet (`ua.css`: font 13.3333 px, padding, border, `box-sizing`). What the style
//! sheet cannot say is the size of the content when `width` or `height` is `auto`:
//!
//! - A text field is `size` letters wide (20 if the attribute is missing) and one line high. Chrome counts the letters
//!   with the average width of the font (`OS/2.xAvgCharWidth`, rounded to a whole pixel) and adds `maxCharWidth - avg`,
//!   where the max is the width of the font box (`head.xMax - head.xMin`, rounded). For Noto Sans Mono that is 0.644 em
//!   and 2.416 em: 203 px at 13.3333 px with `size` 20. The numbers match Chrome for 9, 12, 13.3333, 15, 18 and 40 px
//!   and are 1 to 3 px off for some other sizes (to verify: why; the hinted advance of Skia is the likely cause).
//! - A button made from an `<input>` is as wide as its label (`value`, or `Submit` and `Reset`) and one line high.
//! - A `<select>` is as wide as its widest option, plus the room around it and its arrow (`around`), and one line high.
//! - A `<textarea>` is `cols` letters (20) wide, with the width of a scrollbar when it scrolls (Chrome always reserves it),
//!   and `rows` lines high (2). Its text is a child of the element and goes through the normal layout.
//! - A `<button>` has children: its content is laid out as in any inline-block. Chrome centers that content in the height.
//!
//! The text of a field (the `value`, the placeholder) has no box: paint draws it in the content box.

use crate::boxes::Tree;
use crate::font::{self, Metrics};
use bare_css::cascade::ComputedStyle;
use bare_css::values::{Keyword, Property};
use bare_html::dom::{Atom, Document, NodeData, NodeId};

/// The atoms of the names that controls use. A page with no `<input>` has no atom for it, so the test is one compare.
#[derive(Clone, Copy)]
pub struct Atoms {
    pub input: Option<Atom>,
    pub select: Option<Atom>,
    pub textarea: Option<Atom>,
    pub button: Option<Atom>,
    pub progress: Option<Atom>,
    pub meter: Option<Atom>,
    pub kind: Option<Atom>,
    pub size: Option<Atom>,
    pub cols: Option<Atom>,
    pub rows: Option<Atom>,
    pub value: Option<Atom>,
    pub placeholder: Option<Atom>,
    pub checked: Option<Atom>,
    pub selected: Option<Atom>,
    pub label: Option<Atom>,
}

impl Atoms {
    pub fn new(doc: &Document) -> Atoms {
        let f = |n| doc.find_atom(n);
        Atoms {
            input: f("input"),
            select: f("select"),
            textarea: f("textarea"),
            button: f("button"),
            progress: f("progress"),
            meter: f("meter"),
            kind: f("type"),
            size: f("size"),
            cols: f("cols"),
            rows: f("rows"),
            value: f("value"),
            placeholder: f("placeholder"),
            checked: f("checked"),
            selected: f("selected"),
            label: f("label"),
        }
    }
}

/// What kind of control an element is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// A text line in a box: `text`, `email`, `password`, `search`, `url`, `tel`, `number` and a type that we do not know.
    Field,
    /// A button whose label is its `value`: `submit`, `reset`, `button`.
    Label,
    /// `checkbox` and `radio`. The UA style sheet gives the size. `radio` tells which one.
    Check { radio: bool },
    Select,
    TextArea,
    /// `<button>`: content like an inline-block, centered in the height.
    Button,
    /// `<input type=range>`: a track and a thumb.
    Range,
    /// `<input type=color>`: a button with the color in it.
    Color,
    /// `<progress>` and `<meter>`: a bar. Their children do not show.
    Progress,
    Meter,
    /// `<input type=file>`: a button, then the name of the file. The width does not follow the name: a long one is cut.
    File,
}

/// The control that `node` is, if it is one. Types that draw something we do not have (`date`, `image`) are no control: they keep the box of the style sheet.
pub fn of(tree: &Tree, node: NodeId) -> Option<Control> {
    let NodeData::Element { name, .. } = *tree.doc.data(node) else { return None };
    let a = &tree.controls;
    let name = Some(name);
    if name == a.input {
        let kind = a.kind.and_then(|k| tree.doc.attr(node, k)).unwrap_or("");
        let is = |s: &str| kind.eq_ignore_ascii_case(s);
        return match () {
            _ if is("checkbox") => Some(Control::Check { radio: false }),
            _ if is("radio") => Some(Control::Check { radio: true }),
            _ if is("submit") || is("reset") || is("button") => Some(Control::Label),
            _ if is("file") => Some(Control::File),
            _ if is("range") => Some(Control::Range),
            _ if is("color") => Some(Control::Color),
            _ if ["date", "datetime-local", "time", "month", "week", "image", "hidden"].iter().any(|t| is(t)) => None,
            _ => Some(Control::Field),
        };
    }
    if name == a.select {
        return Some(Control::Select);
    }
    if name == a.textarea {
        return Some(Control::TextArea);
    }
    if name == a.button {
        return Some(Control::Button);
    }
    if name == a.progress {
        return Some(Control::Progress);
    }
    if name == a.meter {
        return Some(Control::Meter);
    }
    None
}

/// Where the color starts and ends in the content box of `<input type=color>` that is `height` tall: 4 px from its ends, and 2 px tall at least.
pub fn swatch(height: f32) -> (f32, f32) {
    let top = 4.0 + ((height - 8.0) / 2.0).min(0.0);
    (top, top + (height - 8.0).max(2.0))
}

/// The least, the greatest and the current value of a slider: `raw` cut to the ends and put on a step (HTML, "range state"). `raw` is not a
/// number: the middle. `more` gives the attributes. The last part is the number of decimals of the value, `None` with `step=any`.
pub fn slide<'a>(raw: &str, more: impl Fn(&str) -> Option<&'a str>) -> (f64, f64, f64, Option<usize>) {
    // Rust also reads `+5` and `5.`, which HTML does not.
    let num = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite() && !s.starts_with('+') && !s.ends_with('.'));
    let get = |name: &str| more(name).and_then(num).map(|n| (n, n.to_string().split_once('.').map_or(0, |d| d.1.len())));
    let (min, max) = (get("min").map_or(0.0, |n| n.0), get("max").map_or(100.0, |n| n.0));
    let mut v = num(raw).unwrap_or(min + (max - min) / 2.0).min(max).max(min);
    let mut decimals = None;
    if !more("step").is_some_and(|s| s.eq_ignore_ascii_case("any")) {
        let (step, a) = get("step").filter(|n| n.0 > 0.0).unwrap_or((1.0, 0));
        let (base, b) = get("min").or_else(|| get("value")).unwrap_or((0.0, 0));
        decimals = Some(a.max(b));
        v = base + ((v - base) / step + 0.5).floor() * step;
        // The last step can be before the end.
        if v > max.max(min) + step * 1e-9 {
            v -= step;
        }
        if v < min - step * 1e-9 {
            v += step;
        }
    }
    (min, max.max(min), v, decimals)
}

/// The average letter width that Chrome uses for a font, and the width of the font box. A width with a half pixel or more goes up to
/// the next whole pixel, and one with less stays as it is.
fn letter_widths(m: &Metrics) -> (f32, f32) {
    let (average, widest) = m.face.chain().and_then(crate::web::letter_widths).unwrap_or((0.644, 2.416));
    let average = m.size * average;
    (average.max(average.round()), (m.size * widest).round())
}

/// A positive whole number in an attribute, or `default`.
fn count(tree: &Tree, node: NodeId, name: Option<Atom>, default: u32) -> u32 {
    name.and_then(|a| tree.doc.attr(node, a)).and_then(|v| v.trim().parse::<u32>().ok()).filter(|&n| n > 0).unwrap_or(default)
}

/// The label of a button made from an `<input>`: its `value`, or the word of its type when the attribute is missing.
pub fn label<'a>(tree: &Tree<'a>, node: NodeId) -> &'a str {
    let a = &tree.controls;
    if let Some(v) = a.value.and_then(|v| tree.doc.attr(node, v)) {
        return v;
    }
    let kind = a.kind.and_then(|k| tree.doc.attr(node, k)).unwrap_or("");
    if kind.eq_ignore_ascii_case("submit") {
        "Submit"
    } else if kind.eq_ignore_ascii_case("reset") {
        "Reset"
    } else {
        ""
    }
}

/// The label of the button of a file input, and the text after it when it holds no file (Chrome's words).
pub const FILE_BUTTON: &str = "Choose File";
pub const NO_FILE: &str = "No file chosen";

/// The width of the button of a file input (padding 6 and border 2 on each side, as a button), and the room after it.
pub fn file_button(m: &Metrics) -> (f32, f32) {
    (text_width(m, FILE_BUTTON) + 16.0, 4.0)
}

/// The width of a text, in pixels, in a font of `m`.
pub fn text_width(m: &Metrics, s: &str) -> f32 {
    m.px(font::width(m.face, s))
}

/// The text of an `<option>`: its `label`, or its text with the spaces collapsed.
pub fn option_text(tree: &Tree, option: NodeId) -> String {
    if let Some(l) = tree.controls.label.and_then(|a| tree.doc.attr(option, a)).filter(|l| !l.is_empty()) {
        return l.to_string();
    }
    let mut out = String::new();
    for c in tree.doc.children(option) {
        if let NodeData::Text(span) = *tree.doc.data(c) {
            for word in tree.doc.text(span).split_ascii_whitespace() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(word);
            }
        }
    }
    out
}

/// The options of a `<select>`, in order: its children, and the children of its `<optgroup>`s.
pub fn options(tree: &Tree, select: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.doc.children(select).collect();
    stack.reverse();
    while let Some(n) = stack.pop() {
        let NodeData::Element { name, .. } = *tree.doc.data(n) else { continue };
        match tree.doc.atom_str(name) {
            "option" => out.push(n),
            "optgroup" => stack.extend(tree.doc.children(n).collect::<Vec<_>>().into_iter().rev()),
            _ => {}
        }
    }
    out
}

/// The text that a closed `<select>` shows: the option with `selected` (the last one), or the first option.
pub fn selected_text(tree: &Tree, select: NodeId) -> String {
    let all = options(tree, select);
    let chosen = all.iter().rev().find(|&&o| tree.controls.selected.is_some_and(|a| tree.doc.attr(o, a).is_some())).or(all.first());
    chosen.map(|&o| option_text(tree, o)).unwrap_or_default()
}

/// Has the control the size of its text (`field-sizing: content`)?
pub fn fits(style: &ComputedStyle) -> bool {
    style.pictures().find(Property::FieldSizing).is_some()
}

/// The text that gives a control with `field-sizing: content` its size: what it holds now (the host knows it, `Document::fitted_text`), else what the
/// attributes and the children say, and the placeholder of an empty field.
fn fitted(tree: &Tree, node: NodeId, control: Control) -> String {
    let a = &tree.controls;
    let get = |name: Option<Atom>| name.and_then(|at| tree.doc.attr(node, at)).unwrap_or("");
    let live = tree.doc.fitted_text(node);
    let text = match control {
        Control::Select => live.unwrap_or_else(|| selected_text(tree, node)),
        Control::TextArea => live.unwrap_or_else(|| tree.doc.children(node).filter_map(|c| if let NodeData::Text(t) = *tree.doc.data(c) { Some(tree.doc.text(t)) } else { None }).collect()),
        _ => {
            let v = live.unwrap_or_else(|| get(a.value).to_string());
            if get(a.kind).eq_ignore_ascii_case("password") { "\u{2022}".repeat(v.chars().count()) } else { v }
        }
    };
    if text.is_empty() && control != Control::Select { get(a.placeholder).to_string() } else { text }
}

/// The size of the content box of a control with `field-sizing: content`. An empty field has room for its caret.
#[cold]
fn fitted_size(tree: &Tree, node: NodeId, control: Control, m: &Metrics, line: f32) -> (f32, f32) {
    let text = fitted(tree, node, control);
    let w = text.split('\n').map(|l| text_width(m, l)).fold(0.0f32, f32::max);
    match control {
        Control::Select => {
            let (top, right, bottom, left) = around(tree.style(node));
            (w + left + right, if options(tree, node).is_empty() { 0.0 } else { line } + top + bottom)
        }
        _ => (w.max(1.0), line * text.split('\n').count() as f32),
    }
}

/// The widest word of a `<textarea>` with `field-sizing: content`: it gets no narrower to fit its container.
#[cold]
pub fn fitted_min(tree: &Tree, node: NodeId) -> f32 {
    let m = Metrics::of(tree.style(node));
    fitted(tree, node, Control::TextArea).split_whitespace().map(|w| text_width(&m, w)).fold(1.0, f32::max)
}

/// The height of the content box of a `<textarea>` with `field-sizing: content` that is `width` wide.
#[cold]
pub fn fitted_height(tree: &Tree, node: NodeId, width: f32) -> f32 {
    let style = tree.style(node);
    let m = Metrics::of(style);
    wrap(&fitted(tree, node, Control::TextArea), width, &m).len() as f32 * m.line_height(style)
}

/// Where UTF-16 offset `u` of `text` starts, in pixels from the left of the text.
pub fn x_of(text: &str, u: u32, m: &Metrics) -> f32 {
    let (mut units, mut n) = (0, 0);
    for (c, w) in font::widths(m.face, text) {
        if n >= u {
            break;
        }
        n += c.len_utf16() as u32;
        units += w;
    }
    m.px(units)
}

/// The UTF-16 offset of the boundary that is nearest to `x` pixels from the left of the text.
pub fn offset_at(text: &str, x: f32, m: &Metrics) -> u32 {
    let (mut left, mut n) = (0.0, 0);
    for (c, w) in font::widths(m.face, text) {
        let w = m.px(w);
        if x < left + w / 2.0 {
            break;
        }
        left += w;
        n += c.len_utf16() as u32;
    }
    n
}

/// One visual line of a textarea: the UTF-16 offsets `start..end` of its text and the byte range `from..to` of the same text. A space
/// where the line wraps stays at the end of its line. `last`: a line feed or the end of the value follows it.
pub struct Vline {
    pub start: u32,
    pub end: u32,
    pub from: usize,
    pub to: usize,
    pub last: bool,
}

impl Vline {
    /// The caret offset in this line that is nearest to `x` pixels from its left. On a wrapped line it stays before the space that wraps.
    pub fn stop(&self, text: &str, x: f32, m: &Metrics) -> u32 {
        (self.start + offset_at(&text[self.from..self.to], x, m)).min(self.last_stop(text))
    }

    /// The last caret offset of this line: its `end`, or the one before a space that wraps.
    pub fn last_stop(&self, text: &str) -> u32 {
        self.end - (!self.last && text[self.from..self.to].ends_with(' ')) as u32
    }
}

/// The visual lines of a textarea text: each line feed ends a line, and a line that is wider than `w` breaks after its last space that
/// fits, or else before the character that does not fit. Each line holds at least one character.
pub fn wrap(text: &str, w: f32, m: &Metrics) -> Vec<Vline> {
    let mut out = Vec::new();
    let (mut u, mut b) = (0u32, 0usize);
    for hard in text.split('\n') {
        let ((mut ls, mut lb), (mut cu, mut cb)) = ((u, b), (u, b));
        let (mut x, mut brk) = (0.0, None);
        for (c, cw) in font::widths(m.face, hard) {
            let cw = m.px(cw);
            // A space that does not fit hangs at the end of its line. The sums of the same widths in another order differ a little.
            if c != ' ' && x + cw > w + 0.01 && cu > ls {
                let (bu, bb) = brk.take().unwrap_or((cu, cb));
                out.push(Vline { start: ls, end: bu, from: lb, to: bb, last: false });
                (ls, lb) = (bu, bb);
                x = x_of(&text[lb..cb], u32::MAX, m);
            }
            x += cw;
            cu += c.len_utf16() as u32;
            cb += c.len_utf8();
            if c == ' ' {
                brk = Some((cu, cb));
            }
        }
        out.push(Vline { start: ls, end: cu, from: lb, to: cb, last: true });
        (u, b) = (cu + 1, cb + 1);
    }
    out
}

/// The room (top, right, bottom, left) between the padding of a `<select>` and its text. The arrow is at the end of the line. `appearance: none` takes it away.
pub fn around(style: &ComputedStyle) -> (f32, f32, f32, f32) {
    if style.get(Property::Appearance) == bare_css::values::Value::Keyword(Keyword::None) {
        (0.0, 0.0, 0.0, 0.0)
    } else if style.get(Property::Direction) == bare_css::values::Value::Keyword(Keyword::Rtl) {
        (1.0, 4.0, 1.0, 16.0)
    } else {
        (1.0, 16.0, 1.0, 4.0)
    }
}

/// The line of a select is as tall as its letters, without the line gap of the font. `line-height` counts only without the native look.
fn select_line(m: &Metrics, style: &ComputedStyle) -> f32 {
    match style.get(Property::LineHeight) {
        bare_css::values::Value::Keyword(Keyword::Normal) => m.ascent + m.descent,
        _ if style.get(Property::Appearance) != bare_css::values::Value::Keyword(Keyword::None) => m.ascent + m.descent,
        _ => m.line_height(style),
    }
}

/// The size of the content box when `width` and `height` are `auto`: (width, height). `None` for a control that has no size
/// of its own (a checkbox, a `<button>`).
pub fn size(tree: &Tree, node: NodeId, control: Control) -> Option<(f32, f32)> {
    let style = tree.style(node);
    let m = Metrics::of(style);
    let line = match control {
        Control::Select => select_line(&m, style),
        Control::Field => field_line(&m, style),
        _ => m.line_height(style),
    };
    if matches!(control, Control::Field | Control::Select | Control::TextArea) && fits(style) {
        return Some(fitted_size(tree, node, control, &m, line));
    }
    match control {
        Control::Field => {
            let ((avg, max), chars) = (letter_widths(&m), count(tree, node, tree.controls.size, 20) as f32);
            Some((((chars * avg).ceil() + max - avg).ceil(), line))
        }
        Control::Label => Some((text_width(&m, label(tree, node)), line)),
        // The button is as tall as a button (padding 1 and border 2, above and below).
        Control::File => {
            // Room for 34 digits, for any file name (Chrome).
            Some(((34.0 * text_width(&m, "0")).ceil().max(file_button(&m).0), line + 6.0))
        }
        Control::Select => {
            let widest = options(tree, node).iter().map(|&o| text_width(&m, &option_text(tree, o))).fold(0.0f32, f32::max);
            let (top, right, bottom, left) = around(style);
            Some((widest.ceil() + left + right, line + top + bottom))
        }
        Control::TextArea => {
            let (cols, rows) = (count(tree, node, tree.controls.cols, 20) as f32, count(tree, node, tree.controls.rows, 2) as f32);
            let bar = if matches!(tree.overflow(node).1, Keyword::Auto | Keyword::Scroll) { tree.bar(node) } else { 0.0 };
            Some(((cols * letter_widths(&m).0).ceil() + bar, rows * line))
        }
        Control::Range => Some((129.0, 16.0)),
        // `10em` or `5em` by `1em`, with the border and the padding in it.
        Control::Progress | Control::Meter => {
            let room = |sides: [Property; 4]| sides.iter().map(|&p| style.px(p).max(0.0)).sum::<f32>();
            let (x, y) = (room([Property::BorderLeftWidth, Property::BorderRightWidth, Property::PaddingLeft, Property::PaddingRight]), room([Property::BorderTopWidth, Property::BorderBottomWidth, Property::PaddingTop, Property::PaddingBottom]));
            let em = style.px(Property::FontSize);
            Some(((em * if control == Control::Meter { 5.0 } else { 10.0 } - x).max(0.0), (em - y).max(0.0)))
        }
        Control::Check { .. } | Control::Button | Control::Color => None,
    }
}

/// The line of a text field: `normal` when `line-height` is not taller than the letters, or when `height` has room for more than it
/// (`TextControlInnerEditorElement` in Blink).
fn field_line(m: &Metrics, style: &ComputedStyle) -> f32 {
    use bare_css::values::{Length, Value};
    let line = m.line_height(style);
    let room = match style.get(Property::Height) {
        Value::Length(Length::Px(h)) => h > font::floor(line),
        Value::Length(Length::Percent(_)) => true,
        _ => false,
    };
    if room || m.size >= font::floor(line) { m.normal_line_height() } else { line }
}

/// From the top of a line that is `line` tall to the top of its letters.
pub fn leading(m: &Metrics, line: f32) -> f32 {
    font::floor((line - (m.ascent + m.descent)) / 2.0)
}

/// `baseline` of an `<input>` that holds text. A line that is taller than the content box is in its middle too. The placeholder has the
/// same baseline, in any size.
pub fn field_baseline(m: &Metrics, style: &ComputedStyle, content_height: f32) -> f32 {
    let line = field_line(m, style);
    (content_height - line) / 2.0 + leading(m, line) + m.ascent
}

/// The distance from the top of the content box to the baseline of the text line in it (a field, a button, a select):
/// the line is centered in the content box.
pub fn baseline(tree: &Tree, node: NodeId, content_height: f32) -> f32 {
    let style = tree.style(node);
    let m = Metrics::of(style);
    let (line, top, bottom) = match of(tree, node) {
        Some(Control::Select) => {
            let (top, _, bottom, _) = around(style);
            (select_line(&m, style), top, bottom)
        }
        Some(Control::Field) => return field_baseline(&m, style, content_height),
        _ => (m.line_height(style), 0.0, 0.0),
    };
    // The line box has the ascent and the descent in its middle: half of the free room is above the letters.
    top + (content_height - top - bottom - line).max(0.0) / 2.0 + leading(&m, line) + m.ascent
}

#[cfg(test)]
mod tests {
    use crate::block::tests::{rect, run};

    /// The UA sheet gives a control Arial. The letters of this face are all 8 px wide.
    const MONO: &str = "button, input, select { font-family: monospace }";

    fn at(html: &str, css: &str, id: &str) -> (f32, f32) {
        let r = rect(html, css, id);
        // The font size 13.3333 px makes a letter a little under 8 px. Chrome rounds to 1/64 px: compare to 0.1 px.
        let round = |v: f32| (v * 10.0).round() / 10.0;
        (round(r.w), round(r.h))
    }

    #[test]
    fn a_text_field_has_one_line_and_twenty_letters() {
        // Chrome, Noto Sans Mono 13.3333 px: 203 by 18 content, plus padding 1 and 2, border 2.
        assert_eq!(at("<input id=a>", "", "a"), (211.0, 24.0));
        assert_eq!(at("<input id=a size=40>", "", "a"), (391.0, 24.0));
        assert_eq!(at("<input id=a size=1>", "", "a"), (40.0, 24.0));
        assert_eq!(at("<input id=a type=password>", "", "a"), (211.0, 24.0));
        // A block field is not stretched: it has its own width.
        assert_eq!(at("<input id=a style='display:block'>", "", "a"), (211.0, 24.0));
        // `width` and `height` still win.
        assert_eq!(at("<input id=a style='width:100px;height:30px'>", "", "a"), (108.0, 36.0));
    }

    #[test]
    fn buttons_are_as_wide_as_their_label() {
        // "Submit" is 6 letters of 8 px: 48, plus padding 12 and border 4 (border-box in Chrome too).
        assert_eq!(at("<input id=a type=submit>", MONO, "a"), (64.0, 24.0));
        assert_eq!(at("<input id=a type=button value=Go>", MONO, "a"), (32.0, 24.0));
        assert_eq!(at("<input id=a type=reset>", MONO, "a"), (56.0, 24.0));
        assert_eq!(at("<button id=a>Log in</button>", MONO, "a"), (64.0, 24.0));
        assert_eq!(at("<button id=a style='height:60px'>x</button>", MONO, "a").1, 60.0);
    }

    #[test]
    fn checkboxes_and_radios_are_13_px() {
        assert_eq!(at("<input id=a type=checkbox>", "", "a"), (13.0, 13.0));
        assert_eq!(at("<input id=a type=radio>", "", "a"), (13.0, 13.0));
    }

    #[test]
    fn a_textarea_has_cols_and_rows() {
        // 20 letters of 9 px, the scrollbar, 2 lines of 18, padding 2 and border 1.
        assert_eq!(at("<textarea id=a></textarea>", "", "a"), (201.0, 42.0));
        assert_eq!(at("<textarea id=a cols=10 rows=3></textarea>", "", "a"), (111.0, 60.0));
        assert_eq!(at("<textarea id=a style='overflow:hidden'></textarea>", "", "a"), (186.0, 42.0));
    }

    #[test]
    fn a_select_is_as_wide_as_its_widest_option() {
        // Text, then 22 px: border 2, padding 20.
        assert_eq!(at("<select id=a><option>a</option></select>", MONO, "a"), (30.0, 22.0));
        assert_eq!(at("<select id=a><option>abcdefghij</option><option>x</option></select>", MONO, "a"), (102.0, 22.0));
        assert_eq!(at("<select id=a></select>", MONO, "a"), (22.0, 22.0));
        assert_eq!(at("<select id=a><optgroup><option> a   b </option></optgroup></select>", MONO, "a"), (22.0 + 24.0, 22.0));
    }

    #[test]
    fn a_control_sits_on_the_text_baseline() {
        // The text next to the field and the text in it share a baseline: the box is not pushed down by its own height.
        let (doc, l) = run("<p>x <input id=a> y</p>", "p { margin: 0; font-size: 13.3333px }");
        let text = l.fragments.iter().find(|f| matches!(f.kind, crate::fragment::Kind::Text { .. })).unwrap();
        let field = l.fragments.iter().find(|f| f.kind == crate::fragment::Kind::Box && doc.element_name(f.node) == "input").unwrap();
        // Field: border 2 + padding 1 + ascent 14 = 17 from its top. Text: ascent 14 from its top.
        assert_eq!(field.rect.y + 17.0, text.rect.y + 14.0);
    }
}
