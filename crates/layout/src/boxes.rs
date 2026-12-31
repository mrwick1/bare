//! Boxes: which box each node of the DOM makes. This is the "box tree" (Chrome: the layout tree, Firefox: the frame tree).
//!
//! The DOM and the boxes are not the same tree:
//! - `display: none` makes no box, and nothing inside it does. `head`, `script` and `style` are `display: none`.
//!   (`visibility: hidden` still makes a box: it takes space, it is only not painted.)
//! - A block that holds blocks and text, like `<div>text<p>para</p>more</div>`, gets a box with no element for each
//!   run of text: an "anonymous block box". CSS needs this so that a block holds either only blocks or only lines.
//!   The `div` above holds three blocks: anonymous ("text"), `p`, anonymous ("more").
//! - Spaces and newlines between two blocks make no box. `<div>\n  <p>a</p>\n  <p>b</p>\n</div>` has the text
//!   "\n  " three times, and it would make three empty anonymous blocks. Most pages are full of this text.
//! - A list item gets one more box: the marker (`•` or `1.`).
//! - A `<span>` that runs over two lines makes two pieces. That happens in layout (`inline.rs`), not here.
//!
//! How real browsers keep the box tree:
//! - Chrome: a `LayoutObject` for each box, a C++ object on the heap with pointers to its parent and siblings. Layout
//!   (LayoutNG) reads it and writes a second tree, the immutable "fragment tree", with the sizes and places.
//! - Firefox: an `nsIFrame` for each box, with the sizes and places in the same object. Text runs are cached on it.
//! - Servo (layout 2020) and Ladybird: a box tree built in a first pass, then a fragment tree.
//!
//! All of them store the box tree. It costs memory: Chrome uses about 1.6 KB for each element for style and layout
//! (`docs/internal/resources.md`), and the layout objects are most of it.
//!
//! Our choice: we do not store a box tree at all. The rules above are functions that layout calls while it walks the
//! DOM: `kind` says what box a node makes, and `children` gives the child boxes of a block, with the anonymous blocks
//! as runs of DOM siblings (`Child::Lines(first, last)`). Layout writes only its result, the fragments.
//! - Gain: no memory and no time for a second tree. A box tree of 200,000 boxes at 20 bytes each would be 4 MB, and a
//!   pass over the whole DOM to build it.
//! - Cost: the rules run again on each layout. They are cheap (a style lookup and a few compares for each node), and
//!   `children` reads each child twice. When the page changes (JavaScript, module 9), browsers keep the box tree to
//!   update only a part of it. We can keep the results of layout for each node in a side table instead, like `Styles`
//!   keeps a style for each node.
//!
//! Comments compare Rust with JavaScript, because you know JS.

use crate::font::Metrics;
use bare_css::rare::groups;
use std::borrow::Cow;
use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::values::{Keyword, Property, Value};
use bare_html::dom::{Atom, Document, NodeData, NodeId};

/// What box a node makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// No box: `display: none`, a comment, a doctype.
    None,
    /// A block: it holds blocks, or lines. `display: block`, `table`, `flex`, `grid` and the parts of a table (`table.rs`
    /// lays out the parts that sit in a table).
    Block,
    /// A block with a marker in front: `display: list-item` (`li`).
    ListItem,
    /// An inline box: its content flows in the lines of the block around it (`span`, `a`, `b`).
    Inline,
    /// An inline box that is one unit on the line, with a block inside: `inline-block`, `button`, `img`.
    /// It is never cut across two lines. CSS calls it an "atomic inline".
    Atomic,
    /// `float: left` or `right`: out of the normal flow, at the side of the block (`floats.rs`). Inside it is a block
    /// with its own block formatting context, like an inline-block.
    Float,
    /// `position: absolute` or `fixed`: out of the flow, placed in its containing block (`block::out_of_flow`). It
    /// leaves a "static position" in the flow, where it would be with `position: static`. Inside it is a block with its
    /// own block formatting context.
    OutOfFlow,
    /// A text node.
    Text,
    /// `display: contents`: no box. Its children take its place in the box tree (CSS Display 3). The walks of layout
    /// (`Tree::box_first`, `box_next`) go into it and never give it.
    Contents,
    /// `<br>`: the line ends here.
    Break,
}

impl Kind {
    /// Does it sit in a line (an inline-level box), and not in a stack of blocks?
    pub fn is_inline(self) -> bool {
        matches!(self, Kind::Inline | Kind::Atomic | Kind::Text | Kind::Break | Kind::Float | Kind::OutOfFlow)
        // A float counts here: it goes with the inline content next to it, so text around it stays in one run of lines.
    }

    /// Is it a block in a stack of blocks (a block-level box)?
    pub fn is_block(self) -> bool {
        matches!(self, Kind::Block | Kind::ListItem)
    }
}

