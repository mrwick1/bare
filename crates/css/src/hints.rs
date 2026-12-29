//! Presentational hints: the HTML attributes that act as style (HTML standard, "Rendering", tables). `<table width=85%
//! cellpadding=0 border=1 align=center>` and `<td valign=top width=50>` are the common ones in old pages.
//!
//! A hint is a declaration of the author origin with the lowest priority: any rule of the page beats it, and it beats
//! the browser's sheet. `of` gives the declarations as text, like a `style=""` attribute, and the cascade reads them
//! the same way. A cell reads `cellpadding` and `border` of the table around it (the table, and up to three levels
//! above the cell: `td`, `tr`, `tbody`). `<img width height>` gives its size, `<iframe width height>` gives its size (300 by 150 with no attribute), and `<canvas width height>` the size of its box. Only elements of a page that has a `<table>` are looked at.
//! A page with no doctype is in quirks mode (the same test as `document.compatMode`): there a `table` resets `text-align`, so a
//! `<center>` around a table does not center the text of its cells (HTML standard, "Rendering", tables in quirks mode).
//! An `<svg>` gives its size (`width`, `height`, `viewBox`), and the shapes of an SVG give `fill` and `stroke`: only elements of a page that has an `<svg>` are looked at.

use bare_html::doctype::Mode;
use bare_html::dom::{Atom, Document, NodeData, NodeId};

/// The atoms of the names that a page can have. A name that the page never uses has no atom, so nothing matches it.
pub struct Hints {
    table: Option<Atom>,
    svg: Option<Atom>,
    shapes: [Option<Atom>; 9],
    /// The elements that hold what other elements use: like a `g`, they keep a style for what is in them.
    holders: [Option<Atom>; 8],
    /// `<a>`: a link in an SVG holds shapes too.
    link: Option<Atom>,
    plain: [Option<Atom>; 4],
    view_box: Option<Atom>,
    fill: Option<Atom>,
    stroke: Option<Atom>,
    td: Option<Atom>,
    th: Option<Atom>,
    tr: Option<Atom>,
    group: [Option<Atom>; 3],
    col: [Option<Atom>; 2],
    img: Option<Atom>,
    /// The elements of text with an `align`. Empty on a page with no such attribute.
    divs: [Option<Atom>; 8],
    canvas: Option<Atom>,
    iframe: Option<Atom>,
    width: Option<Atom>,
    height: Option<Atom>,
    border: Option<Atom>,
    spacing: Option<Atom>,
    padding: Option<Atom>,
    align: Option<Atom>,
    valign: Option<Atom>,
    nowrap: Option<Atom>,
    bgcolor: Option<Atom>,
    border_color: Option<Atom>,
    frame_border: Option<Atom>,
    /// `<br>`, when an element has a `clear` attribute.
    br: Option<Atom>,
    clear: Option<Atom>,
    /// `<hr>`, when an element has an attribute that can change it.
    hr: Option<Atom>,
    size: Option<Atom>,
    color: Option<Atom>,
    noshade: Option<Atom>,
    font: Option<Atom>,
    face: Option<Atom>,
    /// `<form>`, in quirks mode.
    form: Option<Atom>,
    quirks: bool,
    /// The elements with a margin of the browser that a cell drops at its start and its end, and `<body>` at its start. Empty with a doctype.
    spaced: [Option<Atom>; 17],
    body: Option<Atom>,
    /// A bit for each element name that can have a hint, by the last 8 bits of its atom. All bits on a page with an `<svg>`: there the parent counts too.
    names: Names,
    /// The same for `spaced`.
    spaced_names: Names,
}

/// A bit for each element name, by the last 8 bits of its atom: a name with no bit is not in the set.
#[derive(Clone, Copy)]
struct Names([u64; 4]);

impl Names {
    fn new<'a>(names: impl Iterator<Item = &'a Option<Atom>>) -> Names {
        let mut bits = [0; 4];
        for n in names.flatten() {
            bits[(n.index() >> 6 & 3) as usize] |= 1 << (n.index() & 63);
        }
        Names(bits)
    }

    #[inline(always)]
    fn may_have(&self, name: Atom) -> bool {
        self.0[(name.index() >> 6 & 3) as usize] >> (name.index() & 63) & 1 != 0
    }
}

