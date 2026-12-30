//! The display list: the fragments of layout, as a flat list of things to draw, in the order of painting.
//!
//! How real browsers do it: Chrome (cc/Blink) records a `PaintOpBuffer` for each layer, then the compositor rasterises
//! it in tiles, on the GPU or the CPU. Firefox builds an `nsDisplayList` and turns it into WebRender commands. Both keep
//! the list so that a scroll or an animation can draw again with no new layout.
//!
//! Ours is the same idea with fewer parts: a `Vec<Item>` of rectangles, text runs and clips. The text of all the runs
//! is in one `String`. A frame reuses both buffers, so a repeat paint does not allocate.
//!
//! The order is CSS 2.1, Appendix E, for each "context". A context is the root, or a box that paints as one unit:
//!
//! 1. the background and the borders of the box itself,
//! 2. the backgrounds and borders of the blocks inside, in tree order (not the ones in a float, an inline-block,
//!    a positioned box or a box that clips),
//! 3. the floats, each one a context,
//! 4. the lines: backgrounds and borders of inline boxes, text and markers, in tree order, with the inline-blocks as contexts,
//! 5. the positioned boxes, each one a context, in tree order.
//!
//! A box that makes a stacking context (the root, a positioned box or a flex item with `z-index`, any box with `opacity`
//! under 1) paints as one unit. The boxes with a `z-index` other than 0 that are inside it, at any depth that is not
//! another context, wait in `DisplayList::hoist`. The context paints them at the end: the negative ones first (after its own
//! background, before the blocks in it), the positive ones last, sorted by `z-index` and then by tree order. A flex or grid
//! item paints as an inline-block (step 4). A page with no `opacity` and no `z-index` skips all of this.
//!
//! `opacity` under 1 is a layer: `PushLayer` keeps the pixels behind the box and clears them, the box paints as usual, and
//! `PopLayer` mixes the result with the kept pixels. So the layer has its own alpha and needs no second canvas. The layer covers the border boxes and the text of the whole box.
//!
//! Gaps, on purpose: `double`, `groove`, `ridge`, `inset` and `outset` borders draw as `solid`. A rounded
//! box draws its border in one color (with four colors the sides are square), `dashed` and `dotted` borders that are
//! rounded draw as `solid` unless the four sides have the same style, width and color, and a box with a `z-index` that waits in `hoist` is cut by the
//! square padding box of a rounded box that clips, not by its round corners. An inline box
//! cut over two lines draws the borders of all four sides on each piece. `z-index` of an inline box does nothing.

use crate::analytic::Seg;
use crate::canvas::{IRect, Shape};
use bare_css::path::Verb;
use bare_css::rare::groups;
use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::color::Color;
use bare_css::values::{Keyword, Length, Property, Value};

use bare_html::dom::{Document, NodeData, NodeId};
use bare_layout::boxes::{self, Kind, Tree};
use bare_layout::controls::{self, Control};
use bare_layout::fragment::{Fragment, Kind as FragmentKind, Layout};
use bare_layout::scroll::Areas;
use bare_layout::font::{self, Face, Metrics};
use bare_layout::text::{self, Transform, WhiteSpace};

mod backgrounds;
mod drawn;
mod effects;
mod frames;
mod ink;
mod meters;
mod vertical;

use backgrounds::{Boxed, layered, pictures};
use bare_css::cascade::Pictures;
use effects::{Open, icon};
pub(crate) use effects::{clip_shape, unit};

/// One thing to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Item {
    /// A rectangle of whole pixels. `color` is `0xAARRGGBB`.
    Rect { r: IRect, color: u32 },
    /// A `Rect` that covers `cov / 255` of each of its pixels: the end of a line of text decoration.
    Edge { r: IRect, color: u32, cov: u8 },
    /// A run of text: `len` bytes at `at` in `DisplayList::text`. `x` is the left edge of the first letter, in pixels, and
    /// `baseline` is a whole pixel row.
    Text { x: f32, baseline: i32, size: f32, color: u32, at: u32, len: u32, face: Face },
    /// The `letter-spacing` and the `word-spacing`, in pixels, of the `Text` that comes next. Only a run that has spacing has this item.
    Spacing { letter: f32, word: f32 },
    /// The `Text` that comes next is slanted (`font-style: italic`).
    Slant,
    /// A rectangle with round corners: `DisplayList::shapes[shape]`.
    Fill { shape: u32, color: u32 },
    /// `Fill` that Chrome draws as a box, cut by the shape: the pixels on the curve round in another way.
    Cut { shape: u32, color: u32 },
    /// What is in `shapes[shape]` and not in `shapes[shape + 1]`: a round border.
    Ring { shape: u32, color: u32 },
    /// One side of a round border: what is in `shapes[shape]`, not in `shapes[shape + 1]` and not in two outlines of 6 points each (`points[at]`). The point
    /// after them has the side (0: the top one, then clockwise) and which outlines have hard edges (1: the first, 2: the second).
    Side { shape: u32, at: u32, color: u32 },
    /// A line of 1 px on the circle that fits in `r`: the marker of a list item.
    Circle { r: IRect, color: u32 },
    /// `shapes[shape]` outside `shapes[shape + 1]`: a shadow with no blur, or a part of a round border.
    Shadow { shape: u32, color: u32, inset: bool },
    /// The shadow `DisplayList::casts[at]`.
    Cast(u32),
    /// A line of `width` pixels through `n` points from `DisplayList::points[at]`. One point is a dot.
    Stroke { at: u32, n: u32, width: f32, color: u32 },
    /// The polygons in `DisplayList::points[at..at + n]` (contours apart by a NaN point), filled with the non-zero rule, or the even-odd rule
    /// when `evenodd`: a shape of an `<svg>`.
    Poly { at: u32, n: u32, color: u32, evenodd: bool },
    /// A shape of an `<svg>`: the curves `at` to `at + n` in `DisplayList::segs`.
    Path { at: u32, n: u32, color: u32, how: crate::svg::How },
    /// The picture `DisplayList::images[at]`, scaled to fill `r`: an `<img>`.
    Image { r: IRect, at: u32 },
    /// The gradient `DisplayList::gradients[at]` inside `r`.
    Gradient { r: IRect, at: u32 },
    /// The image `DisplayList::layers[at]` inside `r`: a `background-image`, or a `mask-image` over a background color.
    Layer { r: IRect, at: u32 },
    /// Draw nothing outside `IRect` (and outside the clips before it) until the matching `PopClip`.
    PushClip(IRect),
    PopClip,
    /// Draw nothing outside the round shape `DisplayList::shapes[shape]` until the matching `PopRound`: `overflow` of a box with `border-radius`.
    /// It comes inside the `PushClip` of the padding box.
    PushRound(u32),
    /// `PushRound` for a background and the see-through border over it: Chrome draws the two in a layer, and cuts the layer once.
    PushEdge(u32),
    PopRound,
    /// Blur what is drawn already inside `r` (`backdrop-filter: blur()`), with this standard deviation in pixels.
    Backdrop { r: IRect, sigma: f32 },
    /// Everything up to the matching `PopLayer` shows with `alpha` (0 to 255) of its strength, inside `IRect`.
    PushLayer { r: IRect, alpha: u8 },
    PopLayer,
    /// The `len` items after this one, up to the matching `PopTransform`, are a box that `Layout::turns` turns or flips, and all that it holds.
    /// They are drawn as usual into a bitmap of `r` (page pixels), and the bitmap goes back on the canvas under the matrix `DisplayList::mats[at]`.
    PushTransform { r: IRect, at: u32, len: u32 },
    PopTransform,
    /// The `len` items after this one, up to the matching `PopSlide`, move by a part of a pixel, half a pixel at most (`slide.rs`).
    PushSlide { x: f32, y: f32, len: u32 },
    PopSlide,
    /// The `len` items after this one, up to the matching `PopEffect`, go on the canvas through `DisplayList::effects[at]` (`effect.rs`): a filter, a
    /// clip path, masks, a blend mode. `r` holds all that they paint, in page pixels.
    PushEffect { r: IRect, at: u32, len: u32 },
    PopEffect,
    /// Filter what is drawn already inside `r` with `DisplayList::effects[at]`: a `backdrop-filter` that is more than a plain blur.
    BackdropEffect { r: IRect, at: u32 },
    /// The items until `PopAttach` stay where they are when the page scrolls, and the clips around still cut them: a background with
    /// `background-attachment: fixed`.
    PushAttach,
    PopAttach,
    /// The items until `PopScroll` are the content of the scroll container `node`: they move with its scroll offset.
    /// The offset is read when the list is drawn, so a scroll does not build the list again.
    PushScroll(NodeId),
    PopScroll,
    /// The items until `PopFixed` belong to a `position: fixed` box: they stay where they are when the page scrolls, and no
    /// clip of a box around them cuts them.
    PushFixed,
    PopFixed,
    /// The items until `PopSticky` are a `position: sticky` box (`Areas::sticky[k]`) and what is in it: they move by the offset that keeps it in view.
    /// The offset is read when the list is drawn, like a scroll offset.
    PushSticky(u32),
    PopSticky,
    /// The scrollbars of the scroll container `node`, drawn in the padding box `r`. The offset is read at draw time.
    Bars { node: NodeId, r: IRect },
    /// The text, the selection and the caret of the field `node` that the host draws (`DisplayList::hosted`): the host draws them here,
    /// in the order of painting, so a box that paints after the field covers them (`View::fields`).
    Field(NodeId),
    /// A box that waits for its turn in the order of painting. Only in the scratch lists, never in `items`.
    Later(u32),
}

#[derive(Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
    /// The letters of all `Item::Text`, one run after the other.
    pub text: String,
    /// The color of the page behind everything: the canvas.
    pub background: u32,
    /// The shapes of `Item::Fill`, `Item::Cut` and `Item::Ring`.
    pub shapes: Vec<Shape>,
    /// The shadows of `Item::Cast`.
    pub casts: Vec<crate::shadow::Cast>,
    /// The points of `Item::Stroke`.
    pub points: Vec<(f32, f32)>,
    /// The curves of `Item::Path`.
    pub segs: Vec<crate::analytic::Seg>,
    /// The pictures of `Item::Image`. They are shared with the document: the list holds a count, not a copy.
    /// True: its pixels stay sharp (`image-rendering: pixelated`).
    pub images: Vec<Picture>,
    /// The layers of `Item::Layer`.
    pub layers: Vec<crate::layer::Layer>,
    /// The gradients of `Item::Gradient`, and the colors of their stops.
    pub gradients: Vec<crate::gradient::Paint>,
    pub ramp: Vec<crate::gradient::Entry>,
    /// The matrices of `Item::PushTransform`, and the corner of the box: Chrome counts what is in the box from there.
    pub mats: Vec<(bare_css::transform::Mat, (i32, i32))>,
    /// The effects of `Item::PushEffect` and `Item::BackdropEffect`, and the items that only their masks draw.
    pub effects: Vec<crate::effect::Effect>,
    pub hidden: Vec<Item>,
    /// Text fields that the host draws the text of: the field, and whether it has text now. Paint draws only the
    /// placeholder of an empty one, and nothing for the others. The host sets it before `build`.
    pub hosted: Vec<(NodeId, bool)>,
    /// The option that a closed `<select>` shows now, when the host knows it (script and the window can change it): the select, and
    /// its option or `None`. A select that is not here shows the option with the `selected` attribute, or the first. The host sets it before `build`.
    pub chosen: Vec<(NodeId, Option<NodeId>)>,
    /// The checkedness of a checkbox or a radio, when the host knows it (a click or a script changes it): the input and whether it is
    /// checked. An input that is not here is checked when it has the `checked` attribute. The host sets it before `build`.
    pub ticked: Vec<(NodeId, bool)>,
    /// The text after the button of a file input that holds files, when the host knows them: the input, and the name of its file or
    /// the count of its files. An input that is not here shows "No file chosen". Also the value of a slider and of a color input, which is the
    /// `value` attribute for one that is not here. The host sets it before `build`.
    pub files: Vec<(NodeId, String)>,
    // The scratch lists of `build`. They keep their memory from one frame to the next.
    lines: Vec<Item>,
    /// The items of the inline boxes of the line that is drawn now that wait for their text, and for each box where they end.
    held: Vec<Item>,
    boxes: Vec<(NodeId, u32)>,
    floats: Vec<u32>,
    positioned: Vec<u32>,
    /// Fixed boxes that the context about to open holds in the tree: it paints them in its own list of positioned boxes.
    adopted: Vec<u32>,
    /// The fixed boxes (with `z-index: auto`) that the root holds, and the ones that a box that clips has taken. See `fixed_under`.
    fixed_root: Vec<u32>,
    taken: Vec<u32>,
    /// The fixed boxes that a fixed box holds in the tree. See `Nested`.
    nested: Vec<Nested>,
    hoist: Vec<Hoisted>,
    /// The scroll containers around the boxes that wait in `hoist`: (box, padding box). One run for each box.
    chain: Vec<(NodeId, IRect)>,
}

/// A box of a stacking context with a `z-index` other than 0, on its way up to the context. `clip` is what clipped it
/// where it is in the tree.
#[derive(Clone, Copy)]
struct Hoisted {
    z: i32,
    frag: u32,
    clip: IRect,
    /// Where the scroll containers around the box are in `DisplayList::chain`.
    chain: (u32, u32),
}

/// What the styles of the page need from paint: the checks are skipped when no style asks for them.
#[derive(Default, Clone, Copy)]
struct Page {
    /// `opacity` under 1 or `z-index` is used.
    stack: bool,
    /// A flex or grid container is used.
    flex: bool,
    /// The page has an `<input>`, `<select>`, `<textarea>` or `<button>`.
    controls: bool,
    /// A property that few elements use has a value (`ComputedStyle::picture_set`).
    layers: bool,
    /// A `text-decoration` is used.
    deco: bool,
    /// An element can have vertical text (`display/vertical.rs`).
    vertical: bool,
    /// `Styles::groups` of a page with an `<svg>`.
    used: u32,
}