/// What layout needs to make boxes: the DOM, the styles, and the names that it tests. Make it once for each layout.
/// `Copy`: it holds only references and numbers, so a copy is cheap.
#[derive(Clone, Copy)]
pub struct Tree<'a> {
    pub doc: &'a Document,
    pub styles: &'a Styles,
    /// The root element.
    top: Option<NodeId>,
    // A `&'a` is a reference that must not outlive `'a`: the `Tree` cannot live longer than the DOM and the styles.
    // JS has no such rule: the garbage collector keeps the objects alive.
    br: Option<Atom>,
    wbr: Option<Atom>,
    /// `svg`: a replaced element is an atomic inline, also with `display: inline`.
    svg: Option<Atom>,
    ol: Option<Atom>,
    start: Option<Atom>,
    value: Option<Atom>,
    body: Option<Atom>,
    details: Option<Atom>,
    open: Option<Atom>,
    summary: Option<Atom>,
    editable: Option<Atom>,
    /// The atoms of the form controls (`controls.rs`).
    pub controls: crate::controls::Atoms,
    /// Does some element have `display: contents`? Else the walks are the walks of the flat tree.
    pub(crate) contents: bool,
    /// Does some element have a `::first-letter` or a `::first-line`?
    pub split: bool,
    /// Quirks mode or limited quirks mode: a line has no strut.
    pub quirks: bool,
    /// The groups of rare properties (`rare::groups`) that some element has. A page without a group pays one test, and reads no style for it.
    pub used: u32,
    // The atoms of these names, if the page has them. A page with no `<br>` has no atom for `br`.
}

/// How tall the capital letters of the built-in fonts are, for a font size of 1.
const CAPITAL: f32 = 0.714;

/// A letter with `initial-letter`: its font, the font and the height of the lines around it, how many of them it is tall, and how many it sinks.
#[derive(Clone, Copy)]
pub struct Initial {
    pub m: Metrics,
    pub around: Metrics,
    pub line: f32,
    pub size: f32,
    pub sink: f32,
}