impl Hints {
    /// `None` for a page with no `<table>`, no `<svg>` and no picture: no element has a hint.
    pub fn new(doc: &Document) -> Option<Hints> {
        let a = |n| doc.find_atom(n);
        // The sheet of the browser has a selector `svg`, so its atom is there on every page: look for an element that is not in HTML.
        // A document that took its rules from the cache did not read that sheet: a name is in it only if a node uses it.
        let (table, svg) = (a("table"), if doc.has_foreign() { a("svg") } else { None });
        let (td, th, tr, group, col, img) = (a("td"), a("th"), a("tr"), [a("thead"), a("tbody"), a("tfoot")], [a("col"), a("colgroup")], a("img"));
        let (canvas, iframe) = (a("canvas"), a("iframe"));
        let align = a("align");
        let divs = ["div", "p", "h1", "h2", "h3", "h4", "h5", "h6"].map(|n| align.and_then(|_| a(n)));
        let clear = a("clear");
        let (size, color, noshade) = (a("size"), a("color"), a("noshade"));
        let hr = size.or(color).or(noshade).or(align).or_else(|| a("width")).and_then(|_| a("hr"));
        let quirks = doc.mode() == Mode::Quirks;
        let (font, form) = (a("font"), if quirks { a("form") } else { None });
        if !quirks && font.is_none() && align.is_none() && clear.is_none() && hr.is_none() && canvas.is_none() && iframe.is_none() && table.is_none() && svg.is_none() && img.is_none() && td.is_none() && th.is_none() && tr.is_none() && group.iter().chain(&col).all(Option::is_none) && !doc.has_images() {
            return None;
        }
        let spaced = ["p", "ul", "ol", "dl", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "blockquote", "menu", "dir", "listing", "plaintext", "xmp"].map(|n| if quirks { a(n) } else { None });
        let br = clear.and_then(|_| a("br"));
        let names = if svg.is_some() { Names([u64::MAX; 4]) } else { Names::new([table, td, th, tr, img, canvas, iframe, br, hr, font, form].iter().chain(&group).chain(&col).chain(&divs).chain(&spaced)) };
        Some(Hints {
            table,
            svg,
            shapes: ["g", "path", "line", "polyline", "polygon", "rect", "circle", "ellipse", "text"].map(|n| svg.and_then(|_| a(n))),
            holders: ["defs", "marker", "mask", "clipPath", "linearGradient", "radialGradient", "symbol", "use"].map(|n| svg.and_then(|_| a(n))),
            link: svg.and_then(|_| a("a")),
            plain: ["font-size", "font-family", "font-weight", "overflow"].map(|n| svg.and_then(|_| a(n))),
            view_box: svg.and_then(|_| a("viewBox")),
            fill: svg.and_then(|_| a("fill")),
            stroke: svg.and_then(|_| a("stroke")),
            td,
            th,
            tr,
            group,
            col,
            img,
            divs,
            canvas,
            iframe,
            width: a("width"),
            height: a("height"),
            border: a("border"),
            spacing: a("cellspacing"),
            padding: a("cellpadding"),
            align,
            valign: a("valign"),
            nowrap: a("nowrap"),
            bgcolor: a("bgcolor"),
            border_color: a("bordercolor"),
            frame_border: a("frameborder"),
            br,
            clear,
            hr,
            size,
            color,
            noshade,
            font,
            face: font.and_then(|_| a("face")),
            form,
            quirks,
            spaced,
            body: a("body"),
            names,
            spaced_names: Names::new(spaced.iter()),
        })
    }