/// The relative luminance of a color (WCAG 2): 0 for black, 1 for white.
fn luminance(c: Color) -> f32 {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// `Color` as `0xAARRGGBB`.
pub fn argb(c: Color) -> u32 {
    ink(bare_css::wide::plain(c))
}

/// `argb` for an item: a color out of sRGB stays the key that `wide.rs` knows.
pub(crate) fn ink(c: Color) -> u32 {
    (c.a as u32) << 24 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

/// A picture, whether its pixels stay sharp, and the room that it has before its sides go to whole pixels.
pub type Picture = (bare_html::dom::Bitmap, bool, (f32, f32));

/// What each part of the order of painting does with a box.
enum Layer {
    Block,
    Inline,
    /// A context in the place of the lines: an inline-block.
    Atomic,
    Float,
    /// A positioned box, or a box that makes a stacking context. `z`: the order in its context.
    Positioned(i32),
    /// A context in the place of a block: a box that clips.
    Clipped,
}

/// The most pixels of a scroll container that gets a surface (`Builder::scrolled`).
const SURFACE: i64 = 1 << 19;

/// Deeper than this, the contexts inside one another stop: the boxes below are not drawn. Layout stops there too
/// (`bare_layout::block::MAX_DEPTH`). It keeps the recursion of `Builder::context` small.
const MAX_DEPTH: usize = 400;

/// The image of `w` by `h` in its content box `(x, y, w, h)`, which is `r` in whole pixels, and its size. `place` gives the offset for the room that is
/// left across and down (`object-position`). Its sides go to the nearest pixels at the end, so that an image in the middle can be a pixel larger than its size.
fn fitted_image(r: IRect, (x, y, bw, bh): (f32, f32, f32, f32), (w, h): (f32, f32), fit: Value, place: impl Fn(f32, f32) -> (f32, f32)) -> (IRect, (f32, f32)) {
    if w == 0.0 || h == 0.0 { return (r, (bw, bh)); }
    let contain = (bw / w).min(bh / h);
    let scale = match fit {
        Value::Keyword(Keyword::Contain) => contain,
        Value::Keyword(Keyword::Cover) => (bw / w).max(bh / h),
        Value::Keyword(Keyword::None) => 1.0,
        Value::Keyword(Keyword::ScaleDown) => contain.min(1.0),
        _ => return (r, (bw, bh)),
    };
    // Chrome keeps lengths in 1/64 pixel.
    let unit = |v: f32| (v * 64.0 + 0.01).floor() / 64.0;
    let (w, h) = (unit(w * scale), unit(h * scale));
    let (dx, dy) = place(bw - w, bh - h);
    let (x, y) = (x + unit(dx), y + unit(dy));
    (IRect { x0: snap(x), y0: snap(y), x1: snap(x + w), y1: snap(y + h) }, (w, h))
}

impl DisplayList {
    pub fn new() -> DisplayList {
        DisplayList::default()
    }

    /// Make the list for a page: `view` is the size of the canvas in pixels. What is outside it makes no item.
    pub fn build(&mut self, doc: &Document, styles: &Styles, layout: &Layout, view: (u32, u32)) {
        self.build_with(doc, styles, layout, view, None);
    }

    /// Like `build`, for a page that scrolls. `areas` are its scroll containers (`bare_layout::scroll::areas`). The list holds
    /// the whole page, not only what `view` shows: `view` is the size of the page, and what a scroll container holds is
    /// not left out. The items of a scroll container sit between `PushScroll` and `PopScroll`, a fixed box between
    /// `PushFixed` and `PopFixed`, so that a scroll draws the same list again with another offset.
    pub fn build_with(&mut self, doc: &Document, styles: &Styles, layout: &Layout, view: (u32, u32), areas: Option<&Areas>) {
        self.make(doc, styles, layout, IRect { x0: 0, y0: 0, x1: view.0 as i32, y1: view.1 as i32 }, areas, None);
    }

    /// Like `build_with`, but the list holds only the boxes whose `extents` meet `band` (page pixels), and all of a box that clips,
    /// a fixed box and a sticky box that it holds. A window that shows a part of a long page builds the part around the
    /// window, and builds again when a scroll leaves it: the cost is that of the part, not of the page.
    pub fn build_band(&mut self, doc: &Document, styles: &Styles, layout: &Layout, areas: &Areas, band: IRect, extents: &[[f32; 4]]) {
        self.make(doc, styles, layout, band, Some(areas), Some(extents));
    }

    fn make(&mut self, doc: &Document, styles: &Styles, layout: &Layout, view: IRect, areas: Option<&Areas>, ext: Option<&[[f32; 4]]>) {
        let _observe = bare_observe::process::span("paint", "build");
        self.items.clear();
        self.chain.clear();
        self.text.clear();
        self.lines.clear();
        self.held.clear();
        self.boxes.clear();
        self.floats.clear();
        self.positioned.clear();
        self.adopted.clear();
        self.fixed_root.clear();
        self.taken.clear();
        self.nested.clear();
        self.hoist.clear();
        self.shapes.clear();
        self.casts.clear();
        self.points.clear();
        self.segs.clear();
        self.images.clear();
        self.layers.clear();
        self.gradients.clear();
        self.ramp.clear();
        self.mats.clear();
        self.effects.clear();
        self.hidden.clear();
        self.background = 0xffff_ffff;
        let tree = Tree::new(doc, styles);
        let Some(root) = tree.root() else { return };
        if layout.fragments.is_empty() {
            return;
        }
        // The background of the root, or of `body` if the root has none, is the background of the canvas, and the
        // element does not paint it again (CSS Backgrounds 3, 2.11.2).
        let root_bg = tree.style(root).color(Property::BackgroundColor);
        let mut propagated = root;
        let mut canvas = root_bg;
        let has_picture = |n: NodeId| {
            styles.style(n).is_some_and(|s| s.has(groups::BOX) && s.pictures().find(Property::BackgroundImage).is_some())
        };
        if root_bg.a == 0 && !has_picture(root)
            && let Some(body) = doc.children(root).find(|&n| matches!(doc.data(n), NodeData::Element { .. }) && doc.element_name(n) == "body")
            && let Some(style) = styles.style(body)
        {
            canvas = style.color(Property::BackgroundColor);
            propagated = body;
        }
        if canvas.a > 0 {
            // A translucent canvas color mixes with white. With alpha 255 the mix is the color itself.
            self.background = crate::canvas::blend(argb(canvas) | 0xff00_0000, 0xffff_ffff, canvas.a as u32);
        }
        let mut page = Page { stack: !layout.turns.is_empty(), controls: [tree.controls.input, tree.controls.select, tree.controls.textarea, tree.controls.button, tree.controls.progress, tree.controls.meter].iter().any(Option::is_some), ..Page::default() };
        let mut contained = false;
        for style in styles.each() {
            page.stack |= matches!(style.get(Property::Opacity), Value::Number(o) if o < 1.0) || matches!(style.get(Property::ZIndex), Value::Number(_)) || style.get(Property::Position) == Value::Keyword(Keyword::Sticky) || moved(style) || unit(styles, style);
            page.layers |= style.has(groups::BOX | groups::TEXT);
            page.vertical |= style.has(groups::LAYOUT);
            contained |= style.has(groups::LAYOUT) && bare_layout::columns::cuts(styles, style);
            page.deco |= style.get(Property::TextDecoration) != Value::Keyword(Keyword::None);
            page.flex |= matches!(style.get(Property::Display), Value::Keyword(Keyword::Flex | Keyword::InlineFlex | Keyword::Grid | Keyword::InlineGrid));
        }
        if doc.has_foreign() {
            page.used = styles.groups();
        }
        let whole = if contained || !layout.slides.is_empty() || !layout.turns.is_empty() { whole_places(styles, layout, contained) } else { None };
        let mut b = Builder { tree, doc, frags: whole.as_deref().unwrap_or(&layout.fragments), lay: layout, list: self, view, propagated, depth: 0, page, svg: if doc.has_foreign() { doc.find_atom("svg") } else { None }, img: if doc.has_images() { doc.find_atom("img") } else { None }, canvas: if doc.has_images() { doc.find_atom("canvas") } else { None }, video: if doc.has_images() { doc.find_atom("video") } else { None }, clips: Vec::new(), ellipsis: None, clamp: None, areas, scrolls: Vec::new(), ext, ink: None, deco: (None, Vec::new()), strip: None, outlines: Vec::new() };
        if b.page.layers {
            b.canvas_picture(root);
        }
        b.context(0);
    }
}

/// The fragments for paint on a page where a box moves to whole pixels, as in Chrome. A box with paint containment or a turn: the fraction of
/// its place goes away (before the turn). A box that a transform moves by a part of a pixel: the move goes to the nearest pixel, and `Item::PushSlide` has the rest of it.
/// The place of the box before the move keeps its fraction. `None`: no fragment moves.
#[cold]
fn whole_places(styles: &Styles, layout: &Layout, contained: bool) -> Option<Vec<Fragment>> {
    let mut out: Option<Vec<Fragment>> = None;
    let mut slides = layout.slides.iter().peekable();
    for (i, f) in layout.fragments.iter().enumerate() {
        let slide = slides.next_if(|s| s.frag as usize == i);
        let cuts = || contained && f.kind == FragmentKind::Box && styles.style(f.node).is_some_and(|s| s.has(groups::LAYOUT) && s.get(Property::Display) != Value::Keyword(Keyword::Inline) && bare_layout::columns::cuts(styles, s));
        let cuts = cuts() || (f.kind == FragmentKind::Box && layout.turn_of(f.node).is_some_and(|t| t.frag as usize == i));
        if slide.is_none() && !cuts {
            continue;
        }
        let (x, y) = slide.map_or((0.0, 0.0), |s| (s.dx, s.dy));
        // A box inside another one has moved with it.
        let at = out.as_ref().map_or(f.rect, |o| o[i].rect);
        let to = |at: f32, by: f32| if cuts { (at - by).round() - (at - by) } else { 0.0 } + (by + 0.5).floor() - by;
        let (dx, dy) = (to(at.x, x), to(at.y, y));
        if (dx, dy) != (0.0, 0.0) {
            for g in &mut out.get_or_insert_with(|| layout.fragments.clone())[i..f.end as usize] {
                g.rect.x += dx;
                g.rect.y += dy;
            }
        }
    }
    out
}

/// No bounds: a box that moves with the window or with scrolling, and the boxes around it.
const FREE: [f32; 4] = [f32::NEG_INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::INFINITY];
/// The view inside a box that clips, a fixed box or a sticky box: nothing is left out for its place.
pub const ALL: IRect = IRect { x0: i32::MIN / 2, y0: i32::MIN / 2, x1: i32::MAX / 2, y1: i32::MAX / 2 };

/// For each fragment, the box `[x0, y0, x1, y1]` (page pixels) of it and of all the fragments inside it: all that it paints, and
/// all the points that hit it or a box inside it. A fixed or sticky box moves when the page scrolls: it and the boxes around it
/// get `FREE` bounds. For `DisplayList::build_band` and `hit::hit_test_within`. One pass over the fragments, from the last, into `out`.
pub fn extents(styles: &Styles, layout: &Layout, out: &mut Vec<[f32; 4]>) {
    let frags = &layout.fragments;
    let moves = |s: &ComputedStyle| matches!(s.get(Property::Position), Value::Keyword(Keyword::Fixed | Keyword::Sticky));
    let any = styles.each().any(moves);
    out.clear();
    out.resize(frags.len(), [0.0; 4]);
    for i in (0..frags.len()).rev() {
        let f = &frags[i];
        let r = f.rect;
        let mut e = [r.x, r.y, r.x + r.w, r.y + r.h];
        if any && f.kind == FragmentKind::Box && styles.style(f.node).is_some_and(moves) {
            e = FREE;
        } else {
            let mut c = i + 1;
            while c < f.end as usize {
                let k = out[c];
                e = [e[0].min(k[0]), e[1].min(k[1]), e[2].max(k[2]), e[3].max(k[3])];
                c = frags[c].end as usize;
            }
        }
        // A turned box: the bounds hold the corners of what it holds after the turn. What is inside has the bounds before it.
        if !layout.turns.is_empty() && e != FREE && f.kind == FragmentKind::Box && let Some(t) = layout.turn_of(f.node).filter(|t| t.frag as usize == i) {
            e = bare_css::transform::bounds(t.m, e);
        }
        out[i] = e;
    }
}

/// Do the bounds `e` (from `extents`) meet the view `v`?
fn meets(e: [f32; 4], v: IRect) -> bool {
    e[0] <= v.x1 as f32 && e[2] >= v.x0 as f32 && e[1] <= v.y1 as f32 && e[3] >= v.y0 as f32
}

/// The fragments that `DisplayList::build_band` can draw for `band`: the ones whose `extents` meet it, and all of a box that clips,
/// a fixed box and a sticky box among them. A host that sets the state of the controls before `build_band` reads these.
pub fn each_in_band(styles: &Styles, layout: &Layout, ext: &[[f32; 4]], band: IRect, mut f: impl FnMut(usize, &Fragment)) {
    let frags = &layout.fragments;
    let (mut j, mut all_to) = (0, 0);
    while j < frags.len() {
        let g = &frags[j];
        if j >= all_to && !meets(ext[j], band) {
            j = g.end as usize;
            continue;
        }
        if j >= all_to && g.kind == FragmentKind::Box && let Some(s) = styles.style(g.node) && (!matches!((s.get(Property::OverflowX), s.get(Property::OverflowY)), (Value::Keyword(Keyword::Visible), Value::Keyword(Keyword::Visible))) || matches!(s.get(Property::Position), Value::Keyword(Keyword::Fixed | Keyword::Sticky))) {
            all_to = g.end as usize;
        }
        f(j, g);
        j += 1;
    }
}

/// The most pixels in the bitmap of a turned box (4 Mi, 16 MiB): over it the box draws with no turn, as it did before.
const MAX_TURN: i64 = 4 << 20;

/// The whole pixels that hold the box `[x0, y0, x1, y1]`.
pub(crate) fn out_box(b: [f32; 4]) -> IRect {
    IRect { x0: b[0].floor() as i32, y0: b[1].floor() as i32, x1: b[2].ceil() as i32, y1: b[3].ceil() as i32 }
}

/// A coordinate in CSS pixels as a whole pixel: the edge goes to the nearest pixel, as Chrome snaps boxes.
fn snap(v: f32) -> i32 {
    // Saturating: a huge coordinate (`as` clamps) does not wrap.
    v.round() as i32
}

struct Builder<'a> {
    tree: Tree<'a>,
    doc: &'a Document,
    frags: &'a [Fragment],
    /// The boxes that a transform turns or flips (`Layout::turns`).
    lay: &'a Layout,
    list: &'a mut DisplayList,
    view: IRect,
    /// The element whose background is the canvas.
    propagated: NodeId,
    depth: usize,
    page: Page,
    /// The atom of `svg`, if the page has one: the box of that element draws its shapes (`svg.rs`).
    svg: Option<bare_html::dom::Atom>,
    /// The atom of `img`, if some element has a picture.
    img: Option<bare_html::dom::Atom>,
    /// The atom of `canvas` on a page with a picture: a canvas that a script drew on shows its bitmap like an `<img>`.
    canvas: Option<bare_html::dom::Atom>,
    video: Option<bare_html::dom::Atom>,
    /// The clips that are open now (the same as the ones of `Painter::draw`).
    clips: Vec<IRect>,
    /// The clipping box with `text-overflow: ellipsis` that is open now: its node and the right edge of its content box, not rounded, so that
    /// text as wide as the box fits.
    ellipsis: Option<(NodeId, f32)>,
    /// `-webkit-line-clamp` cut lines off the open box: the last text fragment that shows, and the right edge of the content box. It ends with "…".
    clamp: Option<(usize, i32)>,
    /// The scroll containers of the page, if it scrolls.
    areas: Option<&'a Areas>,
    /// The scroll containers that are open now, the inner last, with their padding boxes.
    scrolls: Vec<(NodeId, IRect)>,
    /// The `extents` of the fragments, for a list of a band (`build_band`): a box whose bounds miss the view is left out with all
    /// that it holds.
    ext: Option<&'a [[f32; 4]]>,
    /// All the text gets this color: the letters of `background-clip: text`.
    ink: Option<u32>,
    /// The boxes whose `text-decoration` runs through the text of this parent (`ink.rs`).
    deco: (Option<NodeId>, Vec<NodeId>),
    /// The left and the right side of the pieces of the inline box that is drawn now, put in a row. `None` when it is on one line.
    strip: Option<(i32, i32)>,
    /// The boxes in the flow of the contexts that are open, with an outline to draw.
    outlines: Vec<u32>,
}

/// Put the positioned boxes of a context (`v`) in tree order, for the painter and the hit test. The fragment of an absolute
/// box comes after the other fragments of its containing block, and layout drops its static position. So the order of the
/// fragments is not the order of the tree, and a later relative box would be under an earlier absolute one. CSS 2.1, Appendix E,
/// says that positioned boxes with `z-index` auto or 0 paint in tree order. The key of a box is the path of child numbers from the top.
pub(crate) fn tree_order<T>(doc: &Document, tree: &Tree, frags: &[Fragment], v: &mut [T], frag: impl Fn(&T) -> usize) {
    if v.len() < 2 {
        return;
    }
    // A flex item can add its positioned children after a later sibling. For in-flow boxes the
    // fragment order already accounts for the order of the flex items.
    if !v.iter().any(|t| tree.kind(frags[frag(t)].node) == Kind::OutOfFlow) {
        v.sort_unstable_by_key(frag);
        return;
    }
    v.sort_by_cached_key(|t| {
        let mut path = Vec::new();
        let mut n = frags[frag(t)].node;
        // `::before` is before the children of its element, `::after` after them. They have no siblings, and only the box itself can be one.
        if doc.parent_or_host(n).is_none() && let Some((el, side)) = doc.pseudo_host(n) {
            path.push(if side == 1 { u32::MAX } else { 0 });
            n = el;
        }
        while let Some(parent) = doc.parent_or_host(n) {
            let mut place = 1u32;
            let mut s = doc.prev_sibling(n);
            while let Some(p) = s {
                place += 1;
                s = doc.prev_sibling(p);
            }
            path.push(place);
            n = parent;
        }
        path.reverse();
        path
    });
}

/// Put the boxes with a `z-index` of a context (`v`) in the order of painting: by `z-index`, and in tree order for the same one.
pub(crate) fn z_order<T>(doc: &Document, tree: &Tree, frags: &[Fragment], v: &mut [T], key: impl Fn(&T) -> (i32, usize)) {
    v.sort_by_key(&key);
    for same in v.chunk_by_mut(|a, b| key(a).0 == key(b).0) {
        tree_order(doc, tree, frags, same, |t| key(t).1);
    }
}

/// After `tree_order`: how many boxes right after `v[k]` are fixed boxes inside the tree of `v[k]`. Layout puts the fragment of a
/// fixed box under the root, not under its parent, so its context would paint after the whole of that parent, over a later
/// positioned box inside it. The parent adopts these boxes and paints them in tree order with its own, as Ladybird does
/// (Libraries/LibWeb/Painting/StackingContext.cpp, BSD-2): a fixed box with `z-index: auto` is a positioned box of step 8.
pub(crate) fn adopted<T>(doc: &Document, tree: &Tree, frags: &[Fragment], v: &[T], k: usize, frag: impl Fn(&T) -> usize) -> usize {
    let owner = frags[frag(&v[k])].node;
    v[k + 1..]
        .iter()
        .take_while(|t| {
            let n = frags[frag(t)].node;
            let mut up = above(doc, n);
            while let Some(a) = up {
                if a == owner {
                    return tree.kind(n) == Kind::OutOfFlow && tree.position(n) == Keyword::Fixed;
                }
                up = above(doc, a);
            }
            false
        })
        .count()
}

/// The fixed boxes of `root` that are inside the box `owner` in the tree and that nobody holds yet, now held (in `taken`). Layout puts
/// the fragment of a fixed box under the root, so a box that clips (`overflow` not `visible`, not positioned) would paint all its inside
/// before it, over the fixed boxes that come before a positioned box in it. The box that clips holds them and paints them in tree
/// order with its positioned boxes, as `adopted` does: a fixed box still escapes its clip, as `PushFixed` takes the clip off.
pub(crate) fn fixed_under(doc: &Document, frags: &[Fragment], root: &[u32], taken: &mut Vec<u32>, owner: NodeId) -> Vec<u32> {
    let found: Vec<u32> = root.iter().copied().filter(|j| !taken.contains(j) && within(doc, frags[*j as usize].node, owner)).collect();
    taken.extend(&found);
    found
}

/// A fixed box inside another fixed box (`owner`). Layout puts the fragments of both under the root, but the outer one is a stacking
/// context: the inner one paints in it, at the place `z` among the boxes that the owner holds, and never against the boxes of the root.
#[derive(Clone, Copy)]
pub(crate) struct Nested {
    pub owner: NodeId,
    pub frag: u32,
    pub z: i32,
}

/// The `Nested` entry of the fixed box at the fragment `j`, if a fixed box holds it. `stack` is the place of a box in its stacking context.
/// A stacking context between the two gives its own place. An owner that paints as a unit (`opacity`, a turn, a filter, a clip) has a
/// bitmap with the size of its own fragments, so it holds none: the box stays under the root (a gap).
pub(crate) fn nested(doc: &Document, tree: &Tree, lay: &Layout, j: usize, stack: impl Fn(&Fragment, &ComputedStyle) -> Option<i32>) -> Option<Nested> {
    let g = lay.fragments[j];
    // A modal dialog stands for a box of the top layer, which no box holds.
    if doc.states(g.node).iter().any(|s| **s == *bare_css::selector::MODAL) {
        return None;
    }
    let mut z = stack(&g, tree.style(g.node)).unwrap_or(0);
    let mut up = above(doc, g.node);
    while let Some(a) = up {
        if let Some(style) = tree.styles.style(a) {
            if tree.kind(a) == Kind::OutOfFlow && tree.position(a) == Keyword::Fixed {
                use Property as P;
                let whole = !matches!(style.get(P::Opacity), Value::Number(o) if o < 1.0)
                    && lay.turn_of(a).is_none()
                    && !(style.has(groups::BOX) && style.pictures().iter().any(|(p, _)| matches!(p, P::Filter | P::ClipPath | P::MixBlendMode | P::MaskImage)));
                return whole.then_some(Nested { owner: a, frag: j as u32, z });
            }
            z = stack(&Fragment { node: a, ..g }, style).unwrap_or(z);
        }
        up = above(doc, a);
    }
    None
}

/// The parent of a node, the host of a shadow root, or the element of a `::before` or `::after` box.
fn above(doc: &Document, n: NodeId) -> Option<NodeId> {
    doc.parent_or_host(n).or_else(|| doc.pseudo_host(n).map(|h| h.0))
}

/// Is the node `n` inside the node `owner`, in the tree?
pub(crate) fn within(doc: &Document, n: NodeId, owner: NodeId) -> bool {
    let mut up = above(doc, n);
    while let Some(a) = up {
        if a == owner {
            return true;
        }
        up = above(doc, a);
    }
    false
}

impl<'a> Builder<'a> {
    fn push(&mut self, line: bool, item: Item) {
        if line {
            self.list.lines.push(item);
        } else {
            self.list.items.push(item);
        }
    }

    /// Is this box an item of a flex or grid container?
    fn item(&self, node: NodeId) -> bool {
        self.page.flex && matches!(self.tree.kind(node), Kind::Block | Kind::ListItem) && self.tree.is_flex_or_grid(self.doc.flat_parent(node))
    }

    /// The place of a box in the order of its stacking context, if the box makes one: `z-index` (it counts for a positioned
    /// box and a flex item) and `opacity`. A box that is no context gives `None`.
    fn stack(&self, f: &Fragment, style: &ComputedStyle) -> Option<i32> {
        if !self.page.stack {
            return None;
        }
        let z = match style.get(Property::ZIndex) {
            Value::Number(n) if style.get(Property::Position) != Value::Keyword(Keyword::Static) || self.item(f.node) => Some(n as i32),
            // A sticky box is always a stacking context.
            _ if style.get(Property::Position) == Value::Keyword(Keyword::Sticky) => Some(0),
            _ => None,
        };
        match style.get(Property::Opacity) {
            Value::Number(o) if o < 1.0 => Some(z.unwrap_or(0)),
            // A filter, a mask, a clip path, a blend mode and the like: the box paints as one unit.
            _ if unit(self.tree.styles, style) => Some(z.unwrap_or(0)),
            // So does any transform: one that turns or flips the box, or one that only moves it (not an inline box: it has none).
            _ if self.lay.turn_of(f.node).is_some() || (moved(style) && self.tree.kind(f.node) != Kind::Inline) => Some(z.unwrap_or(0)),
            _ => z,
        }
    }

    fn layer(&self, f: &Fragment, style: &ComputedStyle) -> Layer {
        let kind = self.tree.kind(f.node);
        match kind {
            Kind::OutOfFlow => return Layer::Positioned(self.stack(f, style).unwrap_or(0)),
            Kind::Float => return Layer::Float,
            _ => {}
        }
        // `relative` and `sticky` boxes paint over the flow. An inline box stays in its line, also with a `z-index` (a gap).
        if kind != Kind::Inline {
            let stack = self.stack(f, style);
            if stack.is_some() || style.get(Property::Position) != Value::Keyword(Keyword::Static) {
                return Layer::Positioned(stack.unwrap_or(0));
            }
        }
        match kind {
            // One that moves or fades as a unit: each piece paints on its own, in the place of the line.
            Kind::Inline if self.stack(f, style).is_some() => Layer::Atomic,
            Kind::Inline => Layer::Inline,
            Kind::Atomic => Layer::Atomic,
            _ if self.item(f.node) => Layer::Atomic,
            _ if clips(&self.tree, f.node) => Layer::Clipped,
            _ => Layer::Block,
        }
    }

    /// The inline box that paints as one unit, when the fragment `i` is a piece of it, and the place after the last fragment that paints with `i`.
    /// The boxes of a line come first in the list, then its text. So what belongs to the piece is up to the next piece, with other text between.
    fn unit(&self, i: usize) -> (Option<NodeId>, usize) {
        let f = &self.frags[i];
        let mut end = f.end as usize;
        if !self.page.stack || self.tree.kind(f.node) != Kind::Inline {
            return (None, end);
        }
        let mut k = end;
        // A fragment under the piece is on the next line (in vertical text we look at all of them).
        while k < self.frags.len() && self.frags[k].node != f.node && (self.page.vertical || self.frags[k].rect.y < f.rect.y + f.rect.h) {
            if within(self.doc, self.frags[k].node, f.node) {
                end = self.frags[k].end as usize;
            }
            k = self.frags[k].end as usize;
        }
        (Some(f.node), end)
    }

    /// The border boxes of the fragments `i..end` that show, together, in whole pixels: what a layer must hold. A closed menu has `opacity: 0` or
    /// `visibility: hidden`, and can be much larger than what shows.
    fn extent(&self, i: usize) -> IRect {
        let mut r = IRect { x0: i32::MAX, y0: i32::MAX, x1: i32::MIN, y1: i32::MIN };
        let mut last = (0, [0; 4]);
        let (owner, end) = self.unit(i);
        let mut next = i;
        while next < end {
            let f = &self.frags[next];
            next += 1;
            if owner.is_some_and(|o| f.node != o && !within(self.doc, f.node, o)) {
                continue;
            }
            let style = self.tree.style(f.node);
            if next > i + 1 && f.kind == FragmentKind::Box && style.get(Property::Opacity) == Value::Number(0.0) {
                next = f.end as usize;
                continue;
            }
            if style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f.rect.x.floor() as i32, f.rect.y.floor() as i32, (f.rect.x + f.rect.w).ceil() as i32, (f.rect.y + f.rect.h).ceil() as i32);
            if self.page.layers && style.has(groups::BOX | groups::TEXT) {
                // Shadows, outlines and filters paint outside the box.
                if last.0 != style.picture_set() {
                    last = (style.picture_set(), self.spill(style));
                }
                (x0, y0, x1, y1) = (x0 - last.1[0], y0 - last.1[1], x1 + last.1[2], y1 + last.1[3]);
            }
            r = IRect { x0: r.x0.min(x0), y0: r.y0.min(y0), x1: r.x1.max(x1), y1: r.y1.max(y1) };
        }
        r
    }

    /// Paint the fragment `i` and everything in it, in the order of the module comment. A fixed box goes between
    /// `PushFixed` and `PopFixed`.
    fn context(&mut self, i: usize) {
        let f = self.frags[i];
        let fixed = self.areas.is_some() && i > 0 && self.tree.kind(f.node) != Kind::Inline && self.tree.position(f.node) == Keyword::Fixed;
        if fixed {
            self.list.items.push(Item::PushFixed);
        }
        // A sticky box and what is in it move together (one more offset, read when the list is drawn).
        let sticky = self.areas.filter(|a| i > 0 && !a.sticky.is_empty()).and_then(|a| a.sticky_of(f.node));
        if let Some(k) = sticky {
            self.list.items.push(Item::PushSticky(k as u32));
        }
        // In a band, the place of a fixed or sticky box is not a place on the page: all of it goes in the list.
        let saved = self.view;
        if self.ext.is_some() && (fixed || sticky.is_some()) {
            self.view = ALL;
        }
        let own = if i > 0 && (fixed || sticky.is_some() || self.page.layers) { self.surface(i, &f, fixed, sticky) } else { None };
        if let Some(r) = own {
            self.list.items.push(Item::PushLayer { r, alpha: 255 });
        }
        let start = self.list.items.len();
        let slide = if self.lay.slides.is_empty() { None } else { self.lay.slides.binary_search_by_key(&(i as u32), |s| s.frag).ok().map(|k| self.lay.slides[k]) };
        let at = self.list.items.len();
        if let Some(s) = slide {
            self.list.items.push(Item::PushSlide { x: s.dx - (s.dx + 0.5).floor(), y: s.dy - (s.dy + 0.5).floor(), len: 0 });
        }
        self.context_in(i);
        if slide.is_some() {
            let n = (self.list.items.len() - at - 1) as u32;
            if let Item::PushSlide { len, .. } = &mut self.list.items[at] {
                *len = n;
            }
            self.list.items.push(Item::PopSlide);
        }
        if own.is_some() {
            self.close_surface(start - 1);
        }
        self.view = saved;
        if sticky.is_some() {
            self.list.items.push(Item::PopSticky);
        }
        if fixed {
            self.list.items.push(Item::PopFixed);
        }
    }

    /// What Chrome draws on a surface of its own, that goes on the page as a picture: a fixed box, a sticky box that can move, and a box that says that it
    /// will change. A pixel that the surface covers in part is rounded twice then. `None` for the others, and when no pixel can show it: an
    /// opaque box with square corners that holds all of its inside.
    #[inline(never)]
    fn surface(&self, i: usize, f: &Fragment, fixed: bool, sticky: Option<usize>) -> Option<IRect> {
        let style = self.tree.style(f.node);
        let moves = |k: usize| {
            let a = self.areas.expect("a sticky box has areas");
            let s = &a.sticky[k];
            match a.list.get(s.scroller as usize) {
                Some(s) => s.max() != (0.0, 0.0),
                None => a.page.0 > s.view.w || a.page.1 > s.view.h,
            }
        };
        if !(fixed || sticky.is_some_and(moves) || style.has(groups::BOX) && effects::lifted(self.tree.styles, style)) || self.list.nested.iter().any(|n| n.owner == f.node) {
            return None;
        }
        let (r, b) = (self.extent(i), border_box(f));
        let solid = style.color(Property::BackgroundColor).a == 255 && r == b && radii(self.tree.styles, style, f, b).is_none();
        Some(r.intersect(self.view)).filter(|r| !solid && !r.is_empty())
    }

    /// The surface of what is in the scroll container `node`, whose inside is `c`: Chrome draws all of it once, and moves the picture. With an opaque background
    /// no pixel can show it. A big one is left out, as it takes the memory of what it covers and only changes letters that touch.
    fn scrolled(&self, node: NodeId, style: &ComputedStyle, c: IRect) -> Option<IRect> {
        let a = self.areas?.get(node).filter(|a| a.max() != (0.0, 0.0))?;
        let auto = |k| matches!(k, Keyword::Auto | Keyword::Scroll);
        let (x, y) = self.tree.overflow(node);
        if !(auto(x) || auto(y)) || style.color(Property::BackgroundColor).a == 255 || i64::from(c.x1 - c.x0) * i64::from(c.y1 - c.y0) > SURFACE {
            return None;
        }
        Some(IRect { x1: c.x0 + a.content.0.ceil() as i32, y1: c.y0 + a.content.1.ceil() as i32, ..c })
    }

    /// End the surface that starts at `items[at]`. What reads the page behind it (`backdrop-filter`, a blend mode) cannot be in it: the first items go before
    /// it, and with one that comes later there is no surface.
    #[inline(never)]
    fn close_surface(&mut self, at: usize) {
        let reads = |i: &Item| match i {
            Item::Backdrop { .. } | Item::BackdropEffect { .. } => true,
            Item::PushEffect { at, .. } => self.list.effects[*at as usize].blend != Keyword::Normal,
            _ => false,
        };
        let own = &self.list.items[at + 1..];
        let first = own.iter().take_while(|i| matches!(i, Item::Backdrop { .. } | Item::BackdropEffect { .. })).count();
        if own.len() == first || own[first..].iter().any(reads) {
            self.list.items.remove(at);
            return;
        }
        self.list.items[at..=at + first].rotate_left(1);
        self.list.close_layer(at + first);
    }

    /// A context that ends early gives back the fixed boxes that it held: the root paints them. A context that is out of the view also leaves them
    /// in `adopted`: they can be in the view, so the list of positioned boxes that they came from paints them.
    fn release(&mut self, mine: &[u32]) {
        self.list.taken.retain(|t| !mine.contains(t));
    }

    fn context_in(&mut self, i: usize) {
        let mine = std::mem::take(&mut self.list.adopted);
        if self.depth >= MAX_DEPTH {
            self.release(&mine);
            return;
        }
        if i == 0 {
            // The fixed boxes of the page: a box that clips takes the ones it holds in the tree (see `fixed_under`).
            let mut j = 1;
            while j < self.frags[0].end as usize {
                let g = self.frags[j];
                if g.kind == FragmentKind::Box && self.tree.kind(g.node) == Kind::OutOfFlow && self.tree.position(g.node) == Keyword::Fixed {
                    if self.stack(&g, self.tree.style(g.node)).is_none() {
                        self.list.fixed_root.push(j as u32);
                    }
                    let held = nested(self.doc, &self.tree, self.lay, j, |f, s| self.stack(f, s));
                    self.list.nested.extend(held);
                }
                j = g.end as usize;
            }
        }
        let f = self.frags[i];
        let style = self.tree.style(f.node);
        // A fixed box is always a stacking context: what is in it does not go up to a box that clips around it.
        let sc = i == 0 || self.stack(&f, style).is_some() || style.get(Property::Position) == Value::Keyword(Keyword::Fixed);
        // `clip: rect()` with no area on an absolute or fixed box: nothing of the box paints (the hiding of screen reader text).
        if i > 0 && matches!(style.get(Property::Clip), Value::Keyword(Keyword::None)) && matches!(style.get(Property::Position), Value::Keyword(Keyword::Absolute | Keyword::Fixed)) {
            self.release(&mine);
            return;
        }
        // A matrix that cannot be undone leaves nothing to see.
        if self.page.stack && i > 0 && let Some(t) = self.lay.turn_of(f.node) && bare_css::transform::invert(t.m).is_none() {
            self.release(&mine);
            return;
        }
        let mut layer = None;
        let blend = if self.page.layers && i > 0 && style.has(groups::BOX) { effects::blend(style) } else { Keyword::Normal };
        if self.page.stack && i > 0 || blend != Keyword::Normal {
            let alpha = match style.get(Property::Opacity) {
                Value::Number(o) if o < 1.0 => (o * 255.0 + 0.5) as u8,
                _ => 255,
            };
            if alpha == 0 {
                self.release(&mine);
                return;
            }
            if alpha < 255 || blend != Keyword::Normal {
                let mut r = self.extent(i);
                if let Some(t) = self.lay.turn_of(f.node) {
                    r = out_box(bare_css::transform::bounds(t.m, [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]));
                }
                let r = r.intersect(self.view);
                if r.is_empty() {
                    self.release(&mine);
                    self.list.adopted = mine;
                    return;
                }
                layer = Some(self.list.items.len());
                if blend == Keyword::Normal {
                    self.list.items.push(Item::PushLayer { r, alpha });
                } else {
                    // What the box gives in the end is what goes on the page with the blend mode: with its filter, its turn and its opacity.
                    self.list.open_effect(r, crate::effect::Effect { blend, alpha, ..Default::default() });
                }
            }
        }
        // A box that is turned or flipped draws into a bitmap of its own that goes back under the matrix (`Item::PushTransform`). What is inside is
        // built for the bitmap: the view is the bitmap, and the clips around do not count (the draw cuts the result with them).
        let turn = if i > 0 { self.turn(i, &f) } else { None };
        let outer = turn.map(|(_, r)| (std::mem::replace(&mut self.view, r), std::mem::take(&mut self.clips)));
        let clip = if i > 0 && clips(&self.tree, f.node) { Some(padding_box(&f, style)) } else { None };
        let mut effect = Open::Nothing;
        if self.page.layers && i > 0 && style.has(groups::BOX) {
            effect = self.effect(i, &f, style);
            if let Open::Hidden = effect {
                if let Some((at, _)) = turn {
                    self.end_turn(at, outer);
                }
                if let Some(at) = layer {
                    self.list.close_layer(at);
                }
                self.release(&mine);
                return;
            }
            self.backdrop(&f, style);
        }
        self.decor(&f, i, style, false);
        if self.svg.is_some() {
            self.svg_of(&f, style, i);
        }
        if self.img.is_some() || self.canvas.is_some() || self.video.is_some() {
            self.picture(&f, style, i);
        }
        // A box that clips, with its inside outside the canvas, has nothing more to show.
        let outer_view = self.view;
        let (mut round, mut surface) = (None, None);
        if let Some(c) = clip {
            if c.intersect(self.view).is_empty() {
                self.end_effect(effect);
                if let Some((at, _)) = turn {
                    self.end_turn(at, outer);
                }
                if let Some(at) = layer {
                    self.list.close_layer(at);
                }
                self.release(&mine);
                self.list.adopted = mine;
                return;
            }
            self.list.items.push(Item::PushClip(c));
            self.clips.push(c);
            if let Some(sh) = radii(self.tree.styles, style, &f, border_box(&f)) {
                let w = |p| style.px(p).max(0.0).floor() as i32;
                let inner = sh.inset(w(Property::BorderTopWidth), w(Property::BorderRightWidth), w(Property::BorderBottomWidth), w(Property::BorderLeftWidth));
                if !inner.is_square() {
                    let k = self.list.shapes.len() as u32;
                    round = Some(k);
                    self.list.items.push(Item::PushRound(k));
                    self.list.shapes.push(inner);
                }
            }
            if style.has(groups::BOX) && style.picture(Property::TextOverflow) == Value::Keyword(Keyword::Ellipsis) {
                let inset = style.px(Property::BorderRightWidth).max(0.0) + style.px(Property::PaddingRight).max(0.0);
                self.ellipsis = Some((f.node, f.rect.x + f.rect.w - inset));
            }
            if style.has(groups::BOX) && matches!(style.picture(Property::LineClamp), Value::Number(_)) {
                self.clamp = clamped(self.frags, i, content_box(&f, style));
            }
            if self.areas.is_some() {
                // What is inside can be scrolled into view: nothing in it is left out for being outside the page.
                self.list.items.push(Item::PushScroll(f.node));
                if let Some(r) = self.scrolled(f.node, style, c) {
                    surface = Some(self.list.items.len());
                    self.list.items.push(Item::PushLayer { r, alpha: 255 });
                }
                self.scrolls.push((f.node, c));
                self.view = IRect { x0: i32::MIN / 2, y0: i32::MIN / 2, x1: i32::MAX / 2, y1: i32::MAX / 2 };
            }
        }
        // The scroll containers around this one: a box that waits in `hoist` below it goes out of them, and is wrapped in them again.
        let depth_here = self.scrolls.len();
        self.depth += 1;
        let hoist = self.list.hoist.len();
        let inside = self.list.items.len();
        let (lines, floats, positioned) = (self.list.lines.len(), self.list.floats.len(), self.list.positioned.len());
        let outlines = self.outlines.len();
        let (owner, end) = self.unit(i);
        // The inline boxes of this context that paint as units of their own: their text is not painted here.
        let mut units: Vec<NodeId> = Vec::new();
        // The fragments of a line are its inline boxes and then what is in them. A letter can reach over the edge of a box that comes after it, and
        // the box is then over the letter: a box waits here for the first thing in it.
        let (held, mut text) = (self.list.boxes.len(), false);
        let mut j = i + 1;
        while j < end {
            let g = self.frags[j];
            if let Some(e) = self.ext
                && !meets(e[j], self.view)
            {
                j = g.end as usize;
                continue;
            }
            if (owner.is_some() || !units.is_empty()) && (owner.is_some_and(|o| !within(self.doc, g.node, o)) || units.iter().any(|&u| within(self.doc, g.node, u))) {
                j = g.end as usize;
                continue;
            }
            match g.kind {
                FragmentKind::Box => {
                    let style = self.tree.style(g.node);
                    match self.layer(&g, style) {
                        Layer::Block => {
                            self.decor(&g, j, style, false);
                            self.outlined(j, style);
                            // A block box (`display: block` on an `<img>` or an `<svg>`) has its picture too.
                            if self.svg.is_some() {
                                self.svg_of(&g, style, j);
                            }
                            if self.img.is_some() || self.canvas.is_some() || self.video.is_some() {
                                self.picture(&g, style, j);
                            }
                            j += 1;
                        }
                        Layer::Inline => {
                            if std::mem::take(&mut text) {
                                self.draw_boxes(held, None);
                            }
                            let at = self.list.lines.len();
                            self.decor(&g, j, style, true);
                            if self.list.lines.len() > at {
                                let DisplayList { lines, held, boxes, .. } = &mut *self.list;
                                held.extend(lines.drain(at..));
                                boxes.push((g.node, held.len() as u32));
                            }
                            self.outlined(j, style);
                            j += 1;
                        }
                        Layer::Atomic => {
                            self.draw_boxes(held, Some(g.node));
                            text = true;
                            self.list.lines.push(Item::Later(j as u32));
                            if self.page.stack && self.tree.kind(g.node) == Kind::Inline {
                                units.push(g.node);
                            }
                            j = g.end as usize;
                        }
                        Layer::Float => {
                            self.list.floats.push(j as u32);
                            j = g.end as usize;
                        }
                        Layer::Positioned(_) if self.list.nested.iter().any(|n| n.frag == j as u32) => j = g.end as usize,
                        Layer::Positioned(z) if z != 0 => {
                            let clip = self.clips.last().copied().unwrap_or(self.view);
                            let at = self.list.chain.len() as u32;
                            self.list.chain.extend_from_slice(&self.scrolls);
                            self.list.hoist.push(Hoisted { z, frag: j as u32, clip, chain: (at, self.scrolls.len() as u32) });
                            j = g.end as usize;
                        }
                        Layer::Positioned(_) => {
                            if !self.list.taken.contains(&(j as u32)) {
                                self.list.positioned.push(j as u32);
                            }
                            j = g.end as usize;
                        }
                        Layer::Clipped => {
                            self.list.adopted = fixed_under(self.doc, self.frags, &self.list.fixed_root, &mut self.list.taken, g.node);
                            self.context(j);
                            self.list.adopted.clear();
                            j = g.end as usize;
                        }
                    }
                }
                FragmentKind::Text { start, end } => {
                    self.draw_boxes(held, Some(g.node));
                    text = true;
                    // The host draws the text of a textarea that it hosts (the value, not the text children).
                    if self.list.hosted.is_empty() || !self.doc.parent(g.node).is_some_and(|p| self.list.hosted.iter().any(|h| h.0 == p)) {
                        if !(self.page.vertical && self.vertical(&g, j)) {
                            self.text(&g, j, start as usize, end as usize);
                        }
                    }
                    j += 1;
                }
                FragmentKind::Marker { number } => {
                    if !(self.page.vertical && self.vertical(&g, j)) {
                        self.marker(&g, number);
                    }
                    j += 1;
                }
                FragmentKind::Static => j += 1,
            }
        }
        self.draw_boxes(held, None);
        // Each deferred box is a context. A context inside pushes above these entries and takes them off again.
        let end = self.list.floats.len();
        for k in floats..end {
            self.context(self.list.floats[k] as usize);
        }
        self.list.floats.truncate(floats);
        let end = self.list.lines.len();
        for k in lines..end {
            match self.list.lines[k] {
                Item::Later(j) => self.context(j as usize),
                item => self.list.items.push(item),
            }
        }
        self.list.lines.truncate(lines);
        // The outlines go over all that is in the flow.
        while self.outlines.len() > outlines {
            let g = self.frags[self.outlines.remove(outlines) as usize];
            self.outline(&g, self.tree.style(g.node));
        }
        self.list.positioned.extend(mine);
        for k in 0..self.list.nested.len() {
            let n = self.list.nested[k];
            if n.owner != f.node || self.list.taken.contains(&n.frag) {
            } else if n.z == 0 {
                self.list.positioned.push(n.frag);
            } else {
                self.list.hoist.push(Hoisted { z: n.z, frag: n.frag, clip: self.view, chain: (0, 0) });
            }
        }
        let end = self.list.positioned.len();
        // The outline of the box itself is under the positioned boxes in it, and no clip of the box cuts it.
        let own = self.page.layers && i > 0 && style.has(groups::BOX);
        let early = own && (end > positioned || self.list.hoist.len() > hoist) && style.pictures().find(Property::OutlineStyle).is_some();
        let bars = clip.and(self.areas).and_then(|a| a.get(f.node)).filter(|a| a.bars != (false, false));
        if early {
            let scroll = clip.is_some() && self.areas.is_some();
            if let Some(at) = surface.take() { self.close_surface(at); }
            if scroll { self.list.items.push(Item::PopScroll); }
            if round.is_some() { self.list.items.push(Item::PopRound); }
            // The scrollbars are under the outline, and the positioned boxes are cut at them.
            let mut inner = clip;
            if let Some(c) = &mut inner {
                if let Some(a) = bars {
                    self.list.items.push(Item::Bars { node: f.node, r: *c });
                    let w = a.bar.width as i32;
                    c.x1 -= if a.bars.0 { w } else { 0 };
                    c.y1 -= if a.bars.1 { w } else { 0 };
                }
                self.list.items.push(Item::PopClip);
            }
            let view = std::mem::replace(&mut self.view, outer_view);
            self.outline(&f, style);
            self.view = view;
            if let Some(c) = inner { self.list.items.push(Item::PushClip(c)); }
            if let Some(k) = round { self.list.items.push(Item::PushRound(k)); }
            if scroll { self.list.items.push(Item::PushScroll(f.node)); }
        }
        // A flex or grid item with no stacking context passes its positioned descendants to the enclosing
        // stacking context, just like a float (CSS Flexbox 4.3, CSS 2 Appendix E). Keep clips in place.
        let bubble = i > 0 && !sc && clip.is_none() && self.tree.kind(f.node) != Kind::Atomic;
        if !bubble {
            tree_order(self.doc, &self.tree, self.frags, &mut self.list.positioned[positioned..end], |&j| j as usize);
            let mut k = positioned;
            let mut end = end;
            while k < end {
                let n = adopted(self.doc, &self.tree, self.frags, &self.list.positioned[positioned..end], k - positioned, |&j| j as usize);
                self.list.adopted = self.list.positioned[k + 1..k + 1 + n].to_vec();
                self.context(self.list.positioned[k] as usize);
                k += if std::mem::take(&mut self.list.adopted).is_empty() { 1 + n } else { 1 };
                // A box that waits here can bubble up positioned descendants of its own (a `z-index: auto` box inside it). They are
                // its descendants, so they sort after it; put the ones still to paint back in tree order so a later sibling stays over them.
                let grown = self.list.positioned.len();
                if grown != end {
                    tree_order(self.doc, &self.tree, self.frags, &mut self.list.positioned[k..grown], |&j| j as usize);
                    end = grown;
                }
            }
            self.list.positioned.truncate(positioned);
        }
        if sc {
            self.hoisted(hoist, inside, depth_here);
        }
        if let Some(clip) = clip {
            if self.ellipsis.is_some_and(|e| e.0 == f.node) {
                self.ellipsis = None;
            }
            if self.clamp.is_some_and(|c| c.0 > i && c.0 < f.end as usize) {
                self.clamp = None;
            }
            if self.areas.is_some() {
                if let Some(at) = surface { self.close_surface(at); }
                self.list.items.push(Item::PopScroll);
                self.scrolls.pop();
                self.view = outer_view;
                if bars.is_some() && !early {
                    self.list.items.push(Item::Bars { node: f.node, r: clip });
                }
            }
            if round.is_some() {
                self.list.items.push(Item::PopRound);
            }
            self.list.items.push(Item::PopClip);
            self.clips.pop();
            if style.pictures().find(Property::Resize).is_some_and(|v| v != Value::Keyword(Keyword::None)) && self.tree.overflow(f.node).0 != Keyword::Clip {
                self.grip(clip);
            }
        }
        if self.page.layers && style.has(groups::BOX) {
            if !early {
                self.outline(&f, style);
            }
            self.end_effect(effect);
        }
        if let Some((at, _)) = turn {
            self.end_turn(at, outer);
        }
        if let Some(at) = layer {
            self.list.close_layer(at);
        }
        self.depth -= 1;
    }

    /// Open the bitmap of the turned box at the fragment `i`, if it has one that can be drawn: the place of `PushTransform` in the list, and the
    /// part of the box that shows (page pixels). The box is drawn as it is, with no turn, when there is nothing to see, or the bitmap is over `MAX_TURN`.
    fn turn(&mut self, i: usize, f: &Fragment) -> Option<(usize, IRect)> {
        let t = self.lay.turn_of(f.node).filter(|t| t.frag as usize == i)?;
        // The turn is about the place where paint has the box (`whole_places`).
        let was = self.lay.fragments[i].rect;
        let m = bare_css::transform::carried(t.m, f.rect.x - was.x, f.rect.y - was.y);
        let inverse = bare_css::transform::invert(m)?;
        let v = self.view;
        // What the view shows of the box, found by taking the view back through the matrix.
        let seen = out_box(bare_css::transform::bounds(inverse, [v.x0.max(-(1 << 24)) as f32, v.y0.max(-(1 << 24)) as f32, v.x1.min(1 << 24) as f32, v.y1.min(1 << 24) as f32]));
        let r = self.extent(i).intersect(seen);
        if r.is_empty() || (r.x1 - r.x0) as i64 * (r.y1 - r.y0) as i64 > MAX_TURN {
            return None;
        }
        let at = self.list.items.len();
        self.list.items.push(Item::PushTransform { r, at: self.list.mats.len() as u32, len: 0 });
        self.list.mats.push((m, (f.rect.x.round() as i32, f.rect.y.round() as i32)));
        Some((at, r))
    }

    /// Close the bitmap that `turn` opened at the item `at`, and give back the view and the clips.
    fn end_turn(&mut self, at: usize, outer: Option<(IRect, Vec<IRect>)>) {
        let len = (self.list.items.len() - at - 1) as u32;
        if let Item::PushTransform { len: l, .. } = &mut self.list.items[at] {
            *l = len;
        }
        self.list.items.push(Item::PopTransform);
        if let Some((view, clips)) = outer {
            (self.view, self.clips) = (view, clips);
        }
    }

    /// The end of a stacking context: paint the boxes that came up to it from `hoist`. The ones with a negative `z-index`
    /// go to the place `inside` (behind the blocks of the context), the others to the end.
    fn hoisted(&mut self, hoist: usize, inside: usize, depth_here: usize) {
        let end = self.list.hoist.len();
        if end == hoist {
            return;
        }
        z_order(self.doc, &self.tree, self.frags, &mut self.list.hoist[hoist..], |h| (h.z, h.frag as usize));
        let negative = self.list.hoist[hoist..].partition_point(|h| h.z < 0) + hoist;
        let before = self.list.items.len();
        for k in hoist..end {
            if k == negative {
                // The negative ones are done: move them in front of what the context painted before.
                let moved = self.list.items.len() - before;
                self.list.items[inside..].rotate_right(moved);
            }
            let h = self.list.hoist[k];
            // The scroll containers that the box left on its way up to this context: open them again around it.
            let (at, n) = (h.chain.0 as usize, h.chain.1 as usize);
            let reopen = n.saturating_sub(depth_here);
            let saved = self.view;
            for e in 0..reopen {
                let (node, c) = self.list.chain[at + depth_here + e];
                self.list.items.push(Item::PushClip(c));
                self.list.items.push(Item::PushScroll(node));
                self.clips.push(c);
                self.view = IRect { x0: i32::MIN / 2, y0: i32::MIN / 2, x1: i32::MAX / 2, y1: i32::MAX / 2 };
            }
            let clipped = self.areas.is_none() && h.clip != self.view;
            if clipped {
                self.list.items.push(Item::PushClip(h.clip));
                self.clips.push(h.clip);
            }
            self.context(h.frag as usize);
            if clipped {
                self.list.items.push(Item::PopClip);
                self.clips.pop();
            }
            for _ in 0..reopen {
                self.list.items.push(Item::PopScroll);
                self.list.items.push(Item::PopClip);
                self.clips.pop();
            }
            self.view = saved;
        }
        if negative == end {
            let moved = self.list.items.len() - before;
            self.list.items[inside..].rotate_right(moved);
        }
        self.list.hoist.truncate(hoist);
    }

    /// The box at the fragment `j` is in the flow of the context: its outline waits for the end of the lines.
    fn outlined(&mut self, j: usize, style: &ComputedStyle) {
        if self.page.layers && style.has(groups::BOX) && style.pictures().find(Property::OutlineStyle).is_some() {
            self.outlines.push(j as u32);
        }
    }

    /// Draw the inline boxes that wait after the first `from` ones and that `node` is in, and those before them. `None`: all.
    #[inline(always)]
    fn draw_boxes(&mut self, from: usize, node: Option<NodeId>) {
        if self.list.boxes.len() > from {
            self.draw_held(from, node);
        }
    }

    #[inline(never)]
    fn draw_held(&mut self, from: usize, node: Option<NodeId>) {
        let DisplayList { lines, held, boxes, .. } = &mut *self.list;
        let n = match node {
            Some(node) => boxes[from..].iter().rposition(|b| within(self.doc, node, b.0)).map_or(0, |k| k + 1),
            None => boxes.len() - from,
        };
        if n > 0 {
            let (start, end) = (if from == 0 { 0 } else { boxes[from - 1].1 }, boxes[from + n - 1].1);
            lines.extend(held.drain(start as usize..end as usize));
            boxes.drain(from..from + n);
            boxes[from..].iter_mut().for_each(|b| b.1 -= end - start);
        }
    }

    /// The background and the borders of the box at the fragment `i`. `line`: it goes in the lines, not in the blocks.
    fn decor(&mut self, f: &Fragment, i: usize, style: &ComputedStyle, line: bool) {
        if style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) {
            return;
        }
        let b = border_box(f);
        // The properties that few elements use.
        let set = if self.page.layers && style.has(groups::BOX) { Some(style.pictures()) } else { None };
        // A box outside the canvas has nothing to draw: no shape, no dash, no text of its own. A shadow or an outline can reach in.
        let by = if set.is_some() { self.spill(style) } else { [0; 4] };
        if (IRect { x0: b.x0 - by[0], y0: b.y0 - by[1], x1: b.x1 + by[2], y1: b.y1 + by[3] }).intersect(self.view).is_empty() {
            return;
        }
        let sliced = if f.end as usize == i + 1 && self.tree.kind(f.node) == Kind::Inline { self.slice(f, i, style, set.is_some()) } else { None };
        let style = sliced.as_ref().unwrap_or(style);
        let control = if !line && self.page.controls { controls::of(&self.tree, f.node) } else { None };
        let native = control.filter(|&c| is_native(style, c));
        if let Some(c) = native {
            self.native(f, b, c);
        } else {
            let round = radii(self.tree.styles, style, f, b);
            let bg = ink(style.color(Property::BackgroundColor));
            match set {
                Some(set) => self.rare_decor(f, i, set, style, line, (b, round, bg)),
                None => {
                    let mut edge = Bleed::Own;
                    if bg >> 24 != 0 && f.node != self.propagated {
                        match round {
                            Some(s) => {
                                edge = self.edge_of(f, style, 1);
                                self.open_edge(line, s, edge);
                                if sliced.is_some() || edge == Bleed::Cut {
                                    self.cut_rect(line, s, bg);
                                } else {
                                    self.fill(line, edge.background(s), bg);
                                }
                            }
                            None => self.rect(line, b, bg),
                        }
                    }
                    self.borders(line, b, style, round, edge);
                    self.close_edge(line, round, edge);
                }
            }
        }
        if let Some(c) = control {
            self.control(f, style, c, native.is_some());
        }
        if sliced.is_some() {
            self.strip = None;
        }
    }

    /// The style of the piece `i` of an inline box that is on more than one line, if the edges or the pictures of the box show that: only the first
    /// piece has a left edge, and only the last one has a right edge. It also sets `strip`.
    #[inline(never)]
    fn slice(&mut self, f: &Fragment, i: usize, style: &ComputedStyle, rare: bool) -> Option<ComputedStyle> {
        use Property as P;
        let edges = [P::BorderLeftWidth, P::BorderRightWidth, P::BorderTopLeftRadius, P::BorderTopRightRadius, P::BorderBottomRightRadius, P::BorderBottomLeftRadius];
        if !rare && edges.iter().all(|&p| matches!(style.get(p), Value::Initial | Value::Length(Length::Px(0.0)))) {
            return None;
        }
        let (mut before, mut total, mut first, mut last) = (0.0, 0.0, true, i);
        for (j, piece) in self.lay.of(f.node).filter(|(_, p)| p.kind == FragmentKind::Box) {
            if j < i {
                before += piece.rect.w;
                first = false;
            }
            total += piece.rect.w;
            last = j;
        }
        if first && last == i {
            return None;
        }
        let x = f.rect.x - before;
        self.strip = Some((snap(x), snap(x + total)));
        Some(style.sliced(!first, last != i))
    }

    /// The box that the pictures of a background are placed in: `origin` of the fragment `f` with the border box `b`. The pieces of an inline box
    /// share one, as if they were in a row.
    fn placed_in(&self, origin: &str, f: &Fragment, b: IRect, style: &ComputedStyle) -> IRect {
        match self.strip {
            Some((x0, x1)) => backgrounds::named(origin, IRect { x0, x1, ..b }, self.tree.style(f.node), None).r,
            None => backgrounds::named(origin, b, style, None).r,
        }
    }

    /// `Bleed` for a box with round corners and a background of so many `things`: a color and pictures. Chrome does nothing for the box of an inline element.
    #[inline(never)]
    fn edge_of(&self, f: &Fragment, style: &ComputedStyle, things: usize) -> Bleed {
        if style.get(Property::Display) == Value::Keyword(Keyword::Inline) && self.tree.kind(f.node) == Kind::Inline { Bleed::Own } else { edge_of(style, things) }
    }

    /// `decor` of a box with a property that few elements use: a shadow, a picture, a mask, a border image.
    #[inline(never)]
    fn rare_decor(&mut self, f: &Fragment, i: usize, set: Pictures, style: &ComputedStyle, line: bool, (b, round, bg): (IRect, Option<Shape>, u32)) {
        // A table cell with nothing in it.
        if set.find(Property::EmptyCells).is_some() && style.get(Property::Display) == Value::Keyword(Keyword::TableCell) && f.end as usize == i + 1 && style.get(Property::BorderCollapse) != Value::Keyword(Keyword::Collapse) {
            return;
        }
        // A mask over a plain color draws the color itself, and a mask that is not here (yet) hides it.
        let masked = icon(set, style) && self.mask(f, set, line, b, bg);
        let shadow = set.get(Property::BoxShadow);
        if let Value::Grid(i) = shadow {
            self.box_shadows(line, f, i, style, b, round, false);
        }
        let own = f.node != self.propagated;
        let n = pictures(self.tree.styles, set);
        let things = usize::from(bg >> 24 != 0) + n;
        let inside = matches!(shadow, Value::Grid(i) if matches!(self.tree.styles.grid(i), bare_css::grid::Grid::Shadows(l) if l.iter().any(|s| s.inset)));
        let edge = match round {
            // A clip to the padding and a shadow inside the box are one more thing each to do in the layer.
            Some(_) if own && !masked && things > 0 && set.find(Property::BorderImageSource).is_none() => match self.edge_of(f, style, things + usize::from(set.find(Property::BackgroundClip).is_some()) + usize::from(inside)) {
                // No border: the picture and what is under it are cut once.
                Bleed::Own if things > 1 && borderless(style) => Bleed::Shared,
                e => e,
            },
            _ => Bleed::Own,
        };
        if let Some(s) = round {
            self.open_edge(line, s, edge);
        }
        if own && !masked && layered(self.tree.styles, set) {
            self.layers(line, set, Boxed { f, i, style, b, round, edge, canvas: None }, bg);
        } else if own && !masked {
            let under = round.map(|s| edge.background(s));
            if bg >> 24 != 0 {
                match under {
                    Some(s) if edge == Bleed::Cut || n > 0 && matches!(edge, Bleed::Under(_)) => self.cut_rect(line, s, bg),
                    Some(s) => self.fill(line, s, bg),
                    None => self.rect(line, b, bg),
                }
            }
            self.background_image(f, set, line, b, style, under);
        }
        if let Value::Grid(i) = shadow {
            self.box_shadows(line, f, i, style, b, round, true);
        }
        if set.find(Property::BorderImageSource).is_none() || !self.border_image(line, set, b, style) {
            self.borders(line, b, style, round, edge);
        }
        self.close_edge(line, round, edge);
        if set.find(Property::ColumnRuleStyle).is_some() {
            self.column_rules(f, i, set, style, line);
        }
    }

    /// `column-rule`: a line in the middle of each gap that has a column after it.
    #[cold]
    fn column_rules(&mut self, f: &Fragment, i: usize, set: Pictures, style: &ComputedStyle, line: bool) {
        let Value::Keyword(kind) = set.get(Property::ColumnRuleStyle) else { return };
        let width = effects::width_of(set, Property::ColumnRuleWidth).round() as i32;
        let color = match set.find(Property::ColumnRuleColor) {
            Some(Value::Color(c)) => ink(c),
            _ => ink(style.color(Property::TextColor)),
        };
        let area = content_box(f, style);
        let Some((_, w, gap)) = bare_layout::columns::used(&self.tree, style, (area.x1 - area.x0) as f32) else { return };
        if width <= 0 || matches!(kind, Keyword::None | Keyword::Hidden) {
            return;
        }
        // A box that spans the columns ends the lines, and new ones start below it. A run: its top, its bottom and its last column.
        let frags = self.frags;
        let (mut run, mut j) = ((area.y0 as f32, area.y0 as f32, 0), i + 1);
        while j <= f.end as usize {
            let kid = frags.get(j).filter(|_| j < f.end as usize);
            let spans = kid.is_some_and(|k| k.kind == FragmentKind::Box && self.tree.style(k.node).has(groups::LAYOUT) && self.tree.style(k.node).pictures().find(Property::ColumnSpan).is_some());
            if spans || kid.is_none() {
                let bottom = if kid.is_none() { area.y1 as f32 } else { run.1 };
                for k in 1..=run.2 {
                    let x = snap(area.x0 as f32 + k as f32 * (w + gap) - gap / 2.0 - width as f32 / 2.0);
                    let r = IRect { x0: x, y0: snap(run.0), x1: x + width, y1: snap(bottom) };
                    let none = frames::Side { w: 0, style: Keyword::None, color: 0 };
                    self.frame(line, r, None, [none, none, none, frames::Side { w: width, style: kind, color }]);
                }
            }
            let Some(k) = kid else { break };
            if spans {
                run = (k.rect.y + k.rect.h, k.rect.y + k.rect.h, 0);
            } else {
                run.1 = run.1.max(k.rect.y + k.rect.h);
                run.2 = run.2.max(((k.rect.x - area.x0 as f32 + 0.5) / (w + gap)).max(0.0) as i32);
            }
            j = k.end as usize;
        }
    }

    /// The layer for the picture number `id` of the style, if it has arrived and has a size to draw.
    /// It goes into the list as a layer in the box `b` of the fragment `f`, with the picture placed in `area`.
    fn box_layer(&mut self, line: bool, f: &Fragment, set: Pictures, props: crate::layer::Props, id: f32, area: IRect, b: IRect, color: u32) {
        let Some(bitmap) = self.doc.css_image(id as u32) else { return };
        let bitmap = bitmap.clone();
        let Some((tile, origin, repeat)) = crate::layer::geometry(&set, props, (bitmap.0, bitmap.1), area, true) else { return };
        let one = crate::layer::single(&set, props, &bitmap, (area, loose(f, area)), (b, loose(f, b)));
        let at = self.list.layers.len() as u32;
        self.list.layers.push(crate::layer::Layer { bitmap, tile, origin, repeat, color, part: one.map(|o| o.1) });
        self.push(line, Item::Layer { r: one.map_or(b, |o| o.0), at });
    }

    /// `mask-image`: the background color of the box, through the alpha of the picture. Gives `true` when the box has a mask: then the plain
    /// color and the background image are not drawn. A mask whose picture has not arrived hides the color (CSS Masking: it is a transparent
    /// layer). The border, the text and the children are not masked.
    #[inline(never)]
    fn mask(&mut self, f: &Fragment, set: Pictures, line: bool, b: IRect, bg: u32) -> bool {
        let Value::Number(id) = set.get(Property::MaskImage) else { return false };
        if bg >> 24 != 0 && f.node != self.propagated {
            self.box_layer(line, f, set, crate::layer::MASK, id, b, b, crate::wide::plain(bg));
        }
        true
    }

    /// `background-image`: the picture over the background color, positioned in the padding box and cut by the border box.
    #[inline(never)]
    fn background_image(&mut self, f: &Fragment, set: Pictures, line: bool, b: IRect, style: &ComputedStyle, round: Option<Shape>) {
        let area = self.placed_in("padding-box", f, b, style);
        let b = in_view_of_border(style, b);
        let id = match set.get(Property::BackgroundImage) {
            Value::Number(id) => id,
            Value::Grid(i) => return self.gradient(line, i, set, style, b, (area, loose(f, area)), round),
            _ => return,
        };
        let Some(s) = round else { return self.box_layer(line, f, set, crate::layer::BACKGROUND, id, area, b, 0) };
        self.cut(line, s);
        self.box_layer(line, f, set, crate::layer::BACKGROUND, id, area, b, 0);
        self.uncut(line, s);
    }

    /// The gradient `Grid::Gradient` at `i`, painted in `b` with its tiles placed in `area`.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn gradient(&mut self, line: bool, i: u32, set: Pictures, style: &ComputedStyle, b: IRect, (area, free): (IRect, [f64; 4]), round: Option<Shape>) {
        let bare_css::grid::Grid::Gradient(css) = self.tree.styles.grid(i) else { return };
        if b.intersect(self.view).is_empty() {
            return;
        }
        let size = ((area.x1 - area.x0).max(0) as u32, (area.y1 - area.y0).max(0) as u32);
        let Some((tile, origin, repeat)) = crate::layer::geometry(&set, crate::layer::BACKGROUND, size, area, false) else { return };
        let mut paint = crate::gradient::Paint::new(css, tile, origin, repeat, style.color(Property::TextColor), &mut self.list.ramp);
        let p = crate::layer::BACKGROUND;
        let last = |i: usize, repeat| {
            let len = |v, base: f64| crate::layer::len(set.get(v), base as f32);
            crate::layer::last(len(p.size[i], free[i + 2] - free[i]), repeat, |room| len(p.position[i], room.into()).unwrap_or(0.0), (free[i], free[i + 2]), ([area.x0, area.y0][i], [area.x1, area.y1][i]))
        };
        paint.end((last(0, repeat.0), last(1, repeat.1)));
        if let Some(shape) = round {
            paint.shape = self.list.shapes.len() as u32;
            self.list.shapes.push(shape);
        }
        let at = self.list.gradients.len() as u32;
        self.list.gradients.push(paint);
        self.push(line, Item::Gradient { r: b, at });
    }

    /// The pictures of the element whose background is the canvas: they cover the whole page, under all the boxes. The tiles are placed in
    /// the box of the root element (CSS Backgrounds 3, 2.11).
    #[inline(never)]
    fn canvas_picture(&mut self, root: NodeId) {
        let Some(style) = self.tree.styles.style(self.propagated) else { return };
        let set = style.pictures();
        if set.find(Property::BackgroundImage).is_none() {
            return;
        }
        let Some(i) = self.frags.iter().position(|f| f.node == root) else { return };
        let (f, view) = (self.frags[i], self.view);
        let Some(root_style) = self.tree.styles.style(root) else { return };
        if layered(self.tree.styles, set) {
            let boxed = Boxed { f: &f, i, style: root_style, b: border_box(&f), round: None, edge: Bleed::Own, canvas: Some(view) };
            return self.layers(false, set, boxed, 0);
        }
        let area = padding_box(&f, root_style);
        match set.get(Property::BackgroundImage) {
            Value::Grid(i) => self.gradient(false, i, set, style, view, (area, [area.x0, area.y0, area.x1, area.y1].map(f64::from)), None),
            Value::Number(id) => self.box_layer(false, &f, set, crate::layer::BACKGROUND, id, area, view, 0),
            _ => {}
        }
    }

    /// `shadows`, for a piece of an inline box on more than one line too: that shows its part of the shadow of all the pieces in a row.
    #[allow(clippy::too_many_arguments)]
    fn box_shadows(&mut self, line: bool, f: &Fragment, i: u32, style: &ComputedStyle, b: IRect, round: Option<Shape>, inset: bool) {
        let Some((x0, x1)) = self.strip else { return self.shadows(line, i, style, b, round, inset) };
        let by = self.spill(style);
        let clip = IRect { x0: if x0 < b.x0 { b.x0 } else { b.x0 - by[0] }, y0: b.y0 - by[1], x1: if x1 > b.x1 { b.x1 } else { b.x1 + by[2] }, y1: b.y1 + by[3] };
        let (style, b) = (self.tree.style(f.node), IRect { x0, x1, ..b });
        self.push(line, Item::PushClip(clip));
        self.shadows(line, i, style, b, radii(self.tree.styles, style, f, b), inset);
        self.push(line, Item::PopClip);
    }

    /// `box-shadow` (the list `Grid::Shadows` at `i`): the outer shadows under the background, outside the border box (`inset` false), or the
    /// inset ones over the background, inside the padding box (`inset` true).
    #[inline(never)]
    fn shadows(&mut self, line: bool, i: u32, style: &ComputedStyle, b: IRect, round: Option<Shape>, inset: bool) {
        let bare_css::grid::Grid::Shadows(list) = self.tree.styles.grid(i) else { return };
        let list = list.clone();
        let w = |p| style.px(p).max(0.0).floor() as i32;
        let border = round.unwrap_or(Shape::square(b));
        let edge = if inset { border.inset(w(Property::BorderTopWidth), w(Property::BorderRightWidth), w(Property::BorderBottomWidth), w(Property::BorderLeftWidth)) } else { border };
        let px = |l| if let Length::Px(x) = l { x } else { 0.0 };
        let opaque = style.color(Property::BackgroundColor).a == 255;
        // The first shadow paints on top, so the last one goes first.
        for s in list.iter().rev().filter(|s| s.inset == inset) {
            let c = s.color.unwrap_or(style.color(Property::TextColor));
            let (blur, dx, dy) = (px(s.blur).max(0.0), px(s.x), px(s.y));
            let color = ink(c);
            // How much the box grows.
            let e = if inset { -px(s.spread) } else { px(s.spread) };
            let r = [edge.r.x0, edge.r.y0, edge.r.x1, edge.r.y1].map(|v| v as f32);
            if color >> 24 == 0 || edge.r.is_empty() {
                continue;
            }
            let soft = [r[0] - e + dx, r[1] - e + dy, r[2] + e + dx, r[3] + e + dy];
            // A corner that is sharper than the spread grows less, so it does not jump from square to round. A box that is nearly all corner
            // keeps its form (CSS Backgrounds 4, "outset-adjusted border radius").
            let (bw, bh) = (r[2] - r[0], r[3] - r[1]);
            let grow = |i: usize| {
                let (q, pair) = (edge.rad[i], &edge.rad[i & !1..][..2]);
                let covers = 2.0 * (pair[0] / bw).min(pair[1] / bh);
                match q {
                    q if q <= 0.0 => 0.0,
                    q if q < e && covers <= 1.0 => q + e * (1.0 - (1.0 - q / e).powi(3) * (1.0 - covers.powi(3))),
                    q => (q + e).max(0.0),
                }
            };
            let whole = soft.map(|v| v.round() as i32);
            let whole = IRect { x0: whole[0], y0: whole[1], x1: whole[2], y1: whole[3] };
            let rad = std::array::from_fn(grow);
            let shape = if whole.is_empty() { Shape::square(IRect { x0: 0, y0: 0, x1: 0, y1: 0 }) } else { Shape::new(whole, rad) };
            // An opaque background hides the shadow under a round edge better than a cut does: Chrome cuts one pixel further in.
            let hole = if !inset && !edge.is_square() && opaque { edge.inset(1, 1, 1, 1) } else { edge };
            // The deviation of the blur is half of its length (CSS Backgrounds 3, 7.1.1).
            let sigma = blur / 2.0;
            if sigma == 0.0 && soft.iter().all(|v| v.fract() == 0.0) {
                let (outer, inner) = if inset { (edge, shape) } else { (shape, hole) };
                if !outer.r.is_empty() && !outer.r.intersect(self.view).is_empty() {
                    let at = self.list.shapes.len() as u32;
                    self.list.shapes.extend([outer, inner]);
                    self.push(line, Item::Shadow { shape: at, color, inset });
                }
                continue;
            }
            let far = if inset { 0 } else { (sigma * crate::shadow::REACH).ceil() as i32 + 1 };
            let seen = if inset { edge.r } else { IRect { x0: whole.x0 - far, y0: whole.y0 - far, x1: whole.x1 + far, y1: whole.y1 + far } };
            if !inset && (soft[0] >= soft[2] || soft[1] >= soft[3]) || seen.intersect(self.view).is_empty() {
                continue;
            }
            // Around the hole Chrome fills up to `blur` past the box, and as far as the shadow moves.
            let f = blur + e.max(0.0);
            let frame = [r[0] - f + dx - dx.max(0.0), r[1] - f + dy - dy.max(0.0), r[2] + f + dx - dx.min(0.0), r[3] + f + dy - dy.min(0.0)];
            let at = self.list.casts.len() as u32;
            self.list.casts.push(crate::shadow::Cast { edge: hole, soft, rad: shape.rad, frame, sigma, inset, color });
            self.push(line, Item::Cast(at));
        }
    }

    fn borders(&mut self, line: bool, b: IRect, style: &ComputedStyle, round: Option<Shape>, edge: Bleed) {
        #[derive(Clone, Copy, PartialEq)]
        enum Dash {
            Solid,
            Dashed,
            Dotted,
            /// Two tones, or two lines (`frames.rs`).
            Relief,
        }
        let side = |w: Property, s: Property, c: Property| -> (i32, u32, Dash) {
            let w = style.px(w);
            match style.get(s) {
                Value::Keyword(Keyword::None | Keyword::Hidden) => (0, 0, Dash::Solid),
                _ if w <= 0.0 => (0, 0, Dash::Solid),
                // The computed width is a whole number already (`Styles` snaps it, as Chrome does).
                Value::Keyword(Keyword::Dashed) => (w as i32, ink(style.color(c)), Dash::Dashed),
                Value::Keyword(Keyword::Dotted) => (w as i32, ink(style.color(c)), Dash::Dotted),
                Value::Keyword(Keyword::Double | Keyword::Groove | Keyword::Ridge | Keyword::Inset | Keyword::Outset) => (w as i32, ink(style.relief(c as usize - Property::BorderTopColor as usize)), Dash::Relief),
                _ => (w as i32, ink(style.color(c)), Dash::Solid),
            }
        };
        let (top, tc, td) = side(Property::BorderTopWidth, Property::BorderTopStyle, Property::BorderTopColor);
        let (right, rc, rd) = side(Property::BorderRightWidth, Property::BorderRightStyle, Property::BorderRightColor);
        let (bottom, bc, bd) = side(Property::BorderBottomWidth, Property::BorderBottomStyle, Property::BorderBottomColor);
        let (left, lc, ld) = side(Property::BorderLeftWidth, Property::BorderLeftStyle, Property::BorderLeftColor);
        if top + right + bottom + left == 0 {
            return;
        }
        // Two sides of different colors meet in a miter. One pixel shows none.
        let miter = |a: i32, ac: u32, b: i32, bc: u32| ac != bc && a > 0 && b > 0 && (a > 1 || b > 1);
        let mixed = (tc != rc || rc != bc || bc != lc) && (round.is_some() || miter(top, tc, right, rc) || miter(right, rc, bottom, bc) || miter(bottom, bc, left, lc) || miter(left, lc, top, tc));
        if mixed || [td, rd, bd, ld].contains(&Dash::Relief) {
            let all = [(top, tc, Property::BorderTopStyle), (right, rc, Property::BorderRightStyle), (bottom, bc, Property::BorderBottomStyle), (left, lc, Property::BorderLeftStyle)];
            let sides = all.map(|(w, color, p)| frames::Side { w, style: if let Value::Keyword(k) = style.get(p) { k } else { Keyword::None }, color });
            return self.frame(line, b, round, sides);
        }
        let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
        // The sides cannot be thicker than the box.
        let top = top.min(h);
        let bottom = bottom.min(h - top);
        let left = left.min(w);
        let right = right.min(w - left);
        if let Some(outer) = round
            && td != Dash::Solid
            && (td, tc, top) == (rd, rc, right)
            && (td, tc, top) == (bd, bc, bottom)
            && (td, tc, top) == (ld, lc, left)
            && tc >> 24 != 0
            && self.round_dashes(line, outer, top, tc, td == Dash::Dotted)
        {
            return;
        }
        if let Some(outer) = round
            && tc == rc
            && rc == bc
            && bc == lc
        {
            self.list.shapes.push(if edge == Bleed::Shared { Shape::square(outer.r) } else { outer });
            self.list.shapes.push(outer.inset(top, right, bottom, left));
            if tc >> 24 != 0 {
                let shape = self.list.shapes.len() as u32 - 2;
                self.push(line, Item::Ring { shape, color: tc });
            } else {
                self.list.shapes.truncate(self.list.shapes.len() - 2);
            }
            return;
        }
        // One line all around, for a box that a transform moves by a part of a pixel: the sides share the pixels of the corners.
        if (!self.lay.slides.is_empty() || !self.lay.turns.is_empty()) && [td, rd, bd, ld] == [Dash::Solid; 4] && [rc, bc, lc] == [tc; 3] && [right, bottom, left] == [top; 3] && tc >> 24 != 0 {
            let outer = Shape::square(b);
            let shape = self.list.shapes.len() as u32;
            self.list.shapes.extend([outer, outer.inset(top, right, bottom, left)]);
            return self.push(line, Item::Ring { shape, color: tc });
        }
        let (y0, y1) = (b.y0 + top, b.y1 - bottom);
        // Each side as a rectangle, or as dashes along it.
        let side = |this: &mut Self, r: IRect, horizontal: bool, width: i32, color: u32, dash: Dash| match dash {
            Dash::Solid => this.rect(line, r, color),
            _ => this.dashes(line, r, horizontal, width, color, dash == Dash::Dotted),
        };
        // A dashed side runs the whole length of the box, as in Chrome, and the sides next to it overlap in the corners. A solid one does too: that shows
        // when the edges are between two pixels.
        let turned = !self.lay.turns.is_empty() && {
            let c = if top > 0 { tc } else { bc };
            c >> 24 == 255 && (left == 0 || lc == c) && (right == 0 || rc == c) && (bottom == 0 || bc == c)
        };
        let across = |d: Dash, full: IRect, short: IRect| if d == Dash::Solid && !turned { short } else { full };
        if top > 0 {
            side(self, IRect { y1: b.y0 + top, ..b }, true, top, tc, td);
        }
        if bottom > 0 {
            side(self, IRect { y0: b.y1 - bottom, ..b }, true, bottom, bc, bd);
        }
        if left > 0 {
            side(self, across(ld, IRect { x1: b.x0 + left, ..b }, IRect { x1: b.x0 + left, y0, y1, ..b }), false, left, lc, ld);
        }
        if right > 0 {
            side(self, across(rd, IRect { x0: b.x1 - right, ..b }, IRect { x0: b.x1 - right, y0, y1, ..b }), false, right, rc, rd);
        }
    }

    /// The `dashed` or `dotted` border of a rounded box whose four sides are the same. As in Chrome, the dashes go along the whole
    /// middle line of the border from the left end of the top side, clockwise, and a dash is cut square to the line. The pattern is
    /// the one of `dashes`, with the gap chosen to close the loop. A round dot (a `dotted` border from 4 px up) is centered on its
    /// place, a dash starts there. Gives false (nothing drawn) when the line is too short for one dash.
    fn round_dashes(&mut self, line: bool, shape: Shape, width: i32, color: u32, dotted: bool) -> bool {
        let w = width as f32;
        let dots = dotted && width >= 4;
        let (r, q) = (shape.r, shape.rad);
        let h = w / 2.0;
        let path = outline([r.x0 as f32 + h, r.y0 as f32 + h, r.x1 as f32 - h, r.y1 as f32 - h], q.map(|v| (v - h).max(0.0)));
        let (dash, gap) = match () {
            _ if dotted => (w, w),
            _ if width >= 3 => (2.0 * w, w),
            _ => (3.0 * w, 2.0 * w),
        };
        // Chrome counts the dashes with the length cut to a whole number (`SelectBestDashGap`, for a closed path).
        let len = path.last().expect("an outline has points")[4].floor();
        let low = (len / (dash + gap)).floor();
        if low < 1.0 {
            return false;
        }
        let gap_of = |n: f32| (len - n * dash) / n;
        let (n, gap) = if gap_of(low + 1.0) <= 0.0 || (gap_of(low) - gap).abs() < (gap_of(low + 1.0) - gap).abs() { (low, gap_of(low)) } else { (low + 1.0, gap_of(low + 1.0)) };
        let v = self.view;
        let (vx0, vy0, vx1, vy1) = (v.x0 as f32 - w, v.y0 as f32 - w, v.x1 as f32 + w, v.y1 as f32 + w);
        let mut path_of_dots = Vec::new();
        // As in `dashes`: the step between two round dots is a little shorter.
        let step = dash + gap - if dots { 0.01 } else { 0.0 };
        for k in 0..n as u32 {
            let (a, z) = (k as f32 * step, k as f32 * step + dash);
            let at = self.list.points.len() as u32;
            if dots {
                let [x, y, ..] = sample(&path, a);
                if x >= vx0 && x <= vx1 && y >= vy0 && y <= vy1 {
                    path_of_dots.extend([Verb::Move((x, y)), Verb::Line((x, y))]);
                }
                continue;
            }
            let mut outer = vec![sample(&path, a)];
            outer.extend(path.iter().filter(|p| p[4] > a && p[4] < z).copied());
            outer.push(sample(&path, z));
            // The box of the dash, and a dash outside the canvas is not made.
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in &outer {
                (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
            }
            if x1 + w < vx0 || x0 - w > vx1 || y1 + w < vy0 || y0 - w > vy1 {
                continue;
            }
            self.list.points.extend(outer.iter().map(|p| (p[0] - h * p[2], p[1] - h * p[3])));
            self.list.points.extend(outer.iter().rev().map(|p| (p[0] + h * p[2], p[1] + h * p[3])));
            let n = self.list.points.len() as u32 - at;
            self.push(line, Item::Poly { at, n, color, evenodd: false });
        }
        if dots {
            self.round_dots(line, &path_of_dots, w, color);
        }
        true
    }

    /// A `dashed` or `dotted` side, as Chrome draws it (`StyledStrokeData`, `EnforceDotsAtEndpoints`).
    fn dashes(&mut self, line: bool, r: IRect, horizontal: bool, width: i32, color: u32, dotted: bool) {
        let (start, len) = if horizontal { (r.x0, r.x1 - r.x0) } else { (r.y0, r.y1 - r.y0) };
        let (lo, hi) = if horizontal { (self.view.x0, self.view.x1) } else { (self.view.y0, self.view.y1) };
        if len <= 0 || r.intersect(self.view).is_empty() {
            return;
        }
        let side = |a: i32, z: i32| if horizontal { IRect { x0: start + a, x1: start + z, ..r } } else { IRect { y0: start + a, y1: start + z, ..r } };
        if dotted && width <= 3 {
            // Square dots on whole pixels, one width apart. There is a dot at each end, and the rest is put between them: the space that
            // is left goes to the two ends.
            let step = 2 * width;
            let more = i32::from(width == 3 && len % step == 0);
            self.rect(line, side(0, (width + more).min(len)), color);
            self.rect(line, side((len - width - more).max(0), len), color);
            let mut at = match (width, len % step) {
                (1, 0) => 1,
                (1, _) => 2,
                (2, 0 | 1) => 3,
                (2, rest) => rest + 2,
                (_, 0) => 7,
                (_, 1 | 2) => 5,
                (_, 3) => 6,
                _ => 7,
            };
            let end = len - width;
            at += ((lo - start - at) / step - 1).max(0) * step;
            while at < end && start + at < hi {
                if at + width <= end {
                    self.rect(line, side(at, at + width), color);
                }
                at += step;
            }
            return;
        }
        let (long, w) = (len as f32, width as f32);
        // A dash is 3 times the width for a width under 3, and 2 times above. The gap starts as 2 and 1 times.
        let (dash, gap) = match () {
            _ if dotted => (w, w),
            _ if width >= 3 => (2.0 * w, w),
            _ => (3.0 * w, 2.0 * w),
        };
        if !dotted && long <= 2.0 * dash {
            return self.rect(line, r, color);
        }
        let (n, dash, gap) = if dotted && long < 2.0 * w {
            (1.0, dash, gap)
        } else if long <= 2.0 * dash + gap {
            // Two dashes with a smaller gap, or all of it smaller.
            if dotted { (2.0, dash, long - 2.0 * dash) } else { (2.0, dash * long / (2.0 * dash + gap), gap * long / (2.0 * dash + gap)) }
        } else {
            let (n, gap) = best_gap(long, dash, gap);
            (n, dash, gap)
        };
        // Chrome makes the step between two round dots this much shorter, so that the last one is not lost.
        let step = dash + gap - if dotted { 0.01 } else { 0.0 };
        let from = ((lo - start) as f32 / step - 2.0).max(0.0) as u32;
        let shown = (from..n as u32).map(|k| k as f32 * step).take_while(|at| start as f32 + at <= hi as f32);
        if dotted {
            if len == 2 * width {
                // No gap: one line with round ends.
                let (a, z) = (start as f32 + w / 2.0, start as f32 + 1.5 * w);
                let path = if horizontal { [(a, r.y0), (z, r.y0)].map(|(x, y)| (x, y as f32 + w / 2.0)) } else { [(r.x0, a), (r.x0, z)].map(|(x, y)| (x as f32 + w / 2.0, y)) };
                return self.round_dots(line, &[Verb::Move(path[0]), Verb::Line(path[1])], w, color);
            }
            let mid = if horizontal { (r.y0 + r.y1) as f32 / 2.0 } else { (r.x0 + r.x1) as f32 / 2.0 };
            let path: Vec<Verb> = shown
                .flat_map(|at| {
                    let c = start as f32 + at + w / 2.0;
                    let c = if horizontal { (c, mid) } else { (mid, c) };
                    [Verb::Move(c), Verb::Line(c)]
                })
                .collect();
            return self.round_dots(line, &path, w, color);
        }
        // One outline for all of them: a dash covers a part of the pixels at its ends.
        let (c0, c1) = if horizontal { (r.y0 as f32, r.y1 as f32) } else { (r.x0 as f32, r.x1 as f32) };
        let first = self.list.segs.len();
        for at in shown {
            let (a, z) = (start as f32 + at, start as f32 + at + dash);
            let p = if horizontal { [(a, c0), (z, c0), (z, c1), (a, c1)] } else { [(c0, a), (c1, a), (c1, z), (c0, z)] };
            self.list.segs.extend((0..4).map(|k| Seg::Line(p[k], p[(k + 1) % 4])));
        }
        self.filled(line, first, color, false);
    }

    /// Round dots: each is a line of no length in `path`, with round ends.
    fn round_dots(&mut self, line: bool, path: &[Verb], width: f32, color: u32) {
        let pen = crate::stroke::Pen { half: width / 2.0, cap: 1, join: 0, miter: 4.0 };
        let segs = crate::svg::segs(&crate::stroke::outline(path, pen, 1.0), true);
        let first = self.list.segs.len();
        self.list.segs.extend_from_slice(&segs);
        self.filled(line, first, color, path.len() == 2);
    }

    /// Fill the outline that the pieces from `first` on make.
    fn filled(&mut self, line: bool, first: usize, color: u32, convex: bool) {
        let n = (self.list.segs.len() - first) as u32;
        if n > 0 {
            self.push(line, Item::Path { at: first as u32, n, color, how: crate::svg::How::Fill { evenodd: false, convex, hull: false } });
        }
    }

    fn fill(&mut self, line: bool, s: Shape, color: u32) {
        if color >> 24 != 0 && !s.r.intersect(self.view).is_empty() {
            let shape = self.list.shapes.len() as u32;
            self.list.shapes.push(s);
            self.push(line, Item::Fill { shape, color });
        }
    }

    fn open_edge(&mut self, line: bool, s: Shape, edge: Bleed) {
        if edge == Bleed::Shared {
            self.push(line, Item::PushClip(s.r));
            let at = self.list.shapes.len() as u32;
            self.list.shapes.push(s);
            self.push(line, Item::PushEdge(at));
        }
    }

    fn close_edge(&mut self, line: bool, s: Option<Shape>, edge: Bleed) {
        if let Some(s) = s.filter(|_| edge == Bleed::Shared) {
            self.uncut(line, s);
        }
    }

    /// A round border of `width` pixels around `s`, in `color`.
    fn ring(&mut self, s: Shape, width: i32, color: u32) {
        let shape = self.list.shapes.len() as u32;
        self.list.shapes.push(s);
        self.list.shapes.push(s.inset(width, width, width, width));
        self.list.items.push(Item::Ring { shape, color });
    }

    /// The shapes of the box, if it is an `<svg>` that shows. Not inline: it runs for each box of a page that has an `<svg>`.
    #[inline(never)]
    fn svg_of(&mut self, f: &Fragment, style: &ComputedStyle, i: usize) {
        if i > 0 && matches!(self.doc.data(f.node), NodeData::Element { name, .. } if Some(*name) == self.svg) && style.get(Property::Visibility) == Value::Keyword(Keyword::Visible) {
            self.svg(f, style);
        }
    }

    /// The picture of the box, if it is an `<img>`, a `<canvas>` or a `<video>` (its current frame) that has one and shows. Not inline: it runs
    /// for each box of a page that has a picture.
    #[inline(never)]
    fn picture(&mut self, f: &Fragment, style: &ComputedStyle, i: usize) {
        let video = matches!(self.doc.data(f.node), NodeData::Element { name, .. } if Some(*name) == self.video);
        if i == 0 || !(video || matches!(self.doc.data(f.node), NodeData::Element { name, .. } if Some(*name) == self.img || Some(*name) == self.canvas)) || style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) {
            return;
        }
        let Some(bitmap) = self.doc.image(f.node) else { return };
        let (b, w) = (padding_box(f, style), |p| style.px(p).max(0.0).floor() as i32);
        let r = IRect { x0: b.x0 + w(Property::PaddingLeft), y0: b.y0 + w(Property::PaddingTop), x1: b.x1 - w(Property::PaddingRight), y1: b.y1 - w(Property::PaddingBottom) };
        if r.is_empty() || r.intersect(self.view).is_empty() {
            return;
        }
        let sharp = matches!(style.picture(Property::ImageRendering), Value::Keyword(Keyword::Pixelated | Keyword::CrispEdges));
        // A video keeps its aspect ratio: `object-fit: contain` is its default (HTML, the rendering section).
        let fit = match style.get(Property::ObjectFit) {
            Value::Keyword(Keyword::Fill) if video => Value::Keyword(Keyword::Contain),
            v => v,
        };
        let at_place = if style.has(groups::BOX) { style.pictures().find(Property::ObjectPosition) } else { None };
        let own = bitmap.2.own().filter(|o| o.w > 0.0 && o.h > 0.0).map_or((bitmap.0 as f32, bitmap.1 as f32), |o| (o.w, o.h));
        let (fitted, room) = fitted_image(r, svg_area(f, style), own, fit, |w, h| match at_place {
            Some(v) => effects::placed(self.tree.styles, v, w, h),
            None => (w / 2.0, h / 2.0),
        });
        let at = self.list.images.len() as u32;
        self.list.images.push((bitmap.clone(), sharp, room));
        let round = self.content_round(f, style, r);
        let cut = fitted != r || round.is_some();
        if cut { self.list.items.push(Item::PushClip(r)); }
        if let Some(s) = round {
            self.list.items.push(Item::PushRound(self.list.shapes.len() as u32));
            self.list.shapes.push(s);
        }
        self.list.items.push(Item::Image { r: fitted, at });
        if round.is_some() { self.list.items.push(Item::PopRound); }
        if cut { self.list.items.push(Item::PopClip); }
    }

    /// The round corners of the box, which cut its content `r`.
    fn content_round(&self, f: &Fragment, style: &ComputedStyle, r: IRect) -> Option<Shape> {
        let b = border_box(f);
        radii(self.tree.styles, style, f, b).map(|s| s.inset(r.y0 - b.y0, b.x1 - r.x1, b.y1 - r.y1, r.x0 - b.x0)).filter(|s| !s.is_square())
    }

    /// The shapes of an `<svg>`, clipped to its content box unless `overflow` is `visible`.
    fn svg(&mut self, f: &Fragment, style: &ComputedStyle) {
        let cut = style.get(Property::OverflowX) != Value::Keyword(Keyword::Visible);
        let b = if cut { content_box(f, style) } else { self.view };
        if b.intersect(self.view).is_empty() {
            return;
        }
        let round = if cut { self.content_round(f, style, b) } else { None };
        let (doc, styles, used, list) = (self.doc, self.tree.styles, self.page.used, &mut *self.list);
        if cut { list.items.push(Item::PushClip(b)); }
        if let Some(s) = round {
            list.items.push(Item::PushRound(list.shapes.len() as u32));
            list.shapes.push(s);
        }
        let mut open = Vec::new();
        crate::svg::draw(doc, styles, used, f.node, svg_drawn(f, style), &mut |shape| list.svg_shape(shape, b, &mut open));
        if round.is_some() { list.items.push(Item::PopRound); }
        if cut { list.items.push(Item::PopClip); }
    }

    /// The mark of `resize` in the corner of the padding box `r`: two slanted lines, dark with a light edge.
    #[cold]
    fn grip(&mut self, r: IRect) {
        for (n, up) in [(7, 9), (3, 5)] {
            for i in 0..n {
                let (x, y) = (r.x1 - 3 - i, r.y1 - up + i);
                self.rect(false, IRect { x0: x, y0: y, x1: x + 1, y1: y + 1 }, 0x9900_0000);
                if i > 0 {
                    self.rect(false, IRect { x0: x + 1, y0: y, x1: x + 2, y1: y + 1 }, 0x99ff_ffff);
                }
            }
        }
    }

    /// The look of Chrome's own form controls, for a control whose style is the one of the UA style sheet (`is_native`).
    fn native(&mut self, f: &Fragment, b: IRect, c: Control) {
        let a = &self.tree.controls;
        let checked = match self.list.ticked.iter().find(|t| t.0 == f.node) {
            Some(t) => t.1,
            None => a.checked.is_some_and(|at| self.doc.attr(f.node, at).is_some()),
        };
        let off = bare_css::form::disabled(self.doc, f.node) == Some(true);
        let gray = if off { 0x4d76_7676 } else { 0xff76_7676 };
        let white = if off { 0x99ff_ffff } else { 0xffff_ffff };
        // `accent-color`, and the color of the mark on it: white, or dark gray where white is hard to see.
        let accent = match self.tree.style(f.node).pictures().find(Property::AccentColor) {
            Some(Value::Color(a)) if checked => a,
            Some(Value::Keyword(Keyword::CurrentColor)) if checked => self.tree.style(f.node).color(Property::TextColor),
            _ => Color { r: 0, g: 0x75, b: 0xff, a: 255 },
        };
        let (blue, light) = if off { (0x4d76_7676, white) } else { (ink(accent), if luminance(accent) <= 0.3 { 0xffff_ffff } else { 0xff3b_3b3b }) };
        // A check box and a radio button are the largest square in the middle of the box.
        let side = (b.x1 - b.x0).min(b.y1 - b.y0);
        let square = IRect { x0: b.x0 + (b.x1 - b.x0 - side) / 2, y0: b.y0 + (b.y1 - b.y0 - side) / 2, x1: 0, y1: 0 };
        let square = IRect { x1: square.x0 + side, y1: square.y0 + side, ..square };
        let (x, y, k) = (square.x0 as f32, square.y0 as f32, side as f32);
        match c {
            Control::Field | Control::TextArea | Control::Select => {
                // A 1 px border with the corner pixels left out: Chrome draws no more of the corner.
                let (m, e) = (IRect { x0: b.x0 + 1, x1: b.x1 - 1, ..b }, IRect { y0: b.y0 + 1, y1: b.y1 - 1, ..b });
                if off {
                    self.fill(false, Shape { under: [0.5; 4], ..Shape::new(b, [2.5; 8]) }, LIGHTEN);
                }
                // Skia puts a side in the middle of a pixel on the next pixel: white goes under the border at the right and the bottom.
                self.rect(false, IRect { x0: b.x0 + 1, y0: b.y0 + 1, x1: b.x1 - 1, y1: b.y1 - 1 }, white);
                if off {
                    self.rect(false, IRect { x0: b.x1 - 1, y0: b.y0 + 3, y1: b.y1 - 2, ..b }, white);
                    self.rect(false, IRect { x0: b.x0 + 3, y0: b.y1 - 1, x1: b.x1 - 2, ..b }, white);
                    self.rect(false, IRect { x0: b.x0, y0: b.y0 + 2, x1: b.x0 + 1, y1: b.y0 + 3 }, white);
                }
                let e = [IRect { x1: b.x0 + 1, ..e }, IRect { x0: b.x1 - 1, ..e }];
                self.rect(false, IRect { y1: b.y0 + 1, ..m }, gray);
                self.rect(false, IRect { y0: b.y1 - 1, ..m }, gray);
                self.rect(false, e[0], gray);
                self.rect(false, e[1], gray);
            }
            Control::Label | Control::Button | Control::Color => self.face(b, off),
            // The button is drawn with the text (`file_input`), also when the page styles the box. The bars are in `meters.rs`.
            Control::File | Control::Range | Control::Progress | Control::Meter => {}
            Control::Check { radio: false } => {
                self.under(Shape::new(square, [2.2; 8]), 0.2, off, white);
                if checked {
                    self.fill(false, Shape::new(square, [2.0; 8]), blue);
                    self.pen(&[(x + 0.2 * k, y + 0.5 * k), (x + 0.4 * k, y + 0.7 * k), (x + k - 0.2 * k, y + 0.2 * k)], 0.16 * k, light);
                } else {
                    self.ring(Shape::new(square, [2.5; 8]), 1, gray);
                }
            }
            Control::Check { radio: true } => {
                let s = Shape::new(square, [k / 2.0; 8]);
                self.under(s, 0.2, off, white);
                self.ring(s, 1, if checked { blue } else { gray });
                if checked {
                    self.fill(false, Shape { under: [0.2 * k; 4], ..s }, blue);
                }
            }
        }
    }

    /// The box of a button.
    fn face(&mut self, b: IRect, off: bool) {
        let s = Shape::new(b, [2.5; 8]);
        self.under(s, 0.5, off, if off { 0x4def_efef } else { 0xffef_efef });
        self.ring(s, 1, if off { 0x4d76_7676 } else { 0xff76_7676 });
    }

    /// The background of a control, `by` smaller than its border at each side, so that no edge shows around the border.
    fn under(&mut self, s: Shape, by: f32, off: bool, color: u32) {
        // A disabled control has a light layer under its colors (`PaintLightenLayer`).
        for color in off.then_some(LIGHTEN).into_iter().chain([color]) {
            self.fill(false, Shape { under: [by; 4], ..s }, color);
        }
    }

    /// A line through `points` with flat ends and sharp corners.
    fn pen(&mut self, points: &[(f32, f32)], width: f32, color: u32) {
        let path: Vec<Verb> = points.iter().enumerate().map(|(i, &p)| if i == 0 { Verb::Move(p) } else { Verb::Line(p) }).collect();
        let segs = crate::svg::segs(&crate::stroke::outline(&path, crate::stroke::Pen { half: width / 2.0, cap: 0, join: 0, miter: 4.0 }, 1.0), true);
        let first = self.list.segs.len();
        self.list.segs.extend_from_slice(&segs);
        self.filled(false, first, color, false);
    }

    /// The arrow of a `<select>` in the box `b`, also of one with a border or a background of the page (`NativeThemeBase::PaintMenuList`).
    fn arrow(&mut self, b: IRect, style: &ComputedStyle) {
        // The arrow is 8 px wide in the middle of 15 px at the end of the line.
        let edge = |p| style.px(p).max(0.0).floor() as i32;
        let x0 = if style.get(Property::Direction) == Value::Keyword(Keyword::Rtl) {
            (((b.x0 + edge(Property::BorderLeftWidth)) as f32) + 3.5) as i32
        } else {
            (((b.x1 - edge(Property::BorderRightWidth)) as f32) - 11.5) as i32
        };
        let middle = b.y0 + (b.y1 - b.y0) / 2;
        let mut a = IRect { x0, y0: middle - 2, x1: x0 + 8, y1: middle + 2 }.intersect(b);
        let (w, h) = (a.x1 - a.x0, a.y1 - a.y0);
        if w <= 0 || h <= 0 {
            return;
        }
        if (w, h) != (8, 4) {
            // It gets smaller, so that nothing of it is cut.
            let (w, h) = if (4 - h) * 2 > 8 - w { (h * 2, h) } else { (w, w / 2) };
            let (x0, y0) = (x0 + (8 - w) / 2, middle - h / 2);
            a = IRect { x0, y0, x1: x0 + w, y1: y0 + h };
        }
        let at = |x: i32, y: i32| (x as f32, y as f32);
        self.pen(&[at(a.x0, a.y0), at(a.x0 + (a.x1 - a.x0) / 2, a.y1), at(a.x1, a.y0)], 2.0, ink(style.color(Property::TextColor)));
    }

    /// The text of a control, then the mark of a field whose text the host draws.
    fn control(&mut self, f: &Fragment, style: &ComputedStyle, c: Control, native: bool) {
        match c {
            Control::File => return self.file_input(f, style),
            Control::Range | Control::Color | Control::Progress | Control::Meter => return self.bar(f, style, c, native),
            _ => {}
        }
        if c == Control::Select && style.get(Property::Appearance) != Value::Keyword(Keyword::None) {
            self.arrow(border_box(f), style);
        }
        self.control_text(f, style, c);
        if matches!(c, Control::Field | Control::TextArea) && self.list.hosted.iter().any(|h| h.0 == f.node) {
            self.list.items.push(Item::Field(f.node));
        }
    }

    /// The text of a control: the value of a field, its placeholder, the label of a button, the option of a select. It sits
    /// in the content box, one line, centered in the height, and the box clips it.
    fn control_text(&mut self, f: &Fragment, style: &ComputedStyle, c: Control) {
        let a = self.tree.controls;
        let get = |name: Option<_>| name.and_then(|at| self.doc.attr(f.node, at)).unwrap_or("");
        let mut m = Metrics::of(style);
        let part = self.tree.styles.generated(f.node, bare_css::selector::PLACEHOLDER);
        let mut own = style;
        let faint = || match part {
            Some(s) => (ink(s.color(Property::TextColor)), s.get(Property::Opacity)),
            None => (0xff75_7575, Value::Number(1.0)),
        };
        let mut ghost = |text: &str| {
            if let Some(s) = part {
                (own, m) = (s, Metrics::of(s));
            }
            let (color, share) = faint();
            let share = if let Value::Number(n) = share { n.clamp(0.0, 1.0) } else { 1.0 };
            (text.to_string(), (color & 0xff_ffff) | ((((color >> 24) as f32) * share).round() as u32) << 24)
        };
        let (value, color): (String, u32) = match c {
            Control::Field => {
                let hosted = self.list.hosted.iter().find(|h| h.0 == f.node).map(|h| h.1);
                if hosted == Some(true) {
                    return;
                }
                let v = if hosted.is_some() { "" } else { get(a.value) };
                let is_password = a.kind.and_then(|k| self.doc.attr(f.node, k)).is_some_and(|k| k.eq_ignore_ascii_case("password"));
                if v.is_empty() {
                    ghost(get(a.placeholder))
                } else if is_password {
                    ("\u{2022}".repeat(v.chars().count()), ink(style.color(Property::TextColor)))
                } else {
                    (v.to_string(), ink(style.color(Property::TextColor)))
                }
            }
            Control::Label => (controls::label(&self.tree, f.node).to_string(), ink(style.color(Property::TextColor))),
            Control::Select => {
                let text = match self.list.chosen.iter().find(|c| c.0 == f.node) {
                    Some(&(_, o)) => o.map(|o| controls::option_text(&self.tree, o)).unwrap_or_default(),
                    None => controls::selected_text(&self.tree, f.node),
                };
                (text, ink(style.color(Property::TextColor)))
            }
            // The text of a textarea is its child, and layout places it. Only the placeholder is ours. A hosted textarea
            // has its text drawn by the host: the placeholder shows when that value is empty.
            Control::TextArea => {
                let hosted = self.list.hosted.iter().find(|h| h.0 == f.node).map(|h| h.1);
                if hosted == Some(true) || (hosted.is_none() && self.doc.children(f.node).next().is_some()) {
                    return;
                }
                ghost(get(a.placeholder))
            }
            _ => return,
        };
        if value.is_empty() || color >> 24 == 0 {
            return;
        }
        let px = |p| style.px(p);
        let (_, right, _, left) = if c == Control::Select { controls::around(style) } else { (0.0, 0.0, 0.0, 0.0) };
        let (l, t) = (px(Property::BorderLeftWidth) + px(Property::PaddingLeft) + left, px(Property::BorderTopWidth) + px(Property::PaddingTop));
        let w = f.rect.w - l - px(Property::BorderRightWidth) - px(Property::PaddingRight) - right;
        let h = f.rect.h - t - px(Property::BorderBottomWidth) - px(Property::PaddingBottom);
        let content = IRect { x0: snap(f.rect.x + l), y0: snap(f.rect.y + t), x1: snap(f.rect.x + l + w), y1: snap(f.rect.y + t + h) };
        if content.intersect(self.view).is_empty() {
            return;
        }
        // The line is as wide as the letters: the label of a button is in the middle.
        let width = controls::text_width(&m, &value);
        let x = f.rect.x + l + match c {
            // The width goes up to 1/64 px, and the half of the room is cut to 1/64 px.
            Control::Label => bare_layout::font::lu(((w - bare_layout::font::lu_up(width)) / 2.0).max(0.0)),
            Control::Select if style.get(Property::Direction) == Value::Keyword(Keyword::Rtl) => (w - width).max(0.0),
            _ => 0.0,
        };
        // The line of a field can be taller than the content box: the padding shows it too.
        let clip = if c == Control::Field { let p = padding_box(f, style); IRect { y0: p.y0, y1: p.y1, ..content } } else { content };
        self.list.items.push(Item::PushClip(clip));
        let mut line = |part: &str, y: f32| {
            let at = self.list.text.len() as u32;
            self.list.text.push_str(part);
            self.list.items.push(Item::Text { x, baseline: snap(f.rect.y + t + y), size: m.size, color, at, len: part.len() as u32, face: m.face });
        };
        if c == Control::TextArea {
            let tall = m.line_height(own);
            for (i, l) in controls::wrap(&value, w, &m).iter().enumerate() {
                line(&value[l.from..l.to], i as f32 * tall + controls::leading(&m, tall) + m.ascent);
            }
        } else {
            line(&value, controls::baseline(&self.tree, f.node, h));
        }
        self.list.items.push(Item::PopClip);
    }

    /// A file input: a button at the left of the content box, centered in the height, then the name of the chosen file or "No file
    /// chosen". The content box clips both.
    fn file_input(&mut self, f: &Fragment, style: &ComputedStyle) {
        let content = content_box(f, style);
        if content.intersect(self.view).is_empty() {
            return;
        }
        let m = Metrics::of(style);
        let (button, gap) = controls::file_button(&m);
        let h = (content.y1 - content.y0) as f32;
        let tall = (m.line_height(style) + 6.0).min(h);
        let top = content.y0 as f32 + ((h - tall) / 2.0).floor();
        let x = content.x0 as f32;
        let face = IRect { x0: content.x0, y0: snap(top), x1: snap(x + button), y1: snap(top + tall) }.intersect(content);
        self.list.items.push(Item::PushClip(content));
        self.face(face, bare_css::form::disabled(self.doc, f.node) == Some(true));
        let color = ink(style.color(Property::TextColor));
        if color >> 24 != 0 {
            let baseline = snap(content.y0 as f32 + controls::baseline(&self.tree, f.node, h));
            let after = self.list.files.iter().find(|e| e.0 == f.node).map_or(controls::NO_FILE.to_string(), |e| e.1.clone());
            let label_x = x + ((button - controls::text_width(&m, controls::FILE_BUTTON)) / 2.0).max(0.0);
            for (tx, t) in [(label_x, controls::FILE_BUTTON.to_string()), (x + button + gap, after)] {
                let at = self.list.text.len() as u32;
                self.list.text.push_str(&t);
                self.list.items.push(Item::Text { x: tx, baseline, size: m.size, color, at, len: t.len() as u32, face: m.face });
            }
        }
        self.list.items.push(Item::PopClip);
    }

    fn rect(&mut self, line: bool, r: IRect, color: u32) {
        if color >> 24 != 0 && !r.intersect(self.view).is_empty() {
            self.push(line, Item::Rect { r, color });
        }
    }

    /// A run of text in the lines. The text is what layout measured: the spaces collapsed and the case changed, as
    /// `text::shown` does.
    fn text(&mut self, f: &Fragment, j: usize, start: usize, end: usize) {
        let style = if self.tree.split { self.part_style(f, j, start) } else { self.tree.style(f.node) };
        if style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) {
            return;
        }
        let NodeData::Text(span) = *self.doc.data(f.node) else { return };
        let full = self.doc.text(span);
        let raw = &full[start..end];
        let ws = WhiteSpace::of(style);
        let transform = Transform::of(style);
        let m = if self.tree.split { self.tree.initial_letter(f.node, start as u32).map_or_else(|| Metrics::of(style), |i| i.m) } else { Metrics::of(style) };
        let at = self.list.text.len();
        if transform == Transform::None && !(ws.collapse && needs_collapse(raw)) {
            // The common case: the text goes in as it is.
            self.list.text.push_str(raw);
        } else {
            let word_start = full[..start].chars().next_back().is_none_or(char::is_whitespace);
            self.list.text.push_str(&text::shown(raw, ws, transform, word_start));
        }
        let mut dots = None;
        if let Some((last, limit)) = self.clamp
            && last == j
        {
            dots = Some(limit as f32);
        } else if let Some((node, limit)) = self.ellipsis
            // A text that ends far before the limit has room for the "…" behind it, or for more text.
            && f.rect.x + f.rect.w + 2.0 * m.size > limit
            && self.holds_dots(f, j, node, limit)
        {
            dots = Some(limit);
        }
        if let Some(limit) = dots {
            return self.ellipsized(f, j, (style, m), at, limit, (raw, ws, transform));
        }
        self.shown(f, style, m, at, (raw, ws, transform));
    }

    /// Paint the text at `at`: `raw` as layout measured it.
    fn shown(&mut self, f: &Fragment, style: &ComputedStyle, m: Metrics, at: usize, (raw, ws, transform): (&str, WhiteSpace, Transform)) {
        if let Transform::Caps(caps) = transform {
            return self.small_caps(f, style, m, at, (raw, ws, caps));
        }
        if !ws.collapse && raw.contains('\t') {
            return self.tabs(f, style, m, at);
        }
        self.run(f, style, m, at);
    }

    /// Is the text in a line of the box `block` itself? Then only inline boxes are between them.
    fn in_line_of(&self, text: NodeId, block: NodeId) -> bool {
        std::iter::successors(self.tree.box_parent(text), |&p| (p != block && self.tree.kind(p) == Kind::Inline).then(|| self.tree.box_parent(p)).flatten()).last() == Some(block)
    }

    /// The outer inline box around a text (or the text), the style of the block around that, and the width of a "…" in it.
    fn dots_of(&self, text: NodeId) -> (NodeId, &'a ComputedStyle, Metrics, f32) {
        let mut n = text;
        while let Some(p) = self.tree.box_parent(n).filter(|&p| self.tree.kind(p) == Kind::Inline) {
            n = p;
        }
        let style = self.tree.style(self.tree.box_parent(n).unwrap_or(n));
        let m = Metrics::of(style);
        let w = m.px(font::width(m.face, "\u{2026}")) + font::extra("\u{2026}", font::spacing(self.tree.styles.spaced(), style));
        (n, style, m, w)
    }

    /// `text-overflow: ellipsis`: the line of `f` (fragment `j`) is too long for `limit`, and no text after `f` has a letter that fits before the "…".
    #[cold]
    fn holds_dots(&self, f: &Fragment, j: usize, block: NodeId, limit: f32) -> bool {
        // The text end and the limit are sums of the same widths in another order: allow the rounding error of f32
        // (1/64 px, the layout unit of Chrome).
        let over = |f: &Fragment| f.rect.x + f.rect.w > limit + 1.0 / 64.0;
        if !self.in_line_of(f.node, block) {
            return false;
        }
        if over(f) {
            return true;
        }
        let room = limit - self.dots_of(f.node).3;
        let mut long = false;
        for t in &self.frags[j + 1..] {
            let FragmentKind::Text { start, .. } = t.kind else { continue };
            if t.rect.x < f.rect.x || t.rect.y >= f.rect.y + f.rect.h || !self.in_line_of(t.node, block) {
                break;
            }
            let NodeData::Text(span) = *self.doc.data(t.node) else { break };
            let m = Metrics::of(self.tree.style(t.node));
            let first = self.doc.text(span)[start as usize..].chars().next().map_or(0.0, |c| m.px(font::width_of(m.face, c)));
            if t.rect.x + first <= room {
                return false;
            }
            long |= over(t);
        }
        long
    }

    /// `shown` for a text that ends with "…", so that both end at `limit`. The "…" has the font and the color of the block around the text, as in
    /// Chrome, and no underline. No letter fits: only the first text of a line keeps one, and the "…" is behind the text before this one.
    #[cold]
    fn ellipsized(&mut self, f: &Fragment, j: usize, (style, m): (&ComputedStyle, Metrics), at: usize, limit: f32, how: (&str, WhiteSpace, Transform)) {
        let (n, block, dm, w) = self.dots_of(f.node);
        let spacing = font::spacing(self.tree.styles.spaced(), style);
        let mut end = cut_to(&self.list.text, at, m, spacing, limit - f.rect.x - w);
        if end.0 == at {
            let before = self.frags[..j].iter().rev().find(|t| matches!(t.kind, FragmentKind::Text { .. }));
            if before.is_some_and(|t| t.rect.x < f.rect.x && f.rect.y < t.rect.y + t.rect.h && self.in_line_of(t.node, self.tree.box_parent(n).unwrap_or(n))) {
                return self.list.text.truncate(at);
            }
            end = cut_to(&self.list.text, at, m, spacing, 0.0);
        }
        self.list.text.truncate(end.0);
        let mut part = *f;
        part.rect.w = end.1;
        self.shown(&part, style, m, at, how);
        part.node = n;
        (part.rect.x, part.rect.y, part.rect.w) = (f.rect.x + end.1, f.rect.y + m.ascent - dm.ascent, w);
        let at = self.list.text.len();
        self.list.text.push('\u{2026}');
        let deco = std::mem::take(&mut self.page.deco);
        self.run(&part, block, dm, at);
        self.page.deco = deco;
    }

    /// The style of a text on a page with a `::first-letter` or a `::first-line`.
    #[cold]
    fn part_style(&self, f: &Fragment, j: usize, start: usize) -> &'a ComputedStyle {
        let own = self.tree.style(f.node);
        let of = self.tree.text_style(f.node, start as u32);
        if !std::ptr::eq(own, of) {
            return of;
        }
        // The block around the text, and the first text in it.
        let mut n = f.node;
        while let Some(p) = self.tree.box_parent(n) {
            n = p;
            if self.tree.kind(p) != boxes::Kind::Inline {
                break;
            }
        }
        let Some(line) = self.tree.line_style(n, f.node) else { return own };
        let mut k = j;
        while k > 0 && !(self.frags[k].node == n && self.frags[k].kind == FragmentKind::Box) {
            k -= 1;
        }
        let first = self.frags[k..].iter().find(|t| matches!(t.kind, FragmentKind::Text { .. }));
        // A text of the first line starts above the bottom of the first text.
        if first.is_some_and(|t| f.rect.y + f.rect.h / 2.0 < t.rect.y + t.rect.h) { line } else { own }
    }

    /// The text at `at`, which has tabs: a run for each part between them. Layout knows where the line starts, and here only the width of the
    /// whole text is known. After the first tab all the places follow from the tab stops, so the first tab has the width that is left.
    #[cold]
    fn tabs(&mut self, f: &Fragment, style: &ComputedStyle, m: Metrics, at: usize) {
        let shown = self.list.text.split_off(at);
        let spacing = font::spacing(self.tree.styles.spaced(), style);
        let stop = font::tab(style, &m, spacing);
        let wide = |s: &str| m.px(font::width(m.face, s)) + font::extra(s, spacing);
        let mut x = 0.0;
        let mut places = Vec::new();
        for (k, part) in shown.split('\t').enumerate() {
            if k > 1 && stop > 0.0 {
                x = ((x / stop).floor() + 1.0) * stop;
            }
            let w = wide(part);
            places.push((part, x, w));
            x = if k == 0 { 0.0 } else { x + w };
        }
        let mut part = *f;
        let shift = f.rect.x + f.rect.w - x;
        for (k, (text, x, w)) in places.into_iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            (part.rect.x, part.rect.w) = (if k == 0 { f.rect.x } else { shift + x }, w);
            let at = self.list.text.len();
            self.list.text.push_str(text);
            self.run(&part, style, m, at);
        }
    }

    /// The text at `at` in small capitals: a run for each part of one size. `raw` is the text as the page has it.
    #[cold]
    fn small_caps(&mut self, f: &Fragment, style: &ComputedStyle, m: Metrics, at: usize, (raw, ws, caps): (&str, WhiteSpace, text::Caps)) {
        let shown = self.list.text.split_off(at);
        let spacing = font::spacing(self.tree.styles.spaced(), style);
        let mut part = *f;
        let (mut from, mut prev) = (0, false);
        // The letters of `raw`, with the end of each in `shown`.
        let (mut ends, mut all) = (Vec::new(), String::with_capacity(shown.len()));
        for c in raw.chars() {
            let space = matches!(c, ' ' | '\t' | '\n');
            if ws.collapse && space && prev {
                continue;
            }
            prev = space;
            let is = caps.part(c);
            caps.show(if space && ws.collapse { ' ' } else { c }, &mut all);
            ends.push((is, all.len()));
        }
        let mut k = 0;
        while k < ends.len() {
            let kind = ends[k].0;
            while k < ends.len() && ends[k].0 == kind {
                k += 1;
            }
            // An ellipsis can have cut the text.
            let end = ends[k - 1].1.min(shown.len());
            let Some(text) = shown.get(from..end).filter(|t| !t.is_empty()) else { break };
            let m2 = if kind.0 { Metrics { size: text::Caps::small(m.size), ..m } } else { m };
            part.rect.w = m2.px(font::width(m2.face, text)) + font::extra(text, spacing);
            let at = self.list.text.len();
            self.list.text.push_str(text);
            self.run(&part, style, m2, at);
            part.rect.x += part.rect.w;
            from = end;
        }
    }

    fn marker(&mut self, f: &Fragment, number: i32) {
        let style = self.tree.style(f.node);
        if style.get(Property::Visibility) != Value::Keyword(Keyword::Visible) {
            return;
        }
        if style.has(groups::LIST)
            && let Some((image, size)) = boxes::marker_image(&self.tree, style)
        {
            // At its own size, on the baseline.
            let (w, h) = (size.0 as i32, size.1 as i32);
            let (x, y) = (snap(f.rect.x), snap(f.rect.y + Metrics::of(style).ascent) - h);
            let b = match image {
                boxes::MarkerImage::Bitmap(b) => b,
                boxes::MarkerImage::Gradient(g) => {
                    let paint = crate::gradient::Paint::new(g, size, (x, y), (false, false), style.color(Property::TextColor), &mut self.list.ramp);
                    let at = self.list.gradients.len() as u32;
                    self.list.gradients.push(paint);
                    return self.list.lines.push(Item::Gradient { r: IRect { x0: x, y0: y, x1: x + w, y1: y + h }, at });
                }
            };
            let at = self.list.layers.len() as u32;
            self.list.layers.push(crate::layer::Layer { bitmap: b.clone(), tile: (b.0, b.1), origin: (x, y), repeat: (false, false), color: 0, part: None });
            return self.list.lines.push(Item::Layer { r: IRect { x0: x, y0: y, x1: x + w, y1: y + h }, at });
        }
        let Some((style, text)) = boxes::marker_of(&self.tree, f.node, number) else { return };
        if let Some(symbol) = boxes::Symbol::of(&self.tree, f.node) {
            return self.symbol(f, symbol, style);
        }
        let at = self.list.text.len();
        self.list.text.push_str(&text);
        self.run(f, style, Metrics::of(style), at);
    }

    /// The shape of a list marker, as `TextFragmentPainter::PaintSymbol` of Chrome draws it.
    fn symbol(&mut self, f: &Fragment, symbol: boxes::Symbol, style: &ComputedStyle) {
        let color = match style.picture(Property::TextFillColor) {
            Value::Color(c) => c,
            _ => style.color(Property::TextColor),
        };
        let color = self.ink.unwrap_or(ink(color));
        let (x, y, side) = symbol.ink(&Metrics::of(style));
        // The top of the marker goes to a whole pixel, as the top of a text.
        let (x, y) = (f.rect.x + x, snap(f.rect.y) as f32 + y);
        let r = IRect { x0: snap(x), y0: snap(y), x1: snap(x + side), y1: snap(y + side) };
        if color >> 24 == 0 || r.is_empty() || (IRect { x0: r.x0 - 1, y0: r.y0 - 1, x1: r.x1 + 1, y1: r.y1 + 1 }).intersect(self.view).is_empty() {
            return;
        }
        match symbol {
            boxes::Symbol::Disc => self.fill(true, Shape::new(r, [side; 8]), color),
            boxes::Symbol::Square => self.push(true, Item::Rect { r, color }),
            boxes::Symbol::Circle => self.push(true, Item::Circle { r, color }),
            boxes::Symbol::Open => self.triangle([(x, y + 0.07 * side), (x + 0.5 * side, y + 0.93 * side), (x + side, y + 0.07 * side)], color),
            boxes::Symbol::Closed => self.triangle([(x, y), (x + 0.86 * side, y + 0.5 * side), (x, y + side)], color),
        }
    }

    fn triangle(&mut self, p: [(f32, f32); 3], color: u32) {
        let first = self.list.segs.len();
        self.list.segs.extend([0, 1, 2].map(|i| Seg::Line(p[i], p[(i + 1) % 3])));
        self.filled(true, first, color, true);
    }

    /// The item for the text that was just added at `at`. It drops the text again if nothing of it is on the canvas.
    fn run(&mut self, f: &Fragment, style: &ComputedStyle, m: Metrics, at: usize) {
        let mut color = ink(style.color(Property::TextColor));
        let set = if self.page.layers && style.has(groups::TEXT) { Some(style.pictures()) } else { None };
        if let Some(set) = set {
            if let Value::Color(c) = set.get(Property::TextFillColor) {
                color = ink(c);
            }
        }
        color = self.ink.unwrap_or(color);
        let len = self.list.text.len() - at;
        let mut top = f.rect.y;
        if !self.lay.lines.is_empty() || top.fract() != 0.0 && self.tree.box_parent(f.node).is_some_and(|p| self.tree.kind(p) == Kind::Inline) {
            let line = if let FragmentKind::Text { start, .. } = f.kind { self.lay.lines.get(&(f.node.index() as u32, start)) } else { None };
            top += bare_layout::inline::snap_raised(&self.tree, f.node, top, line);
        }
        let baseline = snap(top + m.ascent);
        let (x0, x1) = (f.rect.x, f.rect.x + f.rect.w);
        let outside = baseline as f32 - m.ascent >= self.view.y1 as f32
            || (baseline as f32 + m.descent) <= 0.0
            || x0 >= self.view.x1 as f32
            || x1 <= 0.0
            || len == 0;
        if outside || (color >> 24 == 0 && set.is_none() && !self.page.deco) {
            self.list.text.truncate(at);
            return;
        }
        let spacing = font::spacing(self.tree.styles.spaced(), style);
        let slant = style.get(Property::FontStyle) != Value::Keyword(Keyword::Normal) && style.pictures().find(Property::FontSynthesisStyle).is_none();
        let run = ink::Run { slant, x: (x0, x1), top: f.rect.y, baseline, m, at: at as u32, len: len as u32, spacing };
        let shadow = if self.ink.is_none() { set.and_then(|set| set.find(Property::TextShadow)) } else { None };
        if self.page.deco {
            self.decorations(f.node);
            if !self.deco.1.is_empty() {
                self.deco_lines(&run, false, shadow.map(|v| (v, style)));
            }
        }
        if let Some(v) = shadow {
            self.text_shadows(&run, v, style);
        }
        let stroked = set.is_some_and(|s| s.find(Property::TextStrokeWidth).is_some());
        // `paint-order: stroke`: the letters cover the inner half of the line.
        let under = stroked && set.and_then(|s| s.find(Property::PaintOrder)).is_some_and(|v| {
            let o = crate::svg::order_of(self.tree.styles, v);
            o.iter().position(|&p| p == 1) < o.iter().position(|&p| p == 0)
        });
        if under {
            self.text_stroke(&run, style);
        }
        if color >> 24 != 0 {
            if spacing != (0.0, 0.0) {
                self.list.lines.push(Item::Spacing { letter: spacing.0, word: spacing.1 });
            }
            if slant {
                self.list.lines.push(Item::Slant);
            }
            self.list.lines.push(Item::Text { x: x0, baseline, size: m.size, color, at: at as u32, len: len as u32, face: m.face });
        }
        if let Some(set) = set {
            if stroked && !under {
                self.text_stroke(&run, style);
            }
            if let Some(v) = set.find(Property::TextEmphasisStyle) {
                self.emphasis(&run, v, style);
            }
        }
        if self.page.deco && !self.deco.1.is_empty() {
            self.deco_lines(&run, true, shadow.map(|v| (v, style)));
        }
    }
}