impl<'a> Tree<'a> {
    pub fn new(doc: &'a Document, styles: &'a Styles) -> Tree<'a> {
        let top = doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. }));
        Tree { doc, styles, top, br: doc.find_atom("br"), wbr: doc.find_atom("wbr"), svg: doc.find_atom("svg"), ol: doc.find_atom("ol"), start: doc.find_atom("start"), value: doc.find_atom("value"), body: doc.find_atom("body"), details: doc.find_atom("details"), open: doc.find_atom("open"), summary: doc.find_atom("summary"), editable: doc.find_atom("contenteditable"), controls: crate::controls::Atoms::new(doc), contents: styles.contents(), split: styles.split(), quirks: doc.mode() != bare_html::doctype::Mode::Standards, used: styles.groups() }
    }

    /// A line may break at a `<wbr>`.
    #[inline(always)]
    pub fn is_wbr(&self, node: NodeId) -> bool {
        self.wbr.is_some() && matches!(self.doc.data(node), NodeData::Element { name, .. } if Some(*name) == self.wbr)
    }

    /// Is the text of an inline box shaped alone (`unicode-bidi` is not `normal`)? The elements that the UA style sheet of Chrome isolates do
    /// not have the property in ours.
    #[cold]
    #[inline(never)]
    pub fn isolates(&self, node: NodeId) -> bool {
        let NodeData::Element { name, .. } = self.doc.data(node) else { return false };
        matches!(
            self.doc.atom_str(*name),
            "address" | "article" | "aside" | "bdi" | "bdo" | "blockquote" | "caption" | "center" | "col" | "colgroup" | "dd" | "dir" | "div" | "dl" | "dt" | "figcaption" | "figure"
                | "footer" | "form" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "hgroup" | "hr" | "legend" | "li" | "listing" | "main" | "menu" | "nav" | "ol" | "output"
                | "p" | "plaintext" | "pre" | "search" | "section" | "summary" | "table" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" | "ul" | "xmp"
        ) || self.doc.find_atom("dir").is_some_and(|a| self.doc.attr(node, a).is_some())
            || self.style(node).pictures().find(Property::UnicodeBidi).is_some_and(|v| v != Value::Keyword(Keyword::Normal))
    }

    /// The `html` element: the root of the boxes. `None` if it is not shown.
    pub fn root(&self) -> Option<NodeId> {
        let html = self.doc.children(self.doc.root()).find(|&n| matches!(self.doc.data(n), NodeData::Element { .. }))?;
        (self.kind(html) != Kind::None).then_some(html)
    }

    /// Is `node` an editing host whose parent is not editable (Blink `IsRootEditableElement`)?
    pub fn editing_root(&self, node: NodeId) -> bool {
        let Some(a) = self.editable else { return false };
        let on = |e| self.doc.attr(e, a).map(|v| matches!(v.to_ascii_lowercase().as_str(), "" | "true" | "plaintext-only"));
        on(node) == Some(true) && std::iter::successors(self.doc.parent(node), |&e| self.doc.parent(e)).find_map(on) != Some(true)
    }

    /// The style of a box: of the element, or of the parent element for a text node. An anonymous block has the style of
    /// its parent block too (it inherits, and it has no margin, border or padding: layout knows that).
    pub fn style(&self, node: NodeId) -> &'a ComputedStyle {
        let element = match self.doc.data(node) {
            NodeData::Element { .. } => node,
            _ => self.doc.flat_parent(node).expect("a text node has a parent"),
        };
        self.styles.style(element).expect("layout only asks for the style of a box")
    }

    /// The style of the text of `node` that starts at byte `at`: `::first-letter` changes it for the first letter.
    #[inline(always)]
    pub fn text_style(&self, node: NodeId, at: u32) -> &'a ComputedStyle {
        if self.split
            && let Some((r, style)) = self.styles.letter(node)
            && r.contains(&at)
        {
            return style;
        }
        self.style(node)
    }

    /// The `initial-letter` of the `::first-letter` that has the byte `at` of the text `node`. `None` for any other text, and for `normal`.
    #[cold]
    pub fn initial_letter(&self, node: NodeId, at: u32) -> Option<Initial> {
        let (_, style) = self.styles.letter(node).filter(|(r, _)| r.contains(&at))?;
        let (size, sink) = match style.pictures().find(Property::InitialLetter)? {
            Value::Number(n) => (n, n.floor()),
            Value::Grid(i) => match self.styles.grid(i) {
                bare_css::grid::Grid::Rare(r) => match r.0[..] {
                    [ref n, bare_css::rare::Atom::Num(sink)] => (n.num()?, sink),
                    [ref n, ref w] => (n.num()?, if w.word() == "raise" { 1.0 } else { n.num()?.floor() }),
                    _ => return None,
                },
                _ => return None,
            },
            _ => return None,
        };
        // The lines of the block around the letter.
        let mut block = self.box_parent(node)?;
        while self.kind(block) == Kind::Inline {
            block = self.box_parent(block)?;
        }
        let own = self.style(block);
        let around = Metrics::of(own);
        let line = around.line_height(own);
        // The top of the letter is at the top of the capitals of the first line, and it stands on the baseline of the last one.
        let m = Metrics::new(((size - 1.0) * line + CAPITAL * around.size) / CAPITAL, crate::font::Face::of(style));
        Some(Initial { m, around, line, size, sink })
    }

    /// The style of `::first-line` for a text in `block`: `None` when the text has a style of its own, that wins.
    #[cold]
    pub fn line_style(&self, block: NodeId, node: NodeId) -> Option<&'a ComputedStyle> {
        let line = self.styles.generated(block, bare_css::selector::LINE)?;
        let (own, base) = (self.style(node), self.style(block));
        [Property::TextColor, Property::FontSize, Property::FontWeight, Property::FontFamily, Property::FontStyle].iter().all(|&p| own.get(p) == base.get(p)).then_some(line)
    }

    /// Is `node` content of a `details` with no `open` attribute that does not show? Only the first `summary` child shows (HTML, "the
    /// details and summary elements": the rest is in a slot with `content-visibility: hidden`). A page with no `details` pays one test.
    fn in_closed_details(&self, node: NodeId) -> bool {
        let Some(details) = self.details else { return false };
        let Some(parent) = self.doc.flat_parent(node) else { return false };
        let NodeData::Element { name, .. } = *self.doc.data(parent) else { return false };
        if name != details || self.doc.is_foreign(parent) || self.open.is_some_and(|o| self.doc.attr(parent, o).is_some()) {
            return false;
        }
        let is_summary = |n| matches!(*self.doc.data(n), NodeData::Element { name, .. } if Some(name) == self.summary);
        !(is_summary(node) && self.doc.flat_children(parent).find(|&c| is_summary(c)) == Some(node))
    }

    /// What box `node` makes.
    pub fn kind(&self, node: NodeId) -> Kind {
        match *self.doc.data(node) {
            NodeData::Text(_) if self.in_closed_details(node) => Kind::None,
            NodeData::Text(_) => Kind::Text,
            // The parent of a text node is shown, or layout would not be here.
            NodeData::Element { .. } if self.in_closed_details(node) => Kind::None,
            NodeData::Element { name, .. } => {
                let Some(style) = self.styles.style(node) else { return Kind::None };
                let Value::Keyword(display) = style.get(Property::Display) else { return Kind::Block };
                match display {
                    // A column and a column group make no box: they only give widths to the table (`table.rs`).
                    Keyword::None | Keyword::TableColumn | Keyword::TableColumnGroup => Kind::None,
                    _ if Some(node) == self.top => Kind::Block,
                    // An `svg` in an `svg` is a part of the drawing (`paint`), also with `display: block`.
                    _ if Some(name) == self.svg && self.doc.flat_parent(node).is_some_and(|p| self.doc.is_foreign(p)) => Kind::None,
                    // The unusual elements of CSS Display 3 (Appendix B) and the elements of SVG and MathML make no box with `contents`.
                    Keyword::Contents => self.contents_kind(node, name),
                    _ if matches!(style.get(Property::Position), Value::Keyword(Keyword::Absolute | Keyword::Fixed)) => Kind::OutOfFlow,
                    // A child of a flex or grid container is an item: a block, whatever its `display` and `float`
                    // ("blockified", CSS Display 3).
                    Keyword::ListItem if self.in_flex_or_grid(node) => Kind::ListItem,
                    _ if self.in_flex_or_grid(node) => Kind::Block,
                    // The root element is always a block, whatever its `display` (CSS Display 3: "blockify").
                    // `float` does nothing on a box that is out of the flow (CSS 2.1, 9.7).
                    _ if matches!(style.get(Property::Float), Value::Keyword(Keyword::Left | Keyword::Right)) => Kind::Float,
                    // A float is a block, whatever its `display`: a floated `<span>` too.
                    Keyword::Inline if Some(name) == self.br => Kind::Break,
                    // Fluent icons are `svg` with `display: inline`. The width and height of the `svg` count (CSS 2.1, 10.3.2).
                    Keyword::Inline if Some(name) == self.svg => Kind::Atomic,
                    Keyword::Inline => Kind::Inline,
                    Keyword::ListItem => Kind::ListItem,
                    Keyword::InlineBlock | Keyword::InlineFlex | Keyword::InlineGrid | Keyword::InlineTable => Kind::Atomic,
                    _ => Kind::Block,
                    // `block`, `table`, `flex`, `grid` and the table parts. The layout of the content depends on the display (`block::context`).
                }
            }
            _ => Kind::None,
        }
    }

    /// Is this text all spaces that CSS throws away? Only spaces, tabs and newlines, in a block with `white-space`
    /// `normal` or `nowrap` (`pre` and the others keep them). `\r` and `\x0c` are already gone: the HTML parser turns them into `\n`.
    pub fn is_collapsible_space(&self, text: NodeId) -> bool {
        matches!(self.style(text).get(Property::WhiteSpace), Value::Keyword(Keyword::Normal | Keyword::Nowrap)) && self.is_space(text)
    }

    /// Is this text only spaces? Such a run is no item of a flex or grid container, with any `white-space` (CSS Flexbox, 4).
    pub fn is_space(&self, text: NodeId) -> bool {
        let NodeData::Text(span) = *self.doc.data(text) else { return false };
        self.doc.text(span).bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n'))
    }

    /// The child boxes of a block, in order. See `Children`.
    pub fn children(&self, block: NodeId) -> Children<'_, 'a> {
        // A block holds lines if no child is a block (the common case for `p`, `h1`, `li`), else it holds blocks and
        // the runs of inline content between them become anonymous blocks. This needs one look at all the children first.
        let has_blocks = self.box_children(block).any(|c| self.kind(c).is_block());
        Children { tree: self, next: self.doc.flat_children(block).next(), has_blocks }
    }

    /// The first child of `parent` in the box tree: its first flat child, where a `display: contents` element is replaced by its
    /// own children. JS: like `firstChild`, but it looks through such elements.
    #[inline(always)]
    pub fn box_first(&self, parent: NodeId) -> Option<NodeId> {
        let first = self.doc.flat_children(parent).next();
        if !self.contents { return first; }
        self.settle(first?)
    }

    /// The next sibling of `node` in the box tree: its flat next sibling, with the same replacement. At the end of the children
    /// of a `display: contents` element, the walk goes on after that element. It stops at the end of any other parent.
    #[inline(always)]
    pub fn box_next(&self, node: NodeId) -> Option<NodeId> {
        let next = self.doc.flat_next(node);
        if !self.contents { return next; }
        match next {
            Some(n) => self.settle(n),
            None => self.climb(node),
        }
    }

    /// The parent of `node` in the box tree: its flat parent, past the `display: contents` elements.
    #[inline(always)]
    pub fn box_parent(&self, node: NodeId) -> Option<NodeId> {
        let p = self.doc.flat_parent(node);
        if !self.contents { return p; }
        self.past_contents(p)
    }

    /// `p`, or its nearest flat ancestor that is not a contents element.
    #[cold]
    #[inline(never)]
    fn past_contents(&self, mut p: Option<NodeId>) -> Option<NodeId> {
        while let Some(x) = p.filter(|&x| self.kind(x) == Kind::Contents) {
            p = self.doc.flat_parent(x);
        }
        p
    }

    /// The kind of an element with `display: contents`.
    #[cold]
    #[inline(never)]
    fn contents_kind(&self, node: NodeId, name: Atom) -> Kind {
        if self.doc.is_foreign(node) || unboxable(self.doc.atom_str(name)) { Kind::None } else { Kind::Contents }
    }

    /// The children of `parent` in the box tree (`box_first`, then `box_next`). With no contents element on the page, the
    /// iterator of the flat tree: it steps with less work than `flat_next`.
    #[inline(always)]
    pub fn box_children(&self, parent: NodeId) -> BoxChildren<'_, 'a> {
        if !self.contents {
            return BoxChildren::Flat(self.doc.flat_children(parent));
        }
        BoxChildren::Boxes(self, self.box_first(parent))
    }

    /// The next flat sibling of `node`, or at the end of the children of a contents element the node after that element. A
    /// contents element that this gives is not replaced: the caller enters it with `enter` when its `kind` says so. The hot
    /// walks (`Children`, `inline::Events`) use this pair: they test for a contents element once at the end of a list of
    /// siblings, not at each step.
    #[inline(always)]
    pub fn raw_next(&self, node: NodeId) -> Option<NodeId> {
        match self.doc.flat_next(node) {
            Some(n) => Some(n),
            None if self.contents => self.climb_raw(node),
            None => None,
        }
    }

    /// The node after the contents element `node` has been entered: its first flat child, or `raw_next` when it is empty.
    #[cold]
    #[inline(never)]
    pub fn enter(&self, node: NodeId) -> Option<NodeId> {
        self.doc.flat_children(node).next().or_else(|| self.raw_next(node))
    }

    /// `climb` without the replacement of a contents element.
    #[cold]
    #[inline(never)]
    fn climb_raw(&self, mut node: NodeId) -> Option<NodeId> {
        loop {
            let p = self.doc.flat_parent(node)?;
            if self.kind(p) != Kind::Contents {
                return None;
            }
            match self.doc.flat_next(p) {
                Some(n) => return Some(n),
                None => node = p,
            }
        }
    }

    /// `at` if it is not a contents element, else the first node in it (or after it, if it is empty) that is not one.
    #[inline(never)]
    fn settle(&self, mut at: NodeId) -> Option<NodeId> {
        while self.kind(at) == Kind::Contents {
            at = match self.doc.flat_children(at).next().or_else(|| self.doc.flat_next(at)) {
                Some(n) => n,
                None => return self.climb(at),
            };
        }
        Some(at)
    }

    /// After the last child `node` of its parent: if the parent is a contents element, the node after the parent (again if that
    /// one is the last), else nothing.
    #[inline(never)]
    fn climb(&self, mut node: NodeId) -> Option<NodeId> {
        loop {
            let p = self.doc.flat_parent(node)?;
            if self.kind(p) != Kind::Contents {
                return None;
            }
            match self.doc.flat_next(p) {
                Some(n) => return self.settle(n),
                None => node = p,
            }
        }
    }

    /// How thick the scrollbars of `node` are (`scrollbar-width`). `none` gives 0: the box scrolls with no bar, and the bar takes no room.
    pub fn bar(&self, node: NodeId) -> f32 {
        crate::scroll::thickness(self.style(node))
    }

    /// The `overflow-x` and `overflow-y` of a block, as layout uses them. The root element gives its values to the window,
    /// and so does the first `body` if the root has `visible` (CSS Overflow 3, 3.3). Those two are then `visible`
    /// themselves: `body { overflow: hidden }` stops the page from scrolling, and the body is not a scroll container.
    pub fn overflow(&self, node: NodeId) -> (Keyword, Keyword) {
        let get = |n| {
            let s = self.style(n);
            let k = |p| match s.get(p) {
                Value::Keyword(k) => k,
                _ => Keyword::Visible,
            };
            (k(Property::OverflowX), k(Property::OverflowY))
        };
        let visible = (Keyword::Visible, Keyword::Visible);
        // Nearly all boxes: the rest of the rules only turn another value into this one.
        let own = get(node);
        if own == visible && self.used & groups::LAYOUT == 0 {
            return visible;
        }
        let Some(parent) = self.doc.flat_parent(node) else { return visible };
        if parent == self.doc.root() {
            return visible;
        }
        let is = |n, wanted| matches!(*self.doc.data(n), NodeData::Element { name, .. } if Some(name) == wanted);
        // The drawing of an `<svg>` cuts itself (`paint`): the box never scrolls.
        if is(node, self.svg) {
            return visible;
        }
        let is_body = |n| is(n, self.body);
        if is_body(node) && self.doc.parent(parent) == Some(self.doc.root()) && get(parent) == visible && self.doc.children(parent).find(|&c| is_body(c)) == Some(node) {
            return visible;
        }
        let style = self.style(node);
        if style.has(groups::LAYOUT) && own == visible && crate::columns::cuts(self.styles, style) {
            return (Keyword::Clip, Keyword::Clip);
        }
        own
    }

    /// Is this element a flex or a grid container? Its children are then items, not blocks or inlines.
    pub fn is_flex_or_grid(&self, node: Option<NodeId>) -> bool {
        let Some(node) = node else { return false };
        let Some(style) = self.styles.style(node) else { return false };
        matches!(style.get(Property::Display), Value::Keyword(Keyword::Flex | Keyword::InlineFlex | Keyword::Grid | Keyword::InlineGrid))
    }

    /// `is_flex_or_grid` of the box parent of `node`, for `kind`. A contents parent is found from its `display`, which is
    /// read anyway, so a page with no contents element pays no extra test. Inlined: `is_flex_or_grid` stays a leaf function.
    #[inline(always)]
    fn in_flex_or_grid(&self, node: NodeId) -> bool {
        let Some(p) = self.doc.flat_parent(node) else { return false };
        let Some(style) = self.styles.style(p) else { return false };
        match style.get(Property::Display) {
            Value::Keyword(Keyword::Flex | Keyword::InlineFlex | Keyword::Grid | Keyword::InlineGrid) => true,
            Value::Keyword(Keyword::Contents) => self.contents_in_flex_or_grid(p),
            _ => false,
        }
    }

    #[cold]
    #[inline(never)]
    fn contents_in_flex_or_grid(&self, node: NodeId) -> bool {
        self.kind(node) == Kind::Contents && self.in_flex_or_grid(node)
    }

    /// The `position` of a box.
    pub fn position(&self, node: NodeId) -> Keyword {
        match self.style(node).get(Property::Position) {
            Value::Keyword(k) => k,
            _ => Keyword::Static,
        }
    }

    /// Is this block a scroll container: does it hide or scroll what does not fit? `clip` hides it too, but it is not one.
    pub fn scrolls(&self, node: NodeId) -> bool {
        matches!(self.overflow(node).0, Keyword::Hidden | Keyword::Scroll | Keyword::Auto)
    }

    /// The number of a list item in its list, for its marker. Call it for the list items of one parent in order, with one
    /// `Counter` for that parent.
    pub fn list_number(&self, counter: &mut Counter, item: NodeId) -> i32 {
        // `<li value=7>` sets the number, and the next items go on from it (HTML standard, "ordinal value").
        let set = self.value.and_then(|a| self.doc.attr(item, a)).and_then(|v| v.trim().parse::<i32>().ok());
        counter.next = match set {
            Some(v) => v,
            None => counter.next,
        };
        let n = counter.next;
        counter.next = n.saturating_add(1);
        n
    }

    /// A counter for the list items of `parent`. `<ol start=5>` starts at 5, other lists at 1.
    pub fn counter(&self, parent: NodeId) -> Counter {
        let is_ol = matches!(*self.doc.data(parent), NodeData::Element { name, .. } if Some(name) == self.ol);
        let start = self.start.filter(|_| is_ol).and_then(|a| self.doc.attr(parent, a)).and_then(|v| v.trim().parse::<i32>().ok());
        Counter { next: start.unwrap_or(1) }
    }
}