    /// The hint declarations of an element, as the text of a `style=""` attribute. `None` for most elements.
    pub fn of(&self, doc: &Document, node: NodeId) -> Option<String> {
        let NodeData::Element { name, .. } = *doc.data(node) else { return None };
        if !self.names.may_have(name) {
            return None;
        }
        let attr = |n: Option<Atom>, el: NodeId| n.and_then(|n| doc.attr(el, n));
        let mut out = String::new();
        let size = |out: &mut String, property: &str, v: Option<&str>| {
            if let Some(d) = v.and_then(dimension) {
                out.push_str(&format!("{property}:{d};"));
            }
        };
        // These values align the blocks in the element too, not only its text. `middle` does it for a `div` and not for a cell, as in Chrome.
        let divs = self.align.is_some() && self.divs.contains(&Some(name));
        let align = |out: &mut String, v: Option<&str>| {
            if let Some(v) = v {
                match v.to_ascii_lowercase().as_str() {
                    "middle" if !divs => out.push_str("text-align:center;"),
                    "middle" => out.push_str("text-align:-webkit-center;"),
                    v @ ("left" | "right" | "center") => out.push_str(&format!("text-align:-webkit-{v};")),
                    "justify" => out.push_str("text-align:justify;"),
                    _ => {}
                }
            }
        };
        let valign = |out: &mut String, v: Option<&str>| {
            if let Some(v) = v.map(str::to_ascii_lowercase)
                && matches!(v.as_str(), "top" | "middle" | "bottom" | "baseline")
            {
                out.push_str(&format!("vertical-align:{v};"));
            }
        };
        let color = |out: &mut String| {
            if let Some(c) = attr(self.bgcolor, node).and_then(legacy_color) {
                out.push_str(&format!("background-color:{c};"));
            }
        };
        // The shapes of an SVG have no box: paint draws them from their attributes. A `g` keeps a style, for the shapes in it, and has nothing to show.
        // Only the children of an `svg`, a `g` or a holder need the hint: a box with `display: none` gets no style for its children.
        let link = |n: NodeId, name: Atom| Some(name) == self.link && doc.is_foreign(n);
        let holds = |n: NodeId, name: Atom| Some(name) == self.shapes[0] || self.holders.contains(&Some(name)) || link(n, name);
        let hidden = self.svg.is_some() && !holds(node, name) && doc.parent(node).is_some_and(|p| matches!(*doc.data(p), NodeData::Element { name: n, .. } if Some(n) == self.svg || holds(p, n)));
        if Some(name) == self.svg {
            self.svg_size(doc, node, &mut out);
            self.paint(doc, node, &mut out);
        } else if self.svg.is_some() && (self.shapes.contains(&Some(name)) || self.holders.contains(&Some(name)) || link(node, name)) {
            self.paint(doc, node, &mut out);
        } else if Some(name) == self.table {
            color(&mut out);
            size(&mut out, "width", attr(self.width, node));
            size(&mut out, "height", attr(self.height, node));
            if let Some(v) = attr(self.spacing, node).and_then(number) {
                out.push_str(&format!("border-spacing:{v}px;"));
            }
            if let Some(v) = attr(self.border, node) {
                // An empty value is 1 (the standard). Not a number: no border.
                let n = if v.trim().is_empty() { Some(1) } else { number(v) };
                if let Some(n) = n.filter(|&n| n > 0) {
                    let style = if attr(self.border_color, node).is_some() { "solid" } else { "outset" };
                    out.push_str(&format!("border-width:{n}px;border-style:{style};"));
                }
            }
            if let Some(c) = attr(self.border_color, node).and_then(legacy_color) {
                out.push_str(&format!("border-color:{c};"));
            }
            match attr(self.align, node).map(str::to_ascii_lowercase).as_deref() {
                Some("center" | "middle") => out.push_str("margin-left:auto;margin-right:auto;"),
                Some("left") => out.push_str("float:left;"),
                Some("right") => out.push_str("float:right;"),
                _ => {}
            }
            if self.quirks {
                // The sheet of Chrome for this mode (`quirks.css`).
                out.push_str("white-space:normal;line-height:normal;font-weight:normal;font-size:medium;font-variant:normal;font-style:normal;text-align:start;");
            }
        } else if Some(name) == self.td || Some(name) == self.th {
            color(&mut out);
            size(&mut out, "width", attr(self.width, node));
            size(&mut out, "height", attr(self.height, node));
            align(&mut out, attr(self.align, node));
            valign(&mut out, attr(self.valign, node));
            if self.nowrap.is_some_and(|n| doc.attr(node, n).is_some()) {
                out.push_str("white-space:nowrap;");
            }
            // The table is the grandparent or the great-grandparent: `td` in `tr` in `table`, or in `tbody` in `table`.
            let table = std::iter::successors(doc.parent(node), |&n| doc.parent(n)).take(3).find(|&n| matches!(*doc.data(n), NodeData::Element { name, .. } if Some(name) == self.table));
            if let Some(t) = table {
                if let Some(d) = attr(self.padding, t).and_then(dimension) {
                    out.push_str(&format!("padding:{d};"));
                }
                if attr(self.border, t).is_some_and(|v| v.trim().is_empty() || number(v).is_some_and(|n| n > 0)) {
                    out.push_str(if attr(self.border_color, t).is_some() { "border-width:1px;border-style:solid;" } else { "border-width:1px;border-style:inset;" });
                }
            }
        } else if Some(name) == self.tr || self.group.contains(&Some(name)) {
            color(&mut out);
            align(&mut out, attr(self.align, node));
            valign(&mut out, attr(self.valign, node));
        } else if self.col.contains(&Some(name)) {
            size(&mut out, "width", attr(self.width, node));
        } else if Some(name) == self.img {
            // Spacer images size the cells of old pages.
            size(&mut out, "width", attr(self.width, node));
            size(&mut out, "height", attr(self.height, node));
            // A picture: its ratio sizes the missing side. Layout takes its own size when `width` is `auto`.
            if let Some((w, h, px)) = doc.image(node) {
                match px.own() {
                    None => out.push_str(&format!("aspect-ratio:auto {w}/{h};")),
                    Some(own) if own.ratio > 0.0 => out.push_str(&format!("aspect-ratio:auto {};", own.ratio)),
                    _ => {}
                }
            }
        } else if Some(name) == self.iframe {
            // A replaced element: 300 by 150 with no attribute (HTML, "Rendering", "Embedded content").
            let side = |n, def: &str| attr(n, node).and_then(dimension).unwrap_or_else(|| def.into());
            out.push_str(&format!("width:{};height:{};", side(self.width, "300px"), side(self.height, "150px")));
            if attr(self.frame_border, node).is_some_and(|v| v.eq_ignore_ascii_case("no") || number(v).unwrap_or(0) == 0) {
                out.push_str("border-width:0;");
            }
        } else if Some(name) == self.br {
            match attr(self.clear, node).map(str::to_ascii_lowercase).as_deref() {
                Some(v @ ("left" | "right")) => out.push_str(&format!("clear:{v};")),
                Some("all" | "both") => out.push_str("clear:both;"),
                _ => {}
            }
        } else if Some(name) == self.hr {
            size(&mut out, "width", attr(self.width, node));
            match attr(self.align, node).map(str::to_ascii_lowercase).as_deref() {
                Some("left") => out.push_str("margin-left:0;margin-right:auto;"),
                Some("right") => out.push_str("margin-left:auto;margin-right:0;"),
                _ => {}
            }
            let color = attr(self.color, node).and_then(legacy_color).or_else(|| attr(self.noshade, node).map(|_| "gray".into()));
            if let Some(c) = color {
                out.push_str(&format!("border-style:solid;border-color:{c};background-color:{c};"));
            }
            // The size has the border of 1 px on both sides in it.
            match attr(self.size, node).and_then(number) {
                Some(0 | 1) => out.push_str("border-bottom-width:0;"),
                Some(n) => out.push_str(&format!("height:{}px;", n - 2)),
                None => {}
            }
        } else if Some(name) == self.font {
            if let Some(c) = attr(self.color, node).and_then(legacy_color) {
                out.push_str(&format!("color:{c};"));
            }
            if let Some(s) = attr(self.size, node).and_then(font_size) {
                out.push_str(&format!("font-size:{s};"));
            }
            if let Some(f) = attr(self.face, node).filter(|f| !f.contains([';', '{', '}', '!', '\\'])) {
                out.push_str(&format!("font-family:{f};"));
            }
        } else if Some(name) == self.form {
            out.push_str("margin-bottom:1em;");
        } else if divs {
            align(&mut out, attr(self.align, node));
        } else if Some(name) == self.canvas {
            // The size of the bitmap is the size of the box (HTML, "the canvas element"): 300 by 150 by default. The height follows the
            // ratio, so an author `width` keeps the shape.
            let side = |n, def| attr(n, node).and_then(number).unwrap_or(def);
            let (w, h) = (side(self.width, 300), side(self.height, 150));
            out.push_str(&format!("width:{w}px;aspect-ratio:auto {w}/{h};"));
        }
        if self.spaced_names.may_have(name) && self.spaced.contains(&Some(name)) {
            self.quirky(doc, node, &mut out);
        }
        if hidden {
            out.push_str("display:none;");
        }
        (!out.is_empty()).then_some(out)
    }
}