/// Does the text need `text::shown` for its spaces? A tab or a newline, or two spaces in a row.
fn needs_collapse(s: &str) -> bool {
    let b = s.as_bytes();
    b.iter().any(|&c| c == b'\t' || c == b'\n') || b.windows(2).any(|w| w == b"  ")
}

/// Does the box clip its inside? The root element and the first `body` give their `overflow` to the window and do not clip
/// themselves (CSS Overflow 3, 3.3; `Tree::overflow`), as in Ladybird (Libraries/LibWeb/Layout/TreeBuilder.cpp, BSD-2). A `body` that
/// clipped would paint as one context, over the fixed boxes that come before it in the tree.
/// `-webkit-line-clamp`: when the box at `i` has text below its content box `b` (the lines that the clamp cut off), the last text fragment that is above
/// the bottom and the right edge of `b`.
fn clamped(frags: &[Fragment], i: usize, b: IRect) -> Option<(usize, i32)> {
    let (mut last, mut cut) = (None, false);
    let mut j = i + 1;
    while j < frags[i].end as usize {
        if let FragmentKind::Text { .. } = frags[j].kind {
            // The middle of the fragment: its top can lie above the line (a line height under the font height).
            if frags[j].rect.y + frags[j].rect.h / 2.0 < b.y1 as f32 {
                last = Some(j);
            } else {
                cut = true;
            }
        }
        j += 1;
    }
    last.filter(|_| cut).map(|j| (j, b.x1))
}