/// The next number for a list item. See `Tree::counter`. A counter for each parent, and no walk back over the siblings
/// for each item: a list of 100,000 items costs one step for each item, not 100,000.
pub struct Counter {
    next: i32,
}

/// The text of a list marker, with the space after it, as Chrome draws it: `• `, `◦ `, `▪ `, `3. `. `None` for
/// `list-style-type: none`.
pub fn marker_text(styles: &Styles, style: &ComputedStyle, number: i32) -> Option<Cow<'static, str>> {
    match style.get(Property::ListStyleType) {
        Value::Keyword(Keyword::None) => None,
        Value::Keyword(Keyword::Disc) => Some("\u{2022} ".into()),
        Value::Keyword(Keyword::Circle) => Some("\u{25e6} ".into()),
        Value::Keyword(Keyword::Square) => Some("\u{25aa} ".into()),
        Value::Keyword(Keyword::Decimal) => Some(format!("{number}. ").into()),
        v => Some(match bare_css::counters::style_name(styles, v) {
            Ok(name) if name.starts_with("disclosure") => format!("{} ", bare_css::counters::format(&name, number)).into(),
            Ok(name) => format!("{}. ", bare_css::counters::format(&name, number)).into(),
            Err(text) => text.to_string().into(),
        }),
    }
}