/// The start of the hint of an `<svg>` with a `viewBox` and no `width` or `height` attribute: its width fills the container. The cascade
/// drops this width when a rule gives the `<svg>` a height: then the width is `auto` and comes from the height and the ratio (Chrome).
/// The custom property is only the mark: the hint sets no custom property.
pub(crate) const SVG_FILL: &str = "--svg-fill:1;width:100%;";

impl Hints {
    /// Quirks mode: the first element of a cell or of the body has no margin above it, and the last one of a cell has none below it
    /// (HTML, "Rendering", "Margin collapsing quirks").
    #[cold]
    fn quirky(&self, doc: &Document, node: NodeId, out: &mut String) {
        let Some(NodeData::Element { name, .. }) = doc.parent(node).map(|p| *doc.data(p)) else { return };
        let cell = Some(name) == self.td || Some(name) == self.th;
        // Only white space and comments up to the edge of the parent.
        let edge = |go: fn(&Document, NodeId) -> Option<NodeId>| {
            std::iter::successors(go(doc, node), |&n| go(doc, n)).all(|n| match doc.data(n) {
                &NodeData::Text(t) => doc.text(t).trim_ascii().is_empty(),
                NodeData::Element { .. } => false,
                _ => true,
            })
        };
        if (cell || Some(name) == self.body) && edge(Document::prev_sibling) {
            out.push_str("margin-top:0;");
        }
        if cell && edge(Document::next_sibling) {
            out.push_str("margin-bottom:0;");
        }
    }