/// Where the letters of `text` from `from` on that fit in `room` pixels end, and their width on the 1/64 px grid. With a `room` of 0 the first letter
/// counts as one that fits.
fn cut_to(text: &str, from: usize, m: Metrics, spacing: (f32, f32), room: f32) -> (usize, f32) {
    let (mut used, mut cut) = (0.0, (from, 0.0));
    for ((i, c), (_, w)) in text[from..].char_indices().zip(font::widths(m.face, &text[from..])) {
        used += m.px(w) + font::extra(c.encode_utf8(&mut [0; 4]), spacing);
        if used > room && (room != 0.0 || i > 0) {
            break;
        }
        cut = (from + i + c.len_utf8(), used);
    }
    (cut.0, (cut.1 * 64.0).ceil() / 64.0)
}

fn clips(tree: &Tree, node: NodeId) -> bool {
    let (x, y) = tree.overflow(node);
    x != Keyword::Visible || y != Keyword::Visible
}

/// The outline of a rounded rectangle `[x0, y0, x1, y1]` with the corner radii `q` (as `Shape::rad`), clockwise from the left end of the top
/// side. A point is `[x, y, inward normal x, inward normal y, length of the outline up to it]`. The last point is the first one again.
fn outline(r: [f32; 4], q: [f32; 8]) -> Vec<[f32; 5]> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let [x0, y0, x1, y1] = r;
    let mut out: Vec<[f32; 5]> = vec![[x0 + q[0], y0, 0.0, 1.0, 0.0]];
    // The corners (center, radii, angle where the arc starts), clockwise from the top right.
    let corners = [((x1 - q[2], y0 + q[3]), (q[2], q[3]), -FRAC_PI_2), ((x1 - q[4], y1 - q[5]), (q[4], q[5]), 0.0), ((x0 + q[6], y1 - q[7]), (q[6], q[7]), FRAC_PI_2), ((x0 + q[0], y0 + q[1]), (q[0], q[1]), PI)];
    for ((cx, cy), (rx, ry), a0) in corners {
        // A corner with no radius is one point, with the normal of the side that ends there and then of the side that starts.
        let steps = if rx > 0.0 && ry > 0.0 { (rx.max(ry).ceil() as usize).clamp(2, 64) } else { 1 };
        for k in 0..=steps {
            let (s, c) = (a0 + FRAC_PI_2 * k as f32 / steps as f32).sin_cos();
            let (u, v) = if rx > 0.0 && ry > 0.0 { (c / rx, s / ry) } else { (c, s) };
            let l = u.hypot(v);
            out.push([cx + rx * c, cy + ry * s, -u / l, -v / l, 0.0]);
        }
    }
    out.push([x0 + q[0], y0, 0.0, 1.0, 0.0]);
    let mut len = 0.0;
    for i in 1..out.len() {
        len += (out[i][0] - out[i - 1][0]).hypot(out[i][1] - out[i - 1][1]);
        out[i][4] = len;
    }
    out
}