/// The marker of the list item `item`: its style (`::marker`) and its text. `None` when it has none.
pub fn marker_of<'a>(tree: &Tree<'a>, item: NodeId, number: i32) -> Option<(&'a ComputedStyle, Cow<'static, str>)> {
    let own = tree.style(item);
    let Some(style) = tree.styles.generated(item, bare_css::selector::MARKER) else { return Some((own, marker_text(tree.styles, own, number)?)) };
    let v = style.picture(Property::Content);
    let text = match v {
        Value::Keyword(Keyword::None) => return None,
        Value::Number(_) => {
            let attr = |name: &str| tree.doc.find_atom(name).and_then(|a| tree.doc.attr(item, a)).map(str::to_string);
            bare_css::content::text(v, &bare_css::content::Ask { attr: &attr, counter: &|_| vec![number], quotes: Some(bare_css::content::english()) }, &mut 0)?.into()
        }
        _ => marker_text(tree.styles, own, number)?,
    };
    Some((style, text))
}

/// A list marker that is a drawn shape, not a letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Disc,
    Circle,
    Square,
    Open,
    Closed,
}

impl Symbol {
    /// The shape of the marker of `item`. `None`: the marker is text, or a `content` of `::marker`.
    pub fn of(tree: &Tree, item: NodeId) -> Option<Symbol> {
        let symbol = match tree.style(item).get(Property::ListStyleType) {
            Value::Keyword(Keyword::Disc) => Symbol::Disc,
            Value::Keyword(Keyword::Circle) => Symbol::Circle,
            Value::Keyword(Keyword::Square) => Symbol::Square,
            Value::Keyword(Keyword::DisclosureOpen) => Symbol::Open,
            Value::Keyword(Keyword::DisclosureClosed) => Symbol::Closed,
            _ => return None,
        };
        let own = tree.styles.generated(item, bare_css::selector::MARKER).is_some_and(|s| matches!(s.picture(Property::Content), Value::Number(_) | Value::Keyword(Keyword::None)));
        (!own).then_some(symbol)
    }