    /// The size of an `<svg>` from `width`, `height` and `viewBox` (SVG 2, "sizing"): 300 by 150 with no attribute, the width of the container with a `viewBox` alone. A missing side comes
    /// from the other side and the ratio of the `viewBox`, so the box has that ratio. A `%` side is of the containing block.
    fn svg_size(&self, doc: &Document, node: NodeId, out: &mut String) {
        let attr = |n: Option<Atom>| n.and_then(|n| doc.attr(node, n));
        let (w, h) = (attr(self.width).and_then(svg_length), attr(self.height).and_then(svg_length));
        let ratio = attr(self.view_box).and_then(|v| {
            let mut n = v.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| t.parse::<f32>().ok());
            let (_, _, w, h) = (n.next()??, n.next()??, n.next()??, n.next()??);
            (n.next().is_none() && w > 0.0 && h > 0.0).then_some((w, h))
        });
        match (w, h, ratio) {
            (Some(w), Some(h), _) => out.push_str(&format!("width:{w};height:{h};")),
            (Some(w), None, Some(_)) => out.push_str(&format!("width:{w};")),
            (None, Some(h), Some((vw, vh))) if h.ends_with("px") => {
                let px: f32 = h.trim_end_matches("px").parse().unwrap_or(0.0);
                out.push_str(&format!("width:{}px;height:{h};", px * vw / vh));
            }
            (None, Some(h), Some(_)) if !h.ends_with('%') => out.push_str(&format!("height:{h};")),
            (None, None, Some(_)) => out.push_str(SVG_FILL),
            (w, h, _) => out.push_str(&format!("width:{};height:{};", w.as_deref().unwrap_or("300px"), h.as_deref().unwrap_or("150px"))),
        }
        if let Some((vw, vh)) = ratio {
            out.push_str(&format!("aspect-ratio:auto {vw}/{vh};"));
        }
    }

    /// `fill` and `stroke` as attributes. A value that is not a color or `none` is dropped by the parser of the declaration.
    fn paint(&self, doc: &Document, node: NodeId, out: &mut String) {
        for (name, property) in [(self.fill, "fill"), (self.stroke, "stroke")] {
            if let Some(v) = name.and_then(|n| doc.attr(node, n)).filter(|v| !v.contains([';', '{', '}', '!'])) {
                out.push_str(&format!("{property}:{v};"));
            }
        }
        // The font of a `text`, also from the `svg` or a `g` above it, and the `overflow` of an `svg`. A bare number is in pixels.
        for (name, property) in self.plain.iter().zip(["font-size", "font-family", "font-weight", "overflow"]) {
            if let Some(v) = name.and_then(|n| doc.attr(node, n)).filter(|v| !v.contains([';', '{', '}', '!'])) {
                let px = property == "font-size" && v.trim().parse::<f32>().is_ok_and(f32::is_finite);
                out.push_str(&format!("{property}:{}{};", v.trim(), if px { "px" } else { "" }));
            }
        }
    }
}