/// The point of `path` (see `outline`) at length `s` along it.
fn sample(path: &[[f32; 5]], s: f32) -> [f32; 5] {
    let i = path.partition_point(|p| p[4] <= s).clamp(1, path.len() - 1);
    let (a, b) = (path[i - 1], path[i]);
    let t = if b[4] > a[4] { ((s - a[4]) / (b[4] - a[4])).clamp(0.0, 1.0) } else { 0.0 };
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t, s]
}

/// Has the box a `transform` or `translate` (other than none or a zero move)? Then it makes a stacking context.
pub(crate) fn moved(style: &ComputedStyle) -> bool {
    let zero = Value::Length(Length::Px(0.0));
    style.get(Property::TranslateX) != zero || style.get(Property::TranslateY) != zero
}

/// `caret-color`: the color of the text unless the page gives one.
pub fn caret_color(style: &ComputedStyle) -> u32 {
    match if style.picture_set() != 0 { style.pictures().find(Property::CaretColor) } else { None } {
        Some(Value::Color(c)) => argb(c),
        _ => argb(style.color(Property::TextColor)),
    }
}

fn border_box(f: &Fragment) -> IRect {
    IRect { x0: snap(f.rect.x), y0: snap(f.rect.y), x1: snap(f.rect.x + f.rect.w), y1: snap(f.rect.y + f.rect.h) }
}