    /// The box that is drawn, from the top left of the marker: x, y, and its side (`ListMarker::RelativeSymbolMarkerRect` in Chrome).
    pub fn ink(self, m: &crate::font::Metrics) -> (f32, f32, f32) {
        let ascent = m.ascent as i32;
        match self {
            Symbol::Open | Symbol::Closed => {
                let side = crate::font::lu(m.size * 0.66);
                (0.0, m.ascent - side, side)
            }
            _ => (1.0, (3 * (ascent - ascent * 2 / 3) / 2) as f32, ((ascent * 2 / 3 + 1) / 2) as f32),
        }
    }

    /// How wide the marker is, how far its left edge is from the text outside, and the room before and after it inside.
    pub(crate) fn room(self, m: &crate::font::Metrics) -> (f32, f32, (f32, f32)) {
        let side = self.ink(m).2;
        match self {
            Symbol::Open | Symbol::Closed => (side, side + 8.0, (0.0, crate::font::lu(0.4 * m.size))),
            _ => (side + 2.0, (m.ascent as i32 * 2 / 3) as f32 + 8.0, (-1.0, m.size)),
        }
    }
}

/// What `list-style-image` draws.
pub enum MarkerImage<'a> {
    Bitmap(&'a bare_html::dom::Bitmap),
    Gradient(&'a bare_css::gradient::Gradient),
}

/// The picture of `list-style-image` and its size, if it has one that is loaded.
pub fn marker_image<'a>(tree: &Tree<'a>, style: &ComputedStyle) -> Option<(MarkerImage<'a>, (u32, u32))> {
    let Value::Grid(g) = style.pictures().find(Property::ListStyleImage)? else { return None };
    match tree.styles.grid(g) {
        bare_css::grid::Grid::Rare(r) => match r.0[..] {
            [bare_css::rare::Atom::Url(id)] => tree.doc.marker_image(id).map(|b| (MarkerImage::Bitmap(b), (b.0, b.1))),
            // A picture with no size of its own is a square of half the ascent, as in Chrome.
            [bare_css::rare::Atom::Image(ref g)] => {
                let side = (crate::font::Metrics::of(style).ascent / 2.0).round().max(1.0) as u32;
                Some((MarkerImage::Gradient(g), (side, side)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The HTML elements that make no box with `display: contents` (CSS Display 3, Appendix B): their content is not their children.
/// The child boxes of a parent: see `Tree::box_children`.
pub enum BoxChildren<'t, 'a> {
    Flat(bare_html::dom::FlatChildren<'t>),
    Boxes(&'t Tree<'a>, Option<NodeId>),
}

impl Iterator for BoxChildren<'_, '_> {
    type Item = NodeId;

    #[inline(always)]
    fn next(&mut self) -> Option<NodeId> {
        match self {
            BoxChildren::Flat(it) => it.next(),
            BoxChildren::Boxes(tree, next) => {
                let n = (*next)?;
                *next = tree.box_next(n);
                Some(n)
            }
        }
    }
}

fn unboxable(name: &str) -> bool {
    matches!(name, "br" | "wbr" | "meter" | "progress" | "canvas" | "embed" | "object" | "audio" | "iframe" | "img" | "video" | "frame" | "frameset" | "input" | "textarea" | "select")
}

/// One child box of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Child {
    /// A block-level child element: `Kind::Block` or `Kind::ListItem`.
    Block(NodeId),
    /// Inline content: the DOM siblings from the first to the last, both included. If the block also has block
    /// children, this is an anonymous block. Layout makes lines of it (an "inline formatting context").
    Lines(NodeId, NodeId),
}

/// The child boxes of a block. JS: like a generator function that yields `Block` or `Lines` items.
/// Children that make no box are skipped, and so is a run of inline content that is only spaces, between blocks.
pub struct Children<'t, 'a> {
    tree: &'t Tree<'a>,
    next: Option<NodeId>,
    has_blocks: bool,
}

impl Iterator for Children<'_, '_> {
    type Item = Child;

    fn next(&mut self) -> Option<Child> {
        let tree = self.tree;
        loop {
            let node = self.next?;
            // `?` on an `Option`: stop with `None` when there is no next child. JS: `if (node == null) return null`.
            // The next node is found after the kind: a contents element is entered, and its `raw_next` would climb for nothing.
            let kind = tree.kind(node);
            if kind.is_block() {
                self.next = tree.raw_next(node);
                return Some(Child::Block(node));
            }
            if !kind.is_inline() {
                self.next = if kind == Kind::Contents { tree.enter(node) } else { tree.raw_next(node) };
                continue;
            }
            self.next = tree.raw_next(node);
            // A run of inline content: go on until the next block, or the end.
            let (first, mut last) = (node, node);
            let mut only_space = kind == Kind::Text && tree.is_collapsible_space(node);
            while let Some(n) = self.next {
                let k = tree.kind(n);
                if k.is_block() {
                    break;
                }
                if k.is_inline() {
                    self.next = tree.raw_next(n);
                    last = n;
                    only_space = only_space && k == Kind::Text && tree.is_collapsible_space(n);
                } else {
                    self.next = if k == Kind::Contents { tree.enter(n) } else { tree.raw_next(n) };
                }
            }
            if self.has_blocks && only_space {
                continue;
            }
            return Some(Child::Lines(first, last));
        }
    }
}

/// The box tree as text, one box on each line, for tests. Anonymous blocks are `(lines)`.
pub fn dump(tree: &Tree) -> String {
    /// One thing to print: a child of a block, or a node inside a run of lines.
    enum Item {
        Child(Child),
        Inline(NodeId),
    }
    let mut out = String::new();
    let Some(root) = tree.root() else { return out };
    let mut stack = vec![(Item::Child(Child::Block(root)), 0)];
    // A loop with a stack, and not a function that calls itself: a deep tree cannot overflow the call stack.
    // Children go on the stack in reverse, so that the first child comes out first.
    let blocks = |node: NodeId, depth: usize, stack: &mut Vec<(Item, usize)>| {
        let kids: Vec<_> = tree.children(node).collect();
        stack.extend(kids.into_iter().rev().map(|c| (Item::Child(c), depth + 1)));
    };
    while let Some((item, depth)) = stack.pop() {
        let indent = "  ".repeat(depth);
        match item {
            Item::Child(Child::Block(node)) => {
                let label = if tree.kind(node) == Kind::ListItem { "list-item" } else { "block" };
                out += &format!("{indent}{label} {}\n", name(tree, node));
                blocks(node, depth, &mut stack);
            }
            Item::Child(Child::Lines(first, last)) => {
                out += &format!("{indent}(lines)\n");
                let mut run = vec![first];
                while *run.last().unwrap() != last {
                    run.push(tree.box_next(*run.last().unwrap()).unwrap());
                }
                stack.extend(run.into_iter().rev().map(|n| (Item::Inline(n), depth + 1)));
            }
            Item::Inline(node) => match tree.kind(node) {
                Kind::Text => out += &format!("{indent}text {:?}\n", text(tree, node)),
                Kind::Break => out += &format!("{indent}break\n"),
                Kind::Inline => {
                    out += &format!("{indent}inline {}\n", name(tree, node));
                    let kids: Vec<_> = tree.box_children(node).collect();
                    stack.extend(kids.into_iter().rev().map(|c| (Item::Inline(c), depth + 1)));
                }
                Kind::Atomic | Kind::Float | Kind::OutOfFlow => {
                    let label = match tree.kind(node) {
                        Kind::Float => "float",
                        Kind::OutOfFlow => "out of flow",
                        _ => "atomic",
                    };
                    out += &format!("{indent}{label} {}\n", name(tree, node));
                    blocks(node, depth, &mut stack);
                }
                Kind::Block | Kind::ListItem => {
                    // A block inside an inline box (`<span><div>x</div></span>`). See `inline.rs`.
                    out += &format!("{indent}block-in-inline {}\n", name(tree, node));
                    blocks(node, depth, &mut stack);
                }
                Kind::None | Kind::Contents => {}
            },
        }
    }
    out
}

fn name(tree: &Tree, node: NodeId) -> String {
    match *tree.doc.data(node) {
        NodeData::Element { name, .. } => tree.doc.atom_str(name).to_string(),
        _ => String::new(),
    }
}

fn text(tree: &Tree, node: NodeId) -> String {
    match *tree.doc.data(node) {
        NodeData::Text(span) => tree.doc.text(span).to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bare_css::cascade::{Origin, RuleSet, UA_CSS};
    use bare_html::tree::parse;

    /// The box tree of a page with the browser style sheet and one author sheet.
    fn boxes(html: &str, css: &str) -> String {
        let mut doc = parse(html);
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add(&mut doc, css, Origin::Author);
        let styles = rules.compute(&doc);
        dump(&Tree::new(&doc, &styles))
    }

    #[test]
    fn head_and_display_none_make_no_box() {
        let out = boxes("<title>t</title><p>a</p><div style='display:none'><p>b</p></div>", "");
        assert_eq!(out, "block html\n  block body\n    block p\n      (lines)\n        text \"a\"\n");
    }

    #[test]
    fn the_children_of_a_flex_or_grid_container_are_blocks() {
        // A span, an inline-block and a float become items. The text between them is an anonymous item. An absolute
        // box stays out of the flow, and a list item stays a list item.
        let out = boxes("<div style='display:flex'><span>a</span>b<i style='display:inline-block'>c</i><b style='float:left'>d</b><u style='position:absolute'>e</u><li>f</li></div>", "");
        let inside: Vec<_> = out.lines().skip(3).filter(|l| l.starts_with("      ") && !l.starts_with("        ")).collect();
        assert_eq!(inside, ["      block span", "      (lines)", "      block i", "      block b", "      (lines)", "      list-item li"], "{out}");
        let out = boxes("<div style='display:grid'><span>a</span></div>", "");
        assert!(out.contains("block span"), "{out}");
    }

    #[test]
    fn text_between_blocks_gets_an_anonymous_block() {
        let out = boxes("<div>one<p>two</p>three <b>four</b></div>", "");
        assert_eq!(
            out,
            "block html\n  block body\n    block div\n      (lines)\n        text \"one\"\n      block p\n        (lines)\n          text \"two\"\n      (lines)\n        text \"three \"\n        inline b\n          text \"four\"\n"
        );
    }

    #[test]
    fn spaces_between_blocks_make_no_box() {
        let out = boxes("<div>\n  <p>a</p>\n  <p>b</p>\n</div>", "");
        assert_eq!(out, "block html\n  block body\n    block div\n      block p\n        (lines)\n          text \"a\"\n      block p\n        (lines)\n          text \"b\"\n");
        // With `white-space: pre` the spaces stay, so they make anonymous blocks.
        let pre = boxes("<div>\n<p>a</p></div>", "div { white-space: pre }");
        assert!(pre.contains("(lines)\n        text \"\\n\""), "{pre}");
        // Spaces in a block with no block children stay: they may be the space between two words.
        let line = boxes("<p><b>a</b> <i>b</i></p>", "");
        assert!(line.contains("text \" \""), "{line}");
    }

    #[test]
    fn display_values_map_to_kinds() {
        let out = boxes(
            "<span id=a>x</span><br><img><li>y</li><table><tr><td>z</td></tr></table>",
            "#a { display: inline-block }",
        );
        assert_eq!(
            out,
            "block html\n  block body\n    (lines)\n      atomic span\n        (lines)\n          text \"x\"\n      break\n      atomic img\n    list-item li\n      (lines)\n        text \"y\"\n    block table\n      block tbody\n        block tr\n          block td\n            (lines)\n              text \"z\"\n"
        );
    }

    #[test]
    fn a_block_inside_an_inline() {
        let out = boxes("<span>a<div>b</div>c</span>", "");
        assert_eq!(
            out,
            "block html\n  block body\n    (lines)\n      inline span\n        text \"a\"\n        block-in-inline div\n          (lines)\n            text \"b\"\n        text \"c\"\n"
        );
    }

    #[test]
    fn the_root_is_a_block() {
        let out = boxes("x", "html { display: inline }");
        assert!(out.starts_with("block html\n"), "{out}");
        let none = boxes("x", "html { display: none }");
        assert_eq!(none, "");
    }

    #[test]
    fn list_numbers() {
        let mut doc = parse("<ol start=5><li>a<li value=10>b<li>c</ol><ul><li>d</ul>");
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        let styles = rules.compute(&doc);
        let tree = Tree::new(&doc, &styles);
        let body = tree.children(tree.root().unwrap()).find_map(|c| match c {
            Child::Block(b) => Some(b),
            _ => None,
        });
        let lists: Vec<NodeId> = doc.children(body.unwrap()).collect();
        let numbers = |list: NodeId| {
            let mut counter = tree.counter(list);
            doc.children(list).map(|li| tree.list_number(&mut counter, li)).collect::<Vec<_>>()
        };
        assert_eq!(numbers(lists[0]), [5, 10, 11]);
        assert_eq!(numbers(lists[1]), [1]);
        let li = doc.children(lists[0]).next().unwrap();
        assert_eq!(marker_text(tree.styles, tree.style(li), 5).as_deref(), Some("5. "));
        let li = doc.children(lists[1]).next().unwrap();
        assert_eq!(marker_text(tree.styles, tree.style(li), 1).as_deref(), Some("\u{2022} "));
    }

    #[test]
    fn a_deep_tree_does_not_overflow_the_stack() {
        let html = "<div>".repeat(50_000);
        let out = boxes(&html, "");
        assert_eq!(out.lines().count(), 50_002);
    }
}