/// The CSS color of a `bgcolor`: a name, or 3 or 6 hex digits with or without the `#`. The other old forms give no color (a gap).
fn legacy_color(v: &str) -> Option<String> {
    let v = v.trim();
    let hex = v.strip_prefix('#').unwrap_or(v);
    if matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(format!("#{hex}"));
    }
    (!v.is_empty() && !v.eq_ignore_ascii_case("transparent") && v.bytes().all(|b| b.is_ascii_alphabetic())).then(|| v.to_string())
}

/// The `size` of a `<font>`: 1 to 7, or a step from 3 with a sign (HTML, "rules for parsing a legacy font size").
fn font_size(v: &str) -> Option<&'static str> {
    let v = v.trim_start();
    let (step, digits) = match v.as_bytes().first()? {
        b'+' => (1, &v[1..]),
        b'-' => (-1, &v[1..]),
        _ => (0, v),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let n = digits.get(..end).filter(|d| !d.is_empty())?.parse::<i32>().unwrap_or(7).min(10);
    let n = if step == 0 { n } else { 3 + step * n };
    Some(["x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"][n.clamp(1, 7) as usize - 1])
}

/// A whole number at the start of an attribute value (`"3"`, `" 12px"`): `None` if there is none.
fn number(v: &str) -> Option<u32> {
    let v = v.trim_start();
    let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    v[..end].parse().ok()
}

/// A length from an attribute (HTML "rules for parsing dimension values"): `85%` and `100` (pixels). A number with
/// a fraction is kept. Other text after the number is ignored, as `100px` is 100.
fn dimension(v: &str) -> Option<String> {
    let v = v.trim_start();
    let digits = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f32 = v[..digits].parse().ok().filter(|n: &f32| n.is_finite())?;
    Some(if v[digits..].starts_with('%') { format!("{n}%") } else { format!("{n}px") })
}