/// The box `r` of the fragment `f`, before its edges go to whole pixels: `[x0, y0, x1, y1]`.
fn loose(f: &Fragment, r: IRect) -> [f64; 4] {
    let off = |edge: f32| f64::from(edge) - f64::from(snap(edge));
    let g = &f.rect;
    [f64::from(r.x0) + off(g.x), f64::from(r.y0) + off(g.y), f64::from(r.x1) + off(g.x + g.w), f64::from(r.y1) + off(g.y + g.h)]
}

/// The box inside the borders: what `overflow` clips to.
fn padding_box(f: &Fragment, style: &ComputedStyle) -> IRect {
    let b = border_box(f);
    let w = |p| style.px(p).max(0.0).floor() as i32;
    IRect { x0: b.x0 + w(Property::BorderLeftWidth), y0: b.y0 + w(Property::BorderTopWidth), x1: b.x1 - w(Property::BorderRightWidth), y1: b.y1 - w(Property::BorderBottomWidth) }
}

/// The part of the border box `b` where a picture can show: not under a side of the border that hides all. Chrome draws no picture there, so
/// a gradient that would repeat under the border only does not repeat.
fn in_view_of_border(style: &ComputedStyle, b: IRect) -> IRect {
    let w = |w, s, c| {
        let open = matches!(style.get(s), Value::Keyword(Keyword::Dotted | Keyword::Dashed)) || style.color(c).a < 255;
        if open { 0 } else { style.px(w).max(0.0).floor() as i32 }
    };
    IRect {
        x0: b.x0 + w(Property::BorderLeftWidth, Property::BorderLeftStyle, Property::BorderLeftColor),
        y0: b.y0 + w(Property::BorderTopWidth, Property::BorderTopStyle, Property::BorderTopColor),
        x1: b.x1 - w(Property::BorderRightWidth, Property::BorderRightStyle, Property::BorderRightColor),
        y1: b.y1 - w(Property::BorderBottomWidth, Property::BorderBottomStyle, Property::BorderBottomColor),
    }
}

/// The box inside the borders and the padding: the content of a replaced box, such as an `<svg>`.
fn content_box(f: &Fragment, style: &ComputedStyle) -> IRect {
    let (b, w) = (padding_box(f, style), |p| style.px(p).max(0.0).floor() as i32);
    IRect { x0: b.x0 + w(Property::PaddingLeft), y0: b.y0 + w(Property::PaddingTop), x1: b.x1 - w(Property::PaddingRight), y1: b.y1 - w(Property::PaddingBottom) }
}

/// The box `(x, y, w, h)` of the content of the `<svg>` of the fragment `f`, not rounded.
pub fn svg_area(f: &Fragment, style: &ComputedStyle) -> (f32, f32, f32, f32) {
    let w = |line, pad| style.px(line).max(0.0) + style.px(pad).max(0.0);
    let (left, top) = (w(Property::BorderLeftWidth, Property::PaddingLeft), w(Property::BorderTopWidth, Property::PaddingTop));
    let (right, bottom) = (w(Property::BorderRightWidth, Property::PaddingRight), w(Property::BorderBottomWidth, Property::PaddingBottom));
    (f.rect.x + left, f.rect.y + top, (f.rect.w - left - right).max(0.0), (f.rect.h - top - bottom).max(0.0))
}

/// `svg_area` where the `<svg>` is drawn: its box starts at a whole pixel, and keeps its size, as in Chrome.
pub(crate) fn svg_drawn(f: &Fragment, style: &ComputedStyle) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = svg_area(f, style);
    (x - f.rect.x + snap(f.rect.x) as f32, y - f.rect.y + snap(f.rect.y) as f32, w, h)
}