/// A length from the `width` or `height` of an `<svg>`: a CSS length (SVG 2, "geometry properties"), so `1em` is the font
/// size. A number alone is in pixels. Other text after the number is read as an HTML dimension, as before.
fn svg_length(v: &str) -> Option<String> {
    let t = v.trim().to_ascii_lowercase();
    let digits = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    const UNITS: [&str; 15] = ["px", "em", "rem", "ex", "ch", "vw", "vh", "vmin", "vmax", "cm", "mm", "q", "in", "pt", "pc"];
    match t[..digits].parse::<f32>() {
        Ok(n) if n.is_finite() && UNITS.contains(&&t[digits..]) => Some(format!("{n}{}", &t[digits..])),
        _ => dimension(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bare_html::tree::parse;

    /// The hint of the element with this `id`, in a page with a doctype (no quirks mode).
    fn hint(html: &str, id: &str) -> Option<String> {
        let doc = parse(&format!("<!DOCTYPE html>{html}"));
        let hints = Hints::new(&doc)?;
        let mut stack = vec![doc.root()];
        while let Some(n) = stack.pop() {
            if doc.attr(n, Atom::ID) == Some(id) {
                return hints.of(&doc, n);
            }
            stack.extend(doc.children(n));
        }
        panic!("no element {id}")
    }

    #[test]
    fn bgcolor_colors_a_table_a_row_and_a_cell() {
        assert_eq!(hint("<table id=t bgcolor=#ff6600>", "t").unwrap(), "background-color:#ff6600;");
        assert_eq!(hint("<table><tr id=r bgcolor=ff6600><td>", "r").unwrap(), "background-color:#ff6600;");
        assert_eq!(hint("<table><tr><td id=c bgcolor=Red>", "c").unwrap(), "background-color:Red;");
        assert_eq!(hint("<table><tr><td id=c bgcolor='red;color:blue'>", "c"), None);
    }

    #[test]
    fn table_attributes() {
        let t = hint("<table id=t width=85% cellspacing=3 border=2 align=center>", "t").unwrap();
        assert_eq!(t, "width:85%;border-spacing:3px;border-width:2px;border-style:outset;margin-left:auto;margin-right:auto;");
        assert_eq!(hint("<table id=t width=300 height=50 align=right border>", "t").unwrap(), "width:300px;height:50px;border-width:1px;border-style:outset;float:right;");
        // `border=0` and a word are no border. A page with no hint attribute has none.
        assert_eq!(hint("<table id=t border=0 cellspacing=x>", "t"), None);
        assert_eq!(hint("<table id=t>", "t"), None);
    }

    #[test]
    fn cell_attributes_and_the_table_around() {
        let html = "<table cellpadding=4 border=1><tbody><tr><td id=c width=50 valign=top align=right nowrap>x</td><th id=h>y</table>";
        assert_eq!(hint(html, "c").unwrap(), "width:50px;text-align:-webkit-right;vertical-align:top;white-space:nowrap;padding:4px;border-width:1px;border-style:inset;");
        assert_eq!(hint(html, "h").unwrap(), "padding:4px;border-width:1px;border-style:inset;");
        // A table with no attribute gives no hint to its cells.
        assert_eq!(hint("<table><tr><td id=c>x</table>", "c"), None);
        // A table inside a cell: the cells inside read their own table.
        let html = "<table cellpadding=9><tr><td><table><tr><td id=c>x</table></table>";
        assert_eq!(hint(html, "c"), None);
    }

    #[test]
    fn an_iframe_gives_its_size_and_defaults_to_300_by_150() {
        assert_eq!(hint("<iframe id=f width=300 height=200></iframe>", "f").unwrap(), "width:300px;height:200px;");
        assert_eq!(hint("<iframe id=f width=50% height=80></iframe>", "f").unwrap(), "width:50%;height:80px;");
        assert_eq!(hint("<iframe id=f></iframe>", "f").unwrap(), "width:300px;height:150px;");
        assert_eq!(hint("<iframe id=f width=100></iframe>", "f").unwrap(), "width:100px;height:150px;");
    }

    #[test]
    fn a_picture_gives_its_ratio() {
        let h = |html: &str, pic: Option<(u32, u32)>| {
            let mut doc = parse(html);
            let mut stack = vec![doc.root()];
            let img = loop {
                let n = stack.pop().unwrap();
                if doc.element_name(n) == "img" && matches!(doc.data(n), NodeData::Element { .. }) {
                    break n;
                }
                stack.extend(doc.children(n));
            };
            if let Some((w, h)) = pic {
                doc.set_image(img, Some((w, h, vec![0; (w * h) as usize].into())));
            }
            Hints::new(&doc).and_then(|hints| hints.of(&doc, img))
        };
        // No picture: only the attributes. The browser always hinted an `img`: its sheet made the `table` atom for every page.
        assert_eq!(h("<table></table><img width=5 height=6>", None), Some("width:5px;height:6px;".into()));
        assert_eq!(h("<img width=5 height=6>", None), Some("width:5px;height:6px;".into()));
        assert_eq!(h("<img>", Some((20, 10))), Some("aspect-ratio:auto 20/10;".into()));
        assert_eq!(h("<img width=40>", Some((20, 10))), Some("width:40px;aspect-ratio:auto 20/10;".into()));
        assert_eq!(h("<img height=30>", Some((20, 10))), Some("height:30px;aspect-ratio:auto 20/10;".into()));
        assert_eq!(h("<img width=5 height=6>", Some((20, 10))), Some("width:5px;height:6px;aspect-ratio:auto 20/10;".into()));
    }

    #[test]
    fn an_svg_gets_its_size_and_paint_from_attributes() {
        let h = |html: &str| hint(html, "s").unwrap_or_default();
        assert_eq!(h("<svg id=s width=24 height=24 viewBox='0 0 24 24' fill=none stroke=currentColor>"), "width:24px;height:24px;aspect-ratio:auto 24/24;fill:none;stroke:currentColor;");
        // No attribute: 300 by 150. A viewBox alone: the width of the box. One side and a viewBox: the other side follows the ratio.
        assert_eq!(h("<svg id=s>"), "width:300px;height:150px;");
        assert_eq!(h("<svg id=s viewBox='0 0 20 10'>"), "--svg-fill:1;width:100%;aspect-ratio:auto 20/10;");
        assert_eq!(h("<svg id=s viewBox='0,0,20,10' width=40>"), "width:40px;aspect-ratio:auto 20/10;");
        assert_eq!(h("<svg id=s viewBox='0 0 20 10' height=40>"), "width:80px;height:40px;aspect-ratio:auto 20/10;");
        // A view box with a zero side, or with text in it, is no ratio.
        assert_eq!(h("<svg id=s viewBox='0 0 0 10' width=60>"), "width:60px;height:150px;");
        assert_eq!(h("<svg id=s viewBox='0 0 x 10' width=60>"), "width:60px;height:150px;");
        // The shapes give `fill` and `stroke`. A value that could end the declaration is dropped.
        assert_eq!(h("<svg><path id=s fill=red stroke=#00f d='M0 0'>"), "fill:red;stroke:#00f;display:none;");
        assert_eq!(h("<svg><path id=s fill='red;width:5px'>"), "display:none;");
        // Children of an `svg` or a `g` have no box, except a `g`.
        assert_eq!(h("<svg><g id=s fill=red>"), "fill:red;");
        assert_eq!(h("<svg><g><text id=s>"), "display:none;");
        assert_eq!(h("<svg><defs id=s>"), "");
        assert_eq!(h("<svg><defs><marker><path id=s>"), "display:none;");
        // A page with no `<table>` and no `<svg>` has no hints.
        assert!(Hints::new(&parse("<!doctype html><p id=s>")).is_none());
    }

    #[test]
    fn a_font_gives_color_size_and_face() {
        let font = |a: &str| hint(&format!("<font id=x {a}>t</font>"), "x");
        assert_eq!(font("color=red size=1 face='Verdana, sans-serif'").as_deref(), Some("color:red;font-size:x-small;font-family:Verdana, sans-serif;"));
        assert_eq!(font("size=+1").as_deref(), Some("font-size:large;"));
        assert_eq!(font("size=-9").as_deref(), Some("font-size:x-small;"));
        assert_eq!(font("size=12px").as_deref(), Some("font-size:xxx-large;"));
        assert_eq!(font("size=x face='a;color:red'"), None);
    }

    #[test]
    fn rows_and_columns() {
        assert_eq!(hint("<table><tr id=r valign=bottom align=middle><td>", "r").unwrap(), "text-align:center;vertical-align:bottom;");
        assert_eq!(hint("<table><colgroup><col id=c width=40>", "c").unwrap(), "width:40px;");
        assert_eq!(dimension(" 12.5px"), Some("12.5px".into()));
        assert_eq!(dimension("abc"), None);
    }
}