/// The layer under the colors of a disabled control.
const LIGHTEN: u32 = 0x33a9_a9a9;

/// Has the control the look of the UA style sheet (border, background), so that Chrome draws it with its own theme? A style
/// of the page (`border`, `background`, `appearance: none`) turns the theme off, and the box is then the one of CSS.
fn is_native(style: &ComputedStyle, c: Control) -> bool {
    use Keyword as K;
    if style.get(Property::Appearance) == Value::Keyword(K::None) {
        return false;
    }
    // Chrome draws no box for a slider.
    if c == Control::Range {
        return true;
    }
    if style.is_restyled() && !matches!(c, Control::Check { .. } | Control::File | Control::Meter) {
        return false;
    }
    // A background image takes the native look away.
    if style.has(groups::BOX) && style.pictures().find(Property::BackgroundImage).is_some() {
        return false;
    }
    let (bg, width, kind, line) = match c {
        Control::Field => (0xffff_ffff, 2.0, K::Inset, 0xff76_7676),
        Control::Label | Control::Button => (0xffef_efef, 2.0, K::Outset, 0xff00_0000),
        Control::TextArea => (0xffff_ffff, 1.0, K::Solid, 0xff76_7676),
        Control::Select => (0xffef_efef, 1.0, K::Solid, 0xff76_7676),
        Control::Color => (0xffef_efef, 1.0, K::Solid, 0xff00_0000),
        Control::Check { .. } | Control::File | Control::Range | Control::Progress | Control::Meter => (0, 0.0, K::None, 0),
    };
    // The colors of a disabled control in the UA style sheet.
    let off = bg != 0 && argb(style.color(Property::BorderTopColor)) == 0x4d76_7676;
    let back = argb(style.color(Property::BackgroundColor));
    if back != bg && !(off && back == 0x4def_efef) || (bg != 0 || matches!(c, Control::Progress | Control::Meter)) && !matches!(style.get(Property::BorderTopLeftRadius), Value::Initial | Value::Length(Length::Px(0.0))) {
        return false;
    }
    let sides = [
        (Property::BorderTopWidth, Property::BorderTopStyle, Property::BorderTopColor),
        (Property::BorderRightWidth, Property::BorderRightStyle, Property::BorderRightColor),
        (Property::BorderBottomWidth, Property::BorderBottomStyle, Property::BorderBottomColor),
        (Property::BorderLeftWidth, Property::BorderLeftStyle, Property::BorderLeftColor),
    ];
    sides.iter().all(|&(w, s, col)| {
        style.px(w) == width && (width == 0.0 || (style.get(s) == Value::Keyword(kind) && argb(style.color(col)) == if off { 0x4d76_7676 } else { line }))
    })
}

/// The shape of a box with `border-radius`, or `None` if all four corners are square.
/// What Chrome does so that no background shows around the round corners of the border over it (`BackgroundBleedAvoidance`).
#[derive(Clone, Copy, PartialEq)]
enum Bleed {
    /// Nothing.
    Own,
    /// An opaque border: the background ends under the middle of it. This far from the edges of the box.
    Under([f32; 4]),
    /// A border that shows the background: both are cut by one edge.
    Shared,
    /// The same with only one thing to draw. Chrome needs no layer for it.
    Cut,
}

impl Bleed {
    fn background(self, s: Shape) -> Shape {
        match self {
            Bleed::Own | Bleed::Cut => s,
            Bleed::Under(under) => Shape { under, ..s },
            Bleed::Shared => Shape::square(s.r),
        }
    }
}

/// No side has a border.
fn borderless(style: &ComputedStyle) -> bool {
    use Property as P;
    [(P::BorderTopWidth, P::BorderTopStyle), (P::BorderRightWidth, P::BorderRightStyle), (P::BorderBottomWidth, P::BorderBottomStyle), (P::BorderLeftWidth, P::BorderLeftStyle)]
        .iter()
        .all(|&(w, s)| style.px(w) <= 0.0 || matches!(style.get(s), Value::Keyword(Keyword::None | Keyword::Hidden)))
}

/// `Bleed` for the colors and the lines of the borders.
fn edge_of(style: &ComputedStyle, things: usize) -> Bleed {
    use Property as P;
    let mut under = [0.0; 4];
    let sides = [(P::BorderTopWidth, P::BorderTopStyle, P::BorderTopColor), (P::BorderRightWidth, P::BorderRightStyle, P::BorderRightColor), (P::BorderBottomWidth, P::BorderBottomStyle, P::BorderBottomColor), (P::BorderLeftWidth, P::BorderLeftStyle, P::BorderLeftColor)];
    let color = style.color(P::BorderTopColor);
    let (mut opaque, mut even) = (true, color.a < 255);
    for ((w, s, c), by) in sides.into_iter().zip(&mut under) {
        let (w, s, c) = (style.px(w), style.get(s), style.color(c));
        let shown = w > 0.0 && !matches!(s, Value::Keyword(Keyword::None | Keyword::Hidden));
        opaque &= w <= 0.0 || shown && c.a == 255 && !matches!(s, Value::Keyword(Keyword::Dashed | Keyword::Dotted));
        // Sides that no one sees need no line of their own.
        even &= if color.a == 0 { !shown || c.a == 0 } else { shown && c == color && s == Value::Keyword(Keyword::Solid) };
        *by = if shown { w } else { 0.0 } / if s == Value::Keyword(Keyword::Double) { 6.0 } else { 2.0 };
    }
    match () {
        _ if opaque && under != [0.0; 4] => Bleed::Under(under),
        _ if !even || under == [0.0; 4] => Bleed::Own,
        _ if color.a == 0 && things < 2 => Bleed::Cut,
        _ => Bleed::Shared,
    }
}

/// The round corners of the box `b` of the fragment `f`. A percentage is of the size before its edges go to whole pixels.
fn radii(styles: &Styles, style: &ComputedStyle, f: &Fragment, b: IRect) -> Option<Shape> {
    let own = border_box(f);
    let w = if (own.x0, own.x1) == (b.x0, b.x1) { f.rect.w } else { (b.x1 - b.x0) as f32 };
    let h = if (own.y0, own.y1) == (b.y0, b.y1) { f.rect.h } else { (b.y1 - b.y0) as f32 };
    let corner = |p| match style.get(p) {
        // An ellipse: the radius across and the radius down.
        v @ Value::Grid(_) => match effects::atoms(styles, v) {
            Some([x, y]) => (x.px(w).unwrap_or(0.0).max(0.0), y.px(h).unwrap_or(0.0).max(0.0)),
            _ => (0.0, 0.0),
        },
        Value::Length(Length::Px(x)) if x > 0.0 => (x, x),
        Value::Length(Length::Percent(x)) if x > 0.0 => (x / 100.0 * w, x / 100.0 * h),
        _ => (0.0, 0.0),
    };
    let c = [Property::BorderTopLeftRadius, Property::BorderTopRightRadius, Property::BorderBottomRightRadius, Property::BorderBottomLeftRadius].map(corner);
    if c.iter().all(|&(x, y)| x == 0.0 && y == 0.0) {
        return None;
    }
    Some(Shape::new(b, [c[0].0, c[0].1, c[1].0, c[1].1, c[2].0, c[2].1, c[3].0, c[3].1]))
}

#[cfg(test)]
mod image_fit_tests {
    use super::*;

    #[test]
    fn a_wide_image_is_centered_and_preserves_its_ratio() {
        let box_ = IRect { x0: 10, y0: 20, x1: 110, y1: 120 };
        let fitted = |r: IRect, size, fit| fitted_image(r, (r.x0 as f32, r.y0 as f32, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32), size, fit, |w, h| (w / 2.0, h / 2.0)).0;
        assert_eq!(fitted(box_, (200.0, 100.0), Value::Keyword(Keyword::Contain)), IRect { x0: 10, y0: 45, x1: 110, y1: 95 });
        assert_eq!(fitted(box_, (200.0, 100.0), Value::Keyword(Keyword::Cover)), IRect { x0: -40, y0: 20, x1: 160, y1: 120 });
        assert_eq!(fitted(box_, (200.0, 100.0), Value::Keyword(Keyword::Fill)), box_);
        assert_eq!(fitted(box_, (20.0, 10.0), Value::Keyword(Keyword::ScaleDown)), IRect { x0: 50, y0: 65, x1: 70, y1: 75 });
        // 700 x 513.37 at -106.69 in Chrome: from -107 to 407.
        assert_eq!(fitted(IRect { x0: 0, y0: 0, x1: 700, y1: 300 }, (1024.0, 751.0), Value::Keyword(Keyword::Cover)), IRect { x0: 0, y0: -107, x1: 700, y1: 407 });
    }
}

/// How many dashes fill the length `long`, and the gap between them. The gap grows or shrinks a little so that the number is whole: the size nearer
/// to `gap` wins (`SelectBestDashGap`).
fn best_gap(long: f32, dash: f32, gap: f32) -> (f32, f32) {
    let low = ((long + gap) / (dash + gap)).floor();
    let gap_of = |n: f32| (long - n * dash) / (n - 1.0);
    let n = if gap_of(low + 1.0) <= 0.0 || (gap_of(low) - gap).abs() < (gap_of(low + 1.0) - gap).abs() { low } else { low + 1.0 };
    (n, gap_of(n))
}
