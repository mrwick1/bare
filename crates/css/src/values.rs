//! Values: turn `margin: 0 auto` into typed data that layout and paint can use.
//!
//! The parser (`parser.rs`) gives a declaration as two texts: a name and a value. This file reads them:
//!
//! ```text
//! margin: 0 auto        four `Declared` items: margin-top 0, margin-right auto, margin-bottom 0, margin-left auto
//! color: #f80           one `Declared`: color, a `Color`
//! border: 1px solid red three longhands each for the four sides... 12 items
//! ```
//!
//! Decisions for speed and memory:
//! - A value is 8 bytes (`size_of::<Value>()`), a `Declared` is 12, and it has no `String` and no `Vec`.
//!   The style sheet text is read once, and what we keep is a flat list of numbers.
//! - No allocation while we read a value: the parts of a value go in an array on the stack (at most 8).
//! - A shorthand is split here, once, into its longhands. The cascade only knows longhands.
//! - Units that are fixed (`cm`, `pt`, `in`, ...) become `px` here. `em`, `rem`, `%`, `vw`, `vh`, `vmin` and `vmax` wait:
//!   they need the font or the window, and the cascade or layout knows those.
//!
//! The rules we follow (CSS Values 3, and the standard of each property):
//! - A value that is not good, in any way, throws away the whole declaration, and the older one for that
//!   property stays. `width: 10` (a number with no unit) is not good. `margin: 1px 2px 3px 4px 5px` is not good.
//! - `0` with no unit is a length.
//! - A negative number is not good for `width`, `padding`, `border-width` and so on, and it is good for `margin`.
//! - `inherit`, `initial` and `unset` work for every property, and for a shorthand they work for each longhand.
//! - Names and keywords are not case sensitive.
//!
//! Left out:
//! - `min()`, `max()` and `clamp()` are in `calc.rs`, `var()` and `env()` in `var.rs`.
//! - `!important` is kept as a flag. The cascade uses it.
//! - Properties that we do not know. They are dropped. The list is what layout and paint will need in module 4 and 5.
//!   To add one, add a line in `properties!` and a case in `longhand`.
//! - `font-family` is kept as a class, not as a list: `monospace`, `serif` or `sans-serif` (see `family`). `box-shadow` is read by `shadow_declaration`.
//! - `border-radius` takes one radius for each corner (a circle). The part after a `/` is read and dropped.
//! - An approximation that we know: in `background`,
//!   only the color is used, and the other parts are checked a little and ignored. In `text-decoration`, only the line kind is used.
//!   `list-style-type` takes only the five words that we draw, and Chrome takes any word (a name of a counter style).
//!   In `font-size`, `larger` and `smaller` are kept as keywords for the cascade.
//!
//! Comments compare Rust with JavaScript, because you know JS.

use crate::calc::{self, Calc, Linear};
use crate::color::{self, Color};
use crate::var::{self, VarDecl};
use crate::tokenizer::{Token, Tokens, tokenize};

/// Make the `Property` enum, with its list and its names, from one list. JS: like a map from the name to a number,
/// and back, but made when we build the program, so it costs nothing when it runs.
macro_rules! properties {
    ($($variant:ident => $name:literal,)* ; $($pic:ident => $pic_name:literal,)*) => {
        /// A property that we know. `repr(u16)`: `property as usize` is its place in `Property::ALL`.
        /// The cascade can keep the style of an element as an array with one place for each property.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u16)]
        pub enum Property {
            $($variant,)*
            $($pic,)*
        }

        impl Property {
            /// Every property, in order.
            pub const ALL: &'static [Property] = &[$(Property::$variant,)* $(Property::$pic,)*];
            pub const COUNT: usize = Property::ALL.len();

            /// The name in CSS, like `margin-top`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Property::$variant => $name,)*
                    $(Property::$pic => $pic_name,)*
                }
            }

            /// The property for a name in lowercase. `None` if we do not know it, or if it is a shorthand.
            pub fn from_name(name: &str) -> Option<Property> {
                // `-webkit-user-select` is a legacy alias: the same property.
                // A shorthand has no property of its own name: it must not pay for the search of the picture names.
                Property::from_core_name(name).or_else(|| core_shorthand(name).is_none().then(|| Property::from_picture_name(name))?).or_else(|| (name == "-webkit-user-select").then_some(Property::UserSelect))
            }

            /// `from_name` for the properties before `Property::CORE`. The parser asks this first: a name of a picture property costs it nothing.
            #[inline(always)]
            pub fn from_core_name(name: &str) -> Option<Property> {
                match name {
                    $($name => Some(Property::$variant),)*
                    "word-wrap" => Some(Property::OverflowWrap),
                    _ => None,
                }
            }

            /// There are 200 of these, and a page has many names that we do not know: a sorted list, so a miss is 8 compares.
            #[cold]
            #[inline(never)]
            fn from_picture_name(name: &str) -> Option<Property> {
                static SORTED: std::sync::LazyLock<Vec<(&str, Property)>> = std::sync::LazyLock::new(|| {
                    let mut list = vec![$(($pic_name, Property::$pic),)*];
                    list.sort_unstable_by_key(|e| e.0);
                    list
                });
                SORTED.binary_search_by_key(&name, |e| e.0).ok().map(|i| SORTED[i].1)
            }
        }
    };
}

properties! {
    Display => "display",
    Float => "float",
    Clear => "clear",
    Visibility => "visibility",
    WhiteSpace => "white-space",
    OverflowWrap => "overflow-wrap",
    WordBreak => "word-break",
    TextAlign => "text-align",
    TextDecoration => "text-decoration-line",
    TextTransform => "text-transform",
    ListStyleType => "list-style-type",
    BoxSizing => "box-sizing",
    TextColor => "color",
    BackgroundColor => "background-color",
    FontSize => "font-size",
    FontWeight => "font-weight",
    FontStyle => "font-style",
    FontFamily => "font-family",
    LineHeight => "line-height",
    LetterSpacing => "letter-spacing",
    WordSpacing => "word-spacing",
    Width => "width",
    Height => "height",
    MinWidth => "min-width",
    MaxWidth => "max-width",
    MinHeight => "min-height",
    MaxHeight => "max-height",
    MarginTop => "margin-top",
    MarginRight => "margin-right",
    MarginBottom => "margin-bottom",
    MarginLeft => "margin-left",
    PaddingTop => "padding-top",
    PaddingRight => "padding-right",
    PaddingBottom => "padding-bottom",
    PaddingLeft => "padding-left",
    BorderTopWidth => "border-top-width",
    BorderRightWidth => "border-right-width",
    BorderBottomWidth => "border-bottom-width",
    BorderLeftWidth => "border-left-width",
    BorderTopStyle => "border-top-style",
    BorderRightStyle => "border-right-style",
    BorderBottomStyle => "border-bottom-style",
    BorderLeftStyle => "border-left-style",
    BorderTopColor => "border-top-color",
    BorderRightColor => "border-right-color",
    BorderBottomColor => "border-bottom-color",
    BorderLeftColor => "border-left-color",
    OverflowX => "overflow-x",
    OverflowY => "overflow-y",
    Position => "position",
    Top => "top",
    Right => "right",
    Bottom => "bottom",
    Left => "left",
    FlexDirection => "flex-direction",
    FlexWrap => "flex-wrap",
    FlexGrow => "flex-grow",
    FlexShrink => "flex-shrink",
    FlexBasis => "flex-basis",
    Order => "order",
    JustifyContent => "justify-content",
    AlignContent => "align-content",
    AlignItems => "align-items",
    AlignSelf => "align-self",
    RowGap => "row-gap",
    ColumnGap => "column-gap",
    GridTemplateColumns => "grid-template-columns",
    GridTemplateRows => "grid-template-rows",
    GridTemplateAreas => "grid-template-areas",
    GridAutoColumns => "grid-auto-columns",
    GridAutoRows => "grid-auto-rows",
    GridAutoFlow => "grid-auto-flow",
    GridRowStart => "grid-row-start",
    GridRowEnd => "grid-row-end",
    GridColumnStart => "grid-column-start",
    GridColumnEnd => "grid-column-end",
    JustifyItems => "justify-items",
    JustifySelf => "justify-self",
    BorderCollapse => "border-collapse",
    BorderSpacingH => "-webkit-border-horizontal-spacing",
    BorderSpacingV => "-webkit-border-vertical-spacing",
    TableLayout => "table-layout",
    CaptionSide => "caption-side",
    VerticalAlign => "vertical-align",
    Direction => "direction",
    ZIndex => "z-index",
    Opacity => "opacity",
    BorderTopLeftRadius => "border-top-left-radius",
    BorderTopRightRadius => "border-top-right-radius",
    BorderBottomRightRadius => "border-bottom-right-radius",
    BorderBottomLeftRadius => "border-bottom-left-radius",
    Appearance => "appearance",
    PointerEvents => "pointer-events",
    AspectRatio => "aspect-ratio",
    Clip => "clip",
    Fill => "fill",
    Stroke => "stroke",
    ObjectFit => "object-fit",
    Cursor => "cursor",
    UserSelect => "user-select",
    TransitionProperty => "transition-property",
    TransitionDuration => "transition-duration",
    TransitionDelay => "transition-delay",
    TransitionTimingFunction => "transition-timing-function",
    AnimationName => "animation-name",
    AnimationDuration => "animation-duration",
    AnimationDelay => "animation-delay",
    AnimationIterationCount => "animation-iteration-count",
    TranslateX => "-bare-translate-x",
    TranslateY => "-bare-translate-y",
    ;
    BackgroundImage => "background-image",
    BackgroundSizeX => "background-size-x",
    BackgroundSizeY => "background-size-y",
    BackgroundPositionX => "background-position-x",
    BackgroundPositionY => "background-position-y",
    BackgroundRepeat => "background-repeat",
    MaskImage => "mask-image",
    MaskSizeX => "mask-size-x",
    MaskSizeY => "mask-size-y",
    MaskPositionX => "mask-position-x",
    MaskPositionY => "mask-position-y",
    MaskRepeat => "mask-repeat",
    Content => "content",
    BackdropFilter => "backdrop-filter",
    ScrollbarWidth => "scrollbar-width",
    TextOverflow => "text-overflow",
    LineClamp => "-webkit-line-clamp",
    TransformOrigin => "transform-origin",
    BoxShadow => "box-shadow",
    Isolation => "isolation",
    StrokeDasharray => "stroke-dasharray",
    StrokeDashoffset => "stroke-dashoffset",
    // The table of `rare.rs`.
    TextFillColor => "-webkit-text-fill-color",
    TextStrokeColor => "-webkit-text-stroke-color",
    TextStrokeWidth => "-webkit-text-stroke-width",
    TextIndent => "text-indent",
    TabSize => "tab-size",
    TextAlignLast => "text-align-last",
    TextShadow => "text-shadow",
    TextDecorationColor => "text-decoration-color",
    TextDecorationStyle => "text-decoration-style",
    TextDecorationThickness => "text-decoration-thickness",
    TextDecorationSkipInk => "text-decoration-skip-ink",
    TextUnderlineOffset => "text-underline-offset",
    TextUnderlinePosition => "text-underline-position",
    TextEmphasisStyle => "text-emphasis-style",
    TextEmphasisColor => "text-emphasis-color",
    TextEmphasisPosition => "text-emphasis-position",
    TextWrapMode => "text-wrap-mode",
    TextWrapStyle => "text-wrap-style",
    WhiteSpaceCollapse => "white-space-collapse",
    TextCombineUpright => "text-combine-upright",
    TextOrientation => "text-orientation",
    TextRendering => "text-rendering",
    WritingMode => "writing-mode",
    UnicodeBidi => "unicode-bidi",
    Hyphens => "hyphens",
    HyphenateCharacter => "hyphenate-character",
    LineBreak => "line-break",
    ListStyleImage => "list-style-image",
    ListStylePosition => "list-style-position",
    Quotes => "quotes",
    FontFeatureSettings => "font-feature-settings",
    FontKerning => "font-kerning",
    FontOpticalSizing => "font-optical-sizing",
    FontPalette => "font-palette",
    FontStretch => "font-stretch",
    FontSynthesisWeight => "font-synthesis-weight",
    FontSynthesisStyle => "font-synthesis-style",
    FontSynthesisSmallCaps => "font-synthesis-small-caps",
    FontVariantAlternates => "font-variant-alternates",
    FontVariantCaps => "font-variant-caps",
    FontVariantEastAsian => "font-variant-east-asian",
    FontVariantLigatures => "font-variant-ligatures",
    FontVariantNumeric => "font-variant-numeric",
    FontVariantPosition => "font-variant-position",
    FontVariationSettings => "font-variation-settings",
    CaretColor => "caret-color",
    AccentColor => "accent-color",
    ColorScheme => "color-scheme",
    MathStyle => "math-style",
    BackgroundAttachment => "background-attachment",
    BackgroundBlendMode => "background-blend-mode",
    BackgroundClip => "background-clip",
    BackgroundOrigin => "background-origin",
    BorderImageSource => "border-image-source",
    BorderImageSlice => "border-image-slice",
    BorderImageWidth => "border-image-width",
    BorderImageOutset => "border-image-outset",
    BorderImageRepeat => "border-image-repeat",
    OutlineColor => "outline-color",
    OutlineStyle => "outline-style",
    OutlineWidth => "outline-width",
    OutlineOffset => "outline-offset",
    ClipPath => "clip-path",
    Filter => "filter",
    MixBlendMode => "mix-blend-mode",
    MaskClip => "mask-clip",
    MaskComposite => "mask-composite",
    MaskMode => "mask-mode",
    MaskOrigin => "mask-origin",
    MaskType => "mask-type",
    ObjectPosition => "object-position",
    ImageOrientation => "image-orientation",
    ImageRendering => "image-rendering",
    EmptyCells => "empty-cells",
    PrintColorAdjust => "print-color-adjust",
    Resize => "resize",
    ScrollbarColor => "scrollbar-color",
    WillChange => "will-change",
    Perspective => "perspective",
    PerspectiveOrigin => "perspective-origin",
    BackfaceVisibility => "backface-visibility",
    TransformBox => "transform-box",
    TransformStyle => "transform-style",
    Translate => "translate",
    Rotate => "rotate",
    Scale => "scale",
    OffsetAnchor => "offset-anchor",
    OffsetDistance => "offset-distance",
    OffsetPath => "offset-path",
    OffsetPosition => "offset-position",
    OffsetRotate => "offset-rotate",
    BreakAfter => "break-after",
    BreakBefore => "break-before",
    BreakInside => "break-inside",
    ColumnCount => "column-count",
    ColumnWidth => "column-width",
    ColumnFill => "column-fill",
    ColumnSpan => "column-span",
    ColumnRuleWidth => "column-rule-width",
    ColumnRuleStyle => "column-rule-style",
    ColumnRuleColor => "column-rule-color",
    Contain => "contain",
    ContainIntrinsicWidth => "contain-intrinsic-width",
    ContainIntrinsicHeight => "contain-intrinsic-height",
    ContentVisibility => "content-visibility",
    ContainerName => "container-name",
    ContainerType => "container-type",
    CounterIncrement => "counter-increment",
    CounterReset => "counter-reset",
    CounterSet => "counter-set",
    Page => "page",
    ShapeImageThreshold => "shape-image-threshold",
    ShapeMargin => "shape-margin",
    ShapeOutside => "shape-outside",
    Zoom => "zoom",
    ZoomUsed => "-bare-zoom",
    OverscrollBehaviorX => "overscroll-behavior-x",
    OverscrollBehaviorY => "overscroll-behavior-y",
    ScrollBehavior => "scroll-behavior",
    ScrollMarginTop => "scroll-margin-top",
    ScrollMarginRight => "scroll-margin-right",
    ScrollMarginBottom => "scroll-margin-bottom",
    ScrollMarginLeft => "scroll-margin-left",
    ScrollPaddingTop => "scroll-padding-top",
    ScrollPaddingRight => "scroll-padding-right",
    ScrollPaddingBottom => "scroll-padding-bottom",
    ScrollPaddingLeft => "scroll-padding-left",
    ScrollSnapAlign => "scroll-snap-align",
    ScrollSnapStop => "scroll-snap-stop",
    ScrollSnapType => "scroll-snap-type",
    TouchAction => "touch-action",
    ClipRule => "clip-rule",
    ColorInterpolation => "color-interpolation",
    ColorInterpolationFilters => "color-interpolation-filters",
    Cx => "cx",
    Cy => "cy",
    R => "r",
    Rx => "rx",
    Ry => "ry",
    X => "x",
    Y => "y",
    DominantBaseline => "dominant-baseline",
    FillOpacity => "fill-opacity",
    FillRule => "fill-rule",
    FloodColor => "flood-color",
    FloodOpacity => "flood-opacity",
    LightingColor => "lighting-color",
    MarkerStart => "marker-start",
    MarkerMid => "marker-mid",
    MarkerEnd => "marker-end",
    PaintOrder => "paint-order",
    ShapeRendering => "shape-rendering",
    StopColor => "stop-color",
    StopOpacity => "stop-opacity",
    StrokeLinecap => "stroke-linecap",
    StrokeLinejoin => "stroke-linejoin",
    StrokeMiterlimit => "stroke-miterlimit",
    StrokeOpacity => "stroke-opacity",
    StrokeWidth => "stroke-width",
    TextAnchor => "text-anchor",
    VectorEffect => "vector-effect",
    AnimationTimingFunction => "animation-timing-function",
    AnimationDirection => "animation-direction",
    AnimationFillMode => "animation-fill-mode",
    AnimationPlayState => "animation-play-state",
    AnimationComposition => "animation-composition",
    AnchorName => "anchor-name",
    PositionAnchor => "position-anchor",
    FieldSizing => "field-sizing",
    InitialLetter => "initial-letter",
}

impl Property {
    /// The properties that the CSS object model of a page (`style`, `getComputedStyle`) lists and has an accessor for. The picture
    /// properties (`CORE..`) come last. The engine makes an accessor for each listed property each time a page starts, and that costs
    /// instructions for each page. The two last core properties (`TranslateX`, `TranslateY`, the parts of `transform` and `translate`) are not listed:
    /// the page has no accessor for them. `from_name` still knows them, so `setProperty` and `getPropertyValue` work for them.
    pub const LISTED: &'static [Property] = Property::ALL.split_at(Property::CORE - 2).0;
    /// The number of properties before the picture properties (`background-image`, `mask-image` and their size, position and repeat, `content`, `backdrop-filter`, `scrollbar-width`). A
    /// computed style has one slot for each of these. The others (`COUNT - CORE`) are one set that most elements share: it is one number
    /// in the style (`cascade::ComputedStyle::picture`). A declaration of one is kept apart from the others (`cascade::Entry::pics`).
    pub const CORE: usize = Property::BackgroundImage as usize;

    /// Is this a picture property (`CORE..`)?
    #[inline(always)]
    pub const fn is_picture(self) -> bool {
        self as usize >= Property::CORE
    }
}

/// A set of properties, one bit for each: what a CSSOM declaration owns (`cascade::InputDeclaration`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mask([u128; 3]);

const _: () = assert!(Property::COUNT <= 3 * 128, "a Mask has a bit for each property");

impl Mask {
    pub const NONE: Mask = Mask([0; 3]);

    #[inline(always)]
    pub fn of(p: Property) -> Mask {
        let mut m = Mask::NONE;
        m.0[p as usize / 128] = 1 << (p as usize % 128);
        m
    }

    #[inline(always)]
    pub fn is_empty(self) -> bool {
        let [a, b, c] = self.0;
        a | b | c == 0
    }

    pub fn count_ones(self) -> u32 {
        // Nearly all masks are one property: no count of the bits then.
        self.0.iter().map(|&w| if w & w.wrapping_sub(1) == 0 { u32::from(w != 0) } else { w.count_ones() }).sum()
    }
}

impl std::ops::BitAnd for Mask {
    type Output = Mask;
    #[inline(always)]
    fn bitand(self, o: Mask) -> Mask {
        let ([a, b, c], [x, y, z]) = (self.0, o.0);
        Mask([a & x, b & y, c & z])
    }
}

impl std::ops::BitOr for Mask {
    type Output = Mask;
    #[inline(always)]
    fn bitor(self, o: Mask) -> Mask {
        let ([a, b, c], [x, y, z]) = (self.0, o.0);
        Mask([a | x, b | y, c | z])
    }
}

impl std::ops::Not for Mask {
    type Output = Mask;
    #[inline(always)]
    fn not(self) -> Mask {
        let [a, b, c] = self.0;
        Mask([!a, !b, !c])
    }
}

impl std::ops::BitAndAssign for Mask {
    #[inline(always)]
    fn bitand_assign(&mut self, o: Mask) {
        *self = *self & o;
    }
}

impl std::ops::BitOrAssign for Mask {
    #[inline(always)]
    fn bitor_assign(&mut self, o: Mask) {
        *self = *self | o;
    }
}

/// A length or a percent. The fixed units are already `Px`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    Px(f32),
    /// Times the font size of this element (of the parent, for `font-size`).
    Em(f32),
    /// Times the font size of the `html` element.
    Rem(f32),
    /// A percent of something that depends on the property: the width of the container, the font size, ...
    /// 50% is `Percent(50.0)`.
    Percent(f32),
    /// 1% of the width of the window, so `10vw` is `Vw(10.0)`.
    Vw(f32),
    Vh(f32),
    /// 1% of the smaller side of the window, and of the larger side.
    Vmin(f32),
    Vmax(f32),
    /// 1% of the width and of the height of the container (`container.rs`), and of its smaller and larger side.
    Cqw(f32),
    Cqh(f32),
    Cqmin(f32),
    Cqmax(f32),
    /// Times the x-height, and times the width of the `0`, of the first font of this element (of the parent, for `font-size`).
    Ex(f32),
    Ch(f32),
    /// The line height of the element.
    Lh(f32),
    /// A `calc()` that mixes units, like `100% - 20px`. The number is the place of its `Linear` in a list. In a declared value
    /// that is the list that `parse_declaration` fills. In a computed value it is the list of the `Styles`: a pair of pixels and percent.
    /// A `min()`, `max()` or `clamp()` is also a `Calc`: its place holds a tree (`calc::encode`, `calc::flatten`), and the first entry has NaN pixels.
    /// Then only the cold code reads the tree, and the hot code of the layout has no other case.
    Calc(u32),
}

/// Every word that a value can be, for all the properties. One list makes the enum, the name of each word, and the way back.
macro_rules! keywords {
    ($($variant:ident => $name:literal,)* ; $($rare:ident => $rare_name:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Keyword {
            $($variant,)*
            $($rare,)*
        }

        impl Keyword {
            /// The word in CSS, like `inline-block`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Keyword::$variant => $name,)*
                    $(Keyword::$rare => $rare_name,)*
                }
            }

            /// The keyword for a word of the properties of `rare.rs`: `from_name` runs for each word of a style sheet and does not know these.
            #[cold]
            #[inline(never)]
            pub fn from_rare_name(word: &str) -> Option<Keyword> {
                static SORTED: std::sync::LazyLock<Vec<(&str, Keyword)>> = std::sync::LazyLock::new(|| {
                    let mut list = vec![$(($rare_name, Keyword::$rare),)*];
                    list.sort_unstable_by_key(|e| e.0);
                    list
                });
                SORTED.binary_search_by_key(&word, |e| e.0).ok().map(|i| SORTED[i].1)
            }

            /// The keyword for a word in lowercase.
            pub fn from_name(word: &str) -> Option<Keyword> {
                match word {
                    $($name => Some(Keyword::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

keywords! {
    Auto => "auto", None => "none", Normal => "normal", CurrentColor => "currentcolor",
    MinContent => "min-content", MaxContent => "max-content", FitContent => "fit-content",
    Block => "block", Inline => "inline", InlineBlock => "inline-block", ListItem => "list-item",
    Table => "table", TableRow => "table-row", TableCell => "table-cell", TableRowGroup => "table-row-group",
    TableHeaderGroup => "table-header-group", TableFooterGroup => "table-footer-group", TableColumn => "table-column", TableColumnGroup => "table-column-group",
    TableCaption => "table-caption", Flex => "flex", InlineFlex => "inline-flex", Grid => "grid",
    InlineGrid => "inline-grid", Left => "left", Right => "right", Both => "both",
    Center => "center", WebkitLeft => "-webkit-left", WebkitRight => "-webkit-right", WebkitCenter => "-webkit-center", Justify => "justify", Start => "start", End => "end", InlineStart => "inline-start", InlineEnd => "inline-end",
    Visible => "visible", Hidden => "hidden", Collapse => "collapse", Solid => "solid",
    Dashed => "dashed", Dotted => "dotted", Double => "double", Groove => "groove",
    Ridge => "ridge", Inset => "inset", Outset => "outset", Pre => "pre",
    Anywhere => "anywhere", BreakWord => "break-word", BreakAll => "break-all",
    Nowrap => "nowrap", PreWrap => "pre-wrap", PreLine => "pre-line", BreakSpaces => "break-spaces",
    Underline => "underline", Overline => "overline", LineThrough => "line-through", Uppercase => "uppercase",
    Lowercase => "lowercase", Capitalize => "capitalize", Italic => "italic", Oblique => "oblique",
    Bold => "bold", Bolder => "bolder", Lighter => "lighter", Larger => "larger",
    Smaller => "smaller", XxSmall => "xx-small", XSmall => "x-small", Small => "small",
    Medium => "medium", Large => "large", XLarge => "x-large", XxLarge => "xx-large",
    XxxLarge => "xxx-large", Thin => "thin", Thick => "thick", Disc => "disc",
    Circle => "circle", Square => "square", Decimal => "decimal", ContentBox => "content-box",
    BorderBox => "border-box", FlowRoot => "flow-root", Clip => "clip", Scroll => "scroll",
    Static => "static", Relative => "relative", Absolute => "absolute", Fixed => "fixed",
    Sticky => "sticky", Row => "row", RowReverse => "row-reverse", Column => "column",
    ColumnReverse => "column-reverse", Wrap => "wrap", WrapReverse => "wrap-reverse", Content => "content", Contents => "contents",
    FlexStart => "flex-start", FlexEnd => "flex-end", SpaceBetween => "space-between", SpaceAround => "space-around",
    SpaceEvenly => "space-evenly", Stretch => "stretch", Baseline => "baseline", SelfStart => "self-start",
    SelfEnd => "self-end", First => "first", Last => "last", LastBaseline => "last baseline",
    Safe => "safe", Unsafe => "unsafe", InlineTable => "inline-table", Separate => "separate",
    Top => "top", Bottom => "bottom", Middle => "middle", Sub => "sub",
    Super => "super", TextTop => "text-top", TextBottom => "text-bottom", Ltr => "ltr",
    Rtl => "rtl", Button => "button", Checkbox => "checkbox", Radio => "radio",
    Textfield => "textfield", Textarea => "textarea", Menulist => "menulist", Text => "text",
    All => "all", Painted => "painted", Fill => "fill", Stroke => "stroke", VisiblePainted => "visiblepainted",
    VisibleFill => "visiblefill", VisibleStroke => "visiblestroke",
    Contain => "contain", Cover => "cover", ScaleDown => "scale-down", Repeat => "repeat", NoRepeat => "no-repeat",
    RepeatX => "repeat-x", RepeatY => "repeat-y", Default => "default", Pointer => "pointer",
    WebkitBox => "-webkit-box", Ellipsis => "ellipsis", Monospace => "monospace", SansSerif => "sans-serif", Serif => "serif",
    Isolate => "isolate",
    ;
    Multiply => "multiply", Screen => "screen", Overlay => "overlay", Darken => "darken", Lighten => "lighten",
    ColorDodge => "color-dodge", ColorBurn => "color-burn", HardLight => "hard-light", SoftLight => "soft-light", Difference => "difference",
    Exclusion => "exclusion", Hue => "hue", Saturation => "saturation", Color => "color", Luminosity => "luminosity",
    PlusLighter => "plus-lighter", Avoid => "avoid", Always => "always", AvoidPage => "avoid-page", Page => "page",
    Recto => "recto", Verso => "verso", AvoidColumn => "avoid-column", Nonzero => "nonzero", Evenodd => "evenodd",
    PaddingBox => "padding-box", MarginBox => "margin-box", FillBox => "fill-box", StrokeBox => "stroke-box", ViewBox => "view-box",
    ClosestSide => "closest-side", FarthestSide => "farthest-side", ClosestCorner => "closest-corner", FarthestCorner => "farthest-corner", Round => "round",
    Space => "space", X => "x", Y => "y", Z => "z", Reverse => "reverse",
    Filled => "filled", Open => "open", Dot => "dot", DoubleCircle => "double-circle", Triangle => "triangle",
    Sesame => "sesame", Mandatory => "mandatory", Proximity => "proximity", Hanging => "hanging", EachLine => "each-line",
    Markers => "markers", Wavy => "wavy", FromFont => "from-font", Under => "under", Over => "over",
    Balance => "balance", Pretty => "pretty", Stable => "stable", Preserve => "preserve", PreserveBreaks => "preserve-breaks",
    PreserveSpaces => "preserve-spaces", Mixed => "mixed", Upright => "upright", Sideways => "sideways", Optimizespeed => "optimizespeed",
    Optimizelegibility => "optimizelegibility", Geometricprecision => "geometricprecision", HorizontalTb => "horizontal-tb", VerticalRl => "vertical-rl", VerticalLr => "vertical-lr",
    SidewaysRl => "sideways-rl", SidewaysLr => "sideways-lr", Embed => "embed", BidiOverride => "bidi-override", IsolateOverride => "isolate-override",
    Plaintext => "plaintext", Manual => "manual", Loose => "loose", Strict => "strict", Outside => "outside",
    Inside => "inside", Light => "light", Dark => "dark", UltraCondensed => "ultra-condensed", ExtraCondensed => "extra-condensed",
    Condensed => "condensed", SemiCondensed => "semi-condensed", SemiExpanded => "semi-expanded", Expanded => "expanded", ExtraExpanded => "extra-expanded",
    UltraExpanded => "ultra-expanded", HistoricalForms => "historical-forms", SmallCaps => "small-caps", AllSmallCaps => "all-small-caps", PetiteCaps => "petite-caps",
    AllPetiteCaps => "all-petite-caps", Unicase => "unicase", TitlingCaps => "titling-caps", Jis78 => "jis78", Jis83 => "jis83",
    Jis90 => "jis90", Jis04 => "jis04", Simplified => "simplified", Traditional => "traditional", FullWidth => "full-width",
    ProportionalWidth => "proportional-width", Ruby => "ruby", CommonLigatures => "common-ligatures", NoCommonLigatures => "no-common-ligatures", DiscretionaryLigatures => "discretionary-ligatures",
    NoDiscretionaryLigatures => "no-discretionary-ligatures", HistoricalLigatures => "historical-ligatures", NoHistoricalLigatures => "no-historical-ligatures", Contextual => "contextual", NoContextual => "no-contextual",
    LiningNums => "lining-nums", OldstyleNums => "oldstyle-nums", ProportionalNums => "proportional-nums", TabularNums => "tabular-nums", DiagonalFractions => "diagonal-fractions",
    StackedFractions => "stacked-fractions", Ordinal => "ordinal", SlashedZero => "slashed-zero", Compact => "compact", Local => "local",
    BorderArea => "border-area", NoClip => "no-clip", Add => "add", Subtract => "subtract", Intersect => "intersect",
    Exclude => "exclude", MatchSource => "match-source", Alpha => "alpha", Luminance => "luminance", FromImage => "from-image",
    Smooth => "smooth", CrispEdges => "crisp-edges", Pixelated => "pixelated", WebkitOptimizeContrast => "-webkit-optimize-contrast", Show => "show",
    Hide => "hide", Economy => "economy", Exact => "exact", Horizontal => "horizontal", Vertical => "vertical",
    Flat => "flat", Preserve3d => "preserve-3d", Size => "size", InlineSize => "inline-size", Layout => "layout",
    Style => "style", Paint => "paint", ScrollState => "scroll-state", Manipulation => "manipulation", PanX => "pan-x",
    PanY => "pan-y", PanLeft => "pan-left", PanRight => "pan-right", PanUp => "pan-up", PanDown => "pan-down",
    PinchZoom => "pinch-zoom", Srgb => "srgb", Linearrgb => "linearrgb", Alphabetic => "alphabetic", Central => "central",
    Ideographic => "ideographic", Mathematical => "mathematical", TextAfterEdge => "text-after-edge", TextBeforeEdge => "text-before-edge", Crispedges => "crispedges",
    Butt => "butt", Miter => "miter", Bevel => "bevel", NonScalingStroke => "non-scaling-stroke", LowerRoman => "lower-roman",
    UpperRoman => "upper-roman", LowerAlpha => "lower-alpha", UpperAlpha => "upper-alpha", LowerLatin => "lower-latin", UpperLatin => "upper-latin",
    LowerGreek => "lower-greek", DecimalLeadingZero => "decimal-leading-zero", Armenian => "armenian", Georgian => "georgian", DisclosureOpen => "disclosure-open",
    DisclosureClosed => "disclosure-closed", Help => "help", Wait => "wait", Crosshair => "crosshair", Move => "move",
    NotAllowed => "not-allowed", Grab => "grab", Grabbing => "grabbing", ColResize => "col-resize", RowResize => "row-resize",
    NResize => "n-resize", EResize => "e-resize", SResize => "s-resize", WResize => "w-resize", NeResize => "ne-resize",
    NwResize => "nw-resize", SeResize => "se-resize", SwResize => "sw-resize", EwResize => "ew-resize", NsResize => "ns-resize",
    NeswResize => "nesw-resize", NwseResize => "nwse-resize", ZoomIn => "zoom-in", ZoomOut => "zoom-out", ContextMenu => "context-menu",
    Progress => "progress", Cell => "cell", VerticalText => "vertical-text", Alias => "alias", Copy => "copy",
    NoDrop => "no-drop", AllScroll => "all-scroll", KeepAll => "keep-all", UnderlineOverline => "underline overline", UnderlineLineThrough => "underline line-through",
    OverlineLineThrough => "overline line-through", UnderlineOverlineLineThrough => "underline overline line-through", BoundingBox => "bounding-box",
    Revert => "revert",
}

/// The value of one property. It does not say which property: a `Declared` has that.
#[derive(Debug, Clone, Copy)]
pub enum Value {
    /// `inherit`: take the value of the parent.
    Inherit,
    /// `initial`: take the starting value of the property.
    Initial,
    /// `unset`: `inherit` for a property that is inherited, `initial` for the others.
    Unset,
    /// `revert-layer`: the declarations of this cascade layer do not count (`RuleSet::roll_back`). A computed value is never this.
    RevertLayer,
    Color(Color),
    ColorExpr(u32),
    Length(Length),
    /// `font-weight: 700`, `line-height: 1.5`.
    Number(f32),
    Keyword(Keyword),
    /// The value has `var()` in it. The number is the place of its `VarDecl` in `Side::deferred`. The cascade reads the text when it knows
    /// the custom properties of the element.
    Var(u32),
    /// A track list, a line or area names: the place of a `grid::Grid` in `Side::grids` (declared) or `Styles::grids` (computed).
    Grid(u32),
}

impl PartialEq for Value {
    /// Nearly each compare is with a keyword: that one is a test in place. Layout does it a few times for each box.
    #[inline(always)]
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Keyword(a), Value::Keyword(b)) => a == b,
            (Value::Keyword(_), _) | (_, Value::Keyword(_)) => false,
            _ => self.same(other),
        }
    }
}

impl Value {
    #[inline(never)]
    fn same(&self, other: &Value) -> bool {
        use Value::*;
        match (self, other) {
            (Inherit, Inherit) | (Initial, Initial) | (Unset, Unset) | (RevertLayer, RevertLayer) => true,
            (Color(a), Color(b)) => a == b,
            (Length(a), Length(b)) => a == b,
            (Number(a), Number(b)) => a == b,
            (ColorExpr(a), ColorExpr(b)) | (Var(a), Var(b)) | (Grid(a), Grid(b)) => a == b,
            _ => false,
        }
    }
}

/// One property with its value, after the shorthands are split.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Declared {
    pub property: Property,
    pub value: Value,
    pub important: bool,
    /// 0 for a physical name. 1 for a logical one of the inline axis (`margin-inline-start`), 2 for one of the block axis and for a size. `property`
    /// is the one for horizontal text and `ltr`: the cascade swaps left and right in an `rtl` element, and turns all of them in vertical text (`flow.rs`).
    pub mirror: u8,
}

/// Read one declaration, and add what it means to `out`: one item for a longhand, more for a shorthand.
/// Gives `false`, and adds nothing, when the name is not known or the value is not good.
/// A `calc()` that mixes units goes in `side.calcs`, and a value with `var()` goes in `side.deferred`: the value points to them.
/// `name` must be in lowercase (the parser does it). A value with `env()` is read again with each `env()` replaced (`var::substitute_env`);
/// this runs only after the value was not good, so a good declaration never pays for it.
pub fn parse_declaration(mut name: &str, value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> bool {
    let written = name;
    // `-webkit-mask-image` is `mask-image`: the same property with the prefix taken off. So is `grid-gap` for `gap`, and the same for
    // `grid-row-gap` and `grid-column-gap`. The second round runs only after a name or a value was not good, so a good declaration never pays
    // for it. (One call of `parse_known`, so that it is inlined once.)
    loop {
        if parse_known(name, value, important, side, out) {
            return true;
        }
        match name.strip_prefix("-webkit-") {
            Some(n) if n.starts_with("mask") || n == "user-select" || n == "backdrop-filter" => name = n,
            _ => match name.strip_prefix("grid-") {
                Some(n @ ("gap" | "row-gap" | "column-gap")) => name = n,
                _ => {
                    // The other names and values: `rare.rs`. An alias goes around once more, for `var()` and `inherit`.
                    let real = crate::rare::alias(name);
                    if real != name {
                        name = real;
                        continue;
                    }
                    return crate::rare::declaration(name, value, important, side, out) || value.contains('(') && (with_env(written, value, important, side, out) || with_scheme(written, value, important, side, out)) || crate::system::replace(value).is_some_and(|text| parse_declaration(written, &text, important, side, out));
                }
            },
        }
    }
}

/// `parse_declaration` again, with each `env()` of the value replaced. The text it reads has no `env()`, so it calls this once at most.
#[cold]
#[inline(never)]
fn with_env(name: &str, value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> bool {
    var::has_env(value) && var::substitute_env(value).is_some_and(|text| parse_declaration(name, &text, important, side, out))
}

/// `parse_declaration` again, for a value with `light-dark()`. Its two sides must be good. The value waits for the scheme of the element, like a
/// value with `var()` waits for the custom properties (`RuleSet::read_var`).
#[cold]
#[inline(never)]
fn with_scheme(name: &str, value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> bool {
    let (Some(light), Some(dark)) = (var::pick_scheme(value, false), var::pick_scheme(value, true)) else { return false };
    let mut read = Vec::new();
    if !parse_declaration(name, &light, important, &mut Side::default(), &mut Vec::new()) || !parse_declaration(name, &dark, important, &mut Side::default(), &mut read) {
        return false;
    }
    side.deferred.push(Deferred::Variable(VarDecl { name: name.into(), text: value.trim().into() }));
    let index = side.deferred.len() as u32 - 1;
    out.extend(read.iter().map(|d| Declared { value: Value::Var(index), ..*d }));
    true
}

/// `transform`: a plain move as `TranslateX` and `TranslateY`, any other list as a `Grid::Transform` in `TranslateX`. `Some(false)`: the value is
/// not good. Several moves add up when their units agree (two `px`, two `%`).
fn transform_declaration(value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> Option<bool> {
    let text = value.trim();
    let zero = Value::Length(Length::Px(0.0));
    let mut emit = |x: Value, y: Value| {
        out.push(Declared { property: Property::TranslateX, value: x, important, mirror: 0 });
        out.push(Declared { property: Property::TranslateY, value: y, important, mirror: 0 });
    };
    if text.eq_ignore_ascii_case("none") {
        emit(zero, zero);
        return Some(true);
    }
    // One argument: a length, a percent or `0`.
    fn part(p: Part) -> Option<Length> {
        match p {
            Part::Length(l) => Some(l),
            Part::Percent(p) => Some(Length::Percent(p)),
            Part::Number { value: 0.0, .. } => Some(Length::Px(0.0)),
            _ => Option::None,
        }
    }
    fn arg(t: &str, side: &mut Side) -> Option<Length> {
        match *Parts::read(t, side)?.as_slice() {
            [p] => part(p),
            _ => Option::None,
        }
    }
    let (mut x, mut y) = (Length::Px(0.0), Length::Px(0.0));
    let (mut pure, mut steps) = (true, Vec::new());
    if let Some(Part::Wide(w)) = Parts::read(text, side).as_ref().and_then(|p| p.as_slice().first().copied().filter(|_| p.len == 1)) {
        emit(w, w);
        return Some(true);
    }
    let mut rest = text;
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else { return Some(false) };
        let func = rest[..open].trim().to_ascii_lowercase();
        // The matching `)`.
        let mut depth = 0;
        let mut close = None;
        for (i, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else { return Some(false) };
        let inner = &rest[open + 1..close];
        rest = rest[close + 1..].trim_start();
        // The arguments, cut at the commas that are not inside a function.
        let mut args = Vec::new();
        let (mut depth, mut from) = (0, 0);
        for (i, c) in inner.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    args.push(&inner[from..i]);
                    from = i + 1;
                }
                _ => {}
            }
        }
        args.push(&inner[from..]);
        let Some(step) = crate::transform::function(&func, &args, &mut |t| arg(t, side)) else { return Some(false) };
        // A plain move stays two lengths; the sum fails when the units differ.
        match step {
            crate::transform::Func::Translate(dx, dy) if pure => match (add(x, dx), add(y, dy)) {
                (Some(nx), Some(ny)) => (x, y) = (nx, ny),
                _ => pure = false,
            },
            _ => pure = false,
        }
        steps.push(step);
        if func == "translate3d" && let Some(z) = arg(args[2], side) && z != Length::Px(0.0) {
            pure = false;
            steps.push(crate::transform::Func::Deep(z));
        }
    }
    if !pure || (!steps.is_empty() && (x, y) == (Length::Px(0.0), Length::Px(0.0))) {
        // Not a plain move, or a move of 0: Chrome gives a matrix (`translate(0, 0)` is not `none`). A `calc()` goes in the list as its sum, a `min()` cannot.
        let mut steps = crate::transform::fold(steps);
        for step in &mut steps {
            match step {
                crate::transform::Func::Translate(x, y) if matches!(x, Length::Calc(_)) || matches!(y, Length::Calc(_)) => {
                    let sum = |l: Length| match l {
                        Length::Calc(i) => Some(side.calcs[i as usize]).filter(|l| !crate::calc::is_tree(*l)),
                        l => Some(crate::calc::Linear::from_length(l)),
                    };
                    let (Some(x), Some(y)) = (sum(*x), sum(*y)) else { return Some(false) };
                    *step = crate::transform::Func::Sum(Box::new([x, y]));
                }
                crate::transform::Func::Deep(Length::Calc(_)) | crate::transform::Func::Perspective(Length::Calc(_)) => return Some(false),
                _ => {}
            }
        }
        side.grids.push(crate::grid::Grid::Transform(steps));
        emit(Value::Grid(side.grids.len() as u32 - 1), zero);
        return Some(true);
    }
    emit(Value::Length(x), Value::Length(y));
    Some(true)
}

/// Add two lengths of the same unit. A zero `px` goes with any unit. `None` for a mix.
fn add(a: Length, b: Length) -> Option<Length> {
    use Length::*;
    match (a, b) {
        (Px(x), l) | (l, Px(x)) if x == 0.0 => Some(l),
        (Px(x), Px(y)) => Some(Px(x + y)),
        (Percent(x), Percent(y)) => Some(Percent(x + y)),
        (Em(x), Em(y)) => Some(Em(x + y)),
        (Rem(x), Rem(y)) => Some(Rem(x + y)),
        (Vw(x), Vw(y)) => Some(Vw(x + y)),
        (Vh(x), Vh(y)) => Some(Vh(x + y)),
        _ => Option::None,
    }
}

#[inline(always)]
fn parse_known(name: &str, value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> bool {
    if var::has_var(value) {
        // A `var()` that is not written well (`var(--a`, `var(x)`) is not good now. We test it with any value for the names.
        if var::substitute(value, &mut |_| Some(String::new())).is_none() {
            return false;
        }
        // The value is not known until the custom properties are. A shorthand gives all its longhands the same value.
        let single = Property::from_name(name).map(|p| [p]);
        let Some(list) = all_longhands(name).or_else(|| logical(name)).or(single.as_ref().map(|p| &p[..])) else { return false };
        let mirror = mirrors(name);
        side.deferred.push(Deferred::Variable(VarDecl { name: name.into(), text: value.trim().into() }));
        let index = side.deferred.len() as u32 - 1;
        out.extend(list.iter().map(|&property| Declared { property, value: Value::Var(index), important, mirror }));
        return true;
    }
    if name == "transform" && let Some(ok) = transform_declaration(value, important, side, out) {
        return ok;
    }
    if name == "transform-origin" {
        return origin_declaration(value, important, side, out);
    }
    if name == "clip" && let Some(ok) = clip_declaration(value, important, out) {
        return ok;
    }
    if name == "box-shadow" && let Some(ok) = shadow_declaration(value, important, side, out) {
        return ok;
    }
    if name == "stroke-dasharray" && let Some(ok) = dash_declaration(value, important, side, out) {
        return ok;
    }
    if let Some(ok) = crate::grid::declaration(name, value, important, side, out) {
        return ok;
    }
    if let Some(ok) = crate::motion::declaration(name, value, important, side, out) {
        return ok;
    }
    if name == "content" {
        return crate::content::declaration(value, important, out);
    }
    let Some(parts) = Parts::read(value, side) else { return false };
    let start = out.len();
    // `expand` says so when `name` is a logical property of the inline axis. It is the last arm there: a physical name never pays for it.
    let mirror = std::cell::Cell::new(0);
    let ok = expand(name, value, &parts, &mirror, &mut |property, value| out.push(Declared { property, value, important, mirror: mirror.get() }));
    if !ok {
        out.truncate(start);
        // A shorthand may have added some items before it found the mistake. Take them back.
    }
    ok
}

/// `transform-origin`: one or two places (`left`, `50% 0`, `10px bottom`), and a z offset. The value is a `Grid::Origin`
/// with the three lengths. It has one slot: a second property would pass the 128 bits of a declaration (`browser_style_block.rs`). The initial
/// value is the keyword `center`.
fn origin_declaration(value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> bool {
    let Some(parts) = Parts::read(value, side) else { return false };
    let mut emit = |value| out.push(Declared { property: Property::TransformOrigin, value, important, mirror: 0 });
    let mut z = Length::Px(0.0);
    let slice = match parts.as_slice() {
        [a, b, Part::Number { value: 0.0, .. }] => &[*a, *b][..],
        [a, b, Part::Length(l)] if !matches!(l, Length::Calc(_)) => {
            z = *l;
            &[*a, *b][..]
        }
        s => s,
    };
    if let [Part::Wide(w)] = slice {
        emit(*w);
        return true;
    }
    match position_values(slice) {
        Some([Value::Length(x), Value::Length(y)]) => {
            let (Some(x), Some(y)) = (listed(x, side, true), listed(y, side, true)) else { return false };
            side.grids.push(crate::grid::Grid::Origin(crate::grid::Origin([x, y, z])));
            emit(Value::Grid(side.grids.len() as u32 - 1));
            true
        }
        _ => false,
    }
}

/// `clip: rect(top, right, bottom, left)`. `None`: the value is a word (`auto`, `inherit`), for the usual path. Only a `rect()` with no area
/// counts: the value is `none` for it, `auto` for any other rect (a gap: a rect with an area is good and clips nothing). A rect is empty
/// when `right <= left` or `bottom <= top`, with `px` or unit-less numbers; the idiom for screen reader text is `rect(0, 0, 0, 0)`.
fn clip_declaration(value: &str, important: bool, out: &mut Vec<Declared>) -> Option<bool> {
    let lower = value.trim().to_ascii_lowercase();
    let inner = lower.strip_prefix("rect(")?.strip_suffix(')')?;
    let px = |t: &str| if t == "auto" { None } else { t.strip_suffix("px").unwrap_or(t).parse::<f32>().ok() };
    let v: Vec<&str> = inner.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).collect();
    let [t, r, b, l] = v[..] else { return Some(false) };
    let empty = matches!((px(t), px(b)), (Some(t), Some(b)) if b <= t) || matches!((px(r), px(l)), (Some(r), Some(l)) if r <= l);
    out.push(Declared { property: Property::Clip, value: Value::Keyword(if empty { Keyword::None } else { Keyword::Auto }), important, mirror: 0 });
    Some(true)
}

/// `l` for a list (`Grid`): a calculation goes from the entries of the sheet to the table for lists. `None` for a percent that is not `percent`.
fn listed(l: Length, side: &Side, percent: bool) -> Option<Length> {
    let Length::Calc(i) = l else { return Some(l) };
    let node = calc::decode(&|at| side.calcs[at], i as usize).0;
    if !percent && node.any(&|l| l.pct() != 0.0) {
        return None;
    }
    calc::keep_declared(match node {
        calc::Node::Leaf(l) => Calc::Length(l),
        node => Calc::Math(node),
    })
}

/// `box-shadow`: a list of shadows, each `[inset] x y [blur [spread]] [color]` (the lengths together, the three groups in any order). The value
/// is a `Grid::Shadows`. `None`: the value is one word (`none`, `inherit`), for the usual path. A color that needs the element (`color-mix()`
/// with `currentcolor`) is drawn as `currentcolor` (a gap).
fn shadow_declaration(value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> Option<bool> {
    let mut layers = Vec::new();
    let (mut depth, mut from) = (0i32, 0);
    for (i, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                layers.push(&value[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    layers.push(&value[from..]);
    let mut list = Vec::with_capacity(layers.len());
    for layer in layers {
        let Some(parts) = Parts::read(layer, side) else { return Some(false) };
        if let [Part::Keyword(_) | Part::Wide(_)] = parts.as_slice() {
            return if list.is_empty() && !value.contains(',') { None } else { Some(false) };
        }
        let mut s = crate::grid::Shadow { x: Length::Px(0.0), y: Length::Px(0.0), blur: Length::Px(0.0), spread: Length::Px(0.0), color: None, inset: false };
        let (mut lengths, mut colored, mut last) = (0, false, usize::MAX);
        for (i, part) in parts.as_slice().iter().enumerate() {
            let l = match *part {
                Part::Length(l) => match listed(l, side, false) {
                    Some(l) => l,
                    None => return Some(false),
                },
                Part::Number { value: 0.0, .. } => Length::Px(0.0),
                Part::Keyword(Keyword::Inset) if !s.inset => {
                    s.inset = true;
                    continue;
                }
                Part::Color(c) if !colored => {
                    (s.color, colored) = (Some(c), true);
                    continue;
                }
                Part::ColorExpr(_) | Part::Keyword(Keyword::CurrentColor) if !colored => {
                    colored = true;
                    continue;
                }
                _ => return Some(false),
            };
            // The lengths come one after the other, at most four, and the blur is not negative.
            if lengths == 4 || (lengths > 0 && last != i - 1) || (lengths == 2 && crate::grid::len_value(l) < 0.0) {
                return Some(false);
            }
            *[&mut s.x, &mut s.y, &mut s.blur, &mut s.spread][lengths] = l;
            (lengths, last) = (lengths + 1, i);
        }
        if lengths < 2 || parts.more {
            return Some(false);
        }
        list.push(s);
    }
    side.grids.push(crate::grid::Grid::Shadows(list));
    out.push(Declared { property: Property::BoxShadow, value: Value::Grid(side.grids.len() as u32 - 1), important, mirror: 0 });
    Some(true)
}

/// `stroke-dasharray`: lengths or numbers (user units, kept as `px`), apart by commas or spaces, none negative. The value is a
/// `Grid::Dash`. `None`: the value is one word that is not a length (`none`, `inherit`), for the usual path.
fn dash_declaration(value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> Option<bool> {
    let parts = Parts::read(&value.replace(',', " "), side)?;
    if let [Part::Keyword(_) | Part::Wide(_)] = parts.as_slice() {
        return None;
    }
    let mut list = Vec::with_capacity(parts.as_slice().len());
    for part in parts.as_slice() {
        list.push(match *part {
            Part::Number { value, .. } if value >= 0.0 => Length::Px(value),
            Part::Length(l) if !matches!(l, Length::Percent(_)) && crate::grid::len_value(l) >= 0.0 => match listed(l, side, false) {
                Some(l) => l,
                None => return Some(false),
            },
            _ => return Some(false),
        });
    }
    if parts.more {
        return Some(false);
    }
    side.grids.push(crate::grid::Grid::Dash(crate::grid::Dash(list)));
    out.push(Declared { property: Property::StrokeDasharray, value: Value::Grid(side.grids.len() as u32 - 1), important, mirror: 0 });
    Some(true)
}

/// A typed deferred entry. Variable declarations and currentColor expressions share
/// one arena so ordinary Side values need no extra empty collection.
#[derive(Debug, Clone, PartialEq)]
pub enum Deferred {
    Variable(VarDecl),
    Color(crate::modern_color::Expression),
}

/// Indexed calculations, deferred declarations and color expressions, and grid lists.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Side {
    pub calcs: Vec<Linear>,
    pub deferred: Vec<Deferred>,
    pub grids: Vec<crate::grid::Grid>,
}

/// One piece of a value, after the tokens are read. A function like `rgb(...)` is one piece.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Color(Color),
    ColorExpr(u32),
    Length(Length),
    Number { value: f32, int: bool },
    Percent(f32),
    Keyword(Keyword),
    /// `inherit`, `initial` or `unset`.
    Wide(Value),
    Slash,
    /// `url(...)`: the number of the address (`urls::intern`; 0 when it was not kept).
    Url(u32),
    /// A gradient: the place of its `Grid::Gradient` in `Side::grids`. `None` is an image that we do not draw (`image-set(...)`, or a
    /// gradient that we cannot read): it is `none` for the image properties.
    Gradient(Option<u32>),
    /// Something that is wrong in every property: a bad color (`#ff`, `rgb(1,2)`), or a `!` or other mark with no meaning.
    Bad,
    /// Anything else that may be good: a string, a url, a comma, a name that we do not know, a function that we do not know.
    Other,
}

/// The parts of a value. At most 8 are kept, in an array: no allocation.
struct Parts {
    items: [Part; 8],
    len: usize,
    /// There were more than 8. Only `font` takes this (its family list is long).
    more: bool,
    /// The number of parts before the first comma of the value (all of them if there is none): the first layer of `a, b`.
    layer: usize,
}

impl Parts {
    /// `None` when the value has no part, or a part that is a mistake in every property (a `{` block, for example).
    #[inline(always)]
    fn read(value: &str, side: &mut Side) -> Option<Parts> {
        let mut parts = Parts { items: [Part::Other; 8], len: 0, more: false, layer: usize::MAX };
        let mut tokens = tokenize(value);
        while let Some(token) = tokens.next() {
            let part = match token {
                Token::Whitespace => continue,
                Token::Ident(name) => ident(&name),
                Token::Hash { value, .. } => Color::hex(&value).map_or(Part::Bad, Part::Color),
                Token::Number { value, is_int } => Part::Number { value, int: is_int },
                Token::Percentage(v) => Part::Percent(v),
                Token::Dimension { value, unit, .. } => length(value, &unit).map_or(Part::Bad, Part::Length),
                Token::Delim('/') => Part::Slash,
                Token::Function(name) if color::is_function(&name) && crate::modern_color::plain(tokens.rest()) => color::parse_function(&name, &mut tokens).map_or(Part::Bad, Part::Color),
                Token::Function(name) if crate::modern_color::starts(&name, tokens.rest()) => match crate::modern_color::read(&name, &mut tokens) {
                    None => Part::Bad,
                    Some(expr) if !expr.dependent() => Part::Color(expr.resolve(Color::BLACK)),
                    Some(expr) => { let i = side.deferred.len() as u32; side.deferred.push(Deferred::Color(expr)); Part::ColorExpr(i) }
                },
                Token::Function(name) if calc::is_calc(&name) || calc::is_math(&name) => read_calc(&name, &mut tokens, &mut side.calcs),
                Token::Function(name) => picture_function(&name, &mut tokens, side),
                Token::Url(address) => Part::Url(crate::urls::intern(address.trim())),
                Token::Comma => {
                    parts.layer = parts.layer.min(parts.len);
                    Part::Other
                }
                Token::OpenParen | Token::OpenSquare | Token::OpenCurly => {
                    skip_block(&mut tokens);
                    Part::Other
                }
                Token::Semicolon | Token::CloseParen | Token::CloseSquare | Token::CloseCurly => return None,
                Token::Delim(_) | Token::BadString | Token::BadUrl | Token::Colon => Part::Bad,
                _ => Part::Other,
            };
            if parts.len < 8 {
                parts.items[parts.len] = part;
                parts.len += 1;
            } else {
                parts.more = true;
            }
        }
        (parts.len > 0).then_some(parts)
    }

    fn as_slice(&self) -> &[Part] {
        &self.items[..self.len]
    }
}

/// After `calc(`, `min(`, ...: read to the matching `)` and compute.
#[inline(never)]
pub(crate) fn math(name: &str, tokens: &mut Tokens<'_>) -> Option<Calc> {
    let mut inner = Vec::new();
    let mut depth = 1u32;
    for token in tokens.by_ref() {
        match token {
            Token::Function(_) | Token::OpenParen | Token::OpenSquare | Token::OpenCurly => depth += 1,
            Token::CloseParen | Token::CloseSquare | Token::CloseCurly => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        inner.push(token);
    }
    // A `calc(` that is not closed ends with the value: the standard closes it there.
    if calc::is_calc(name) { calc::parse(&inner, length) } else { calc::parse_fn(name, &inner, length) }
}

/// `math` as a part: a number is a number, one unit is a plain length, and a mix goes in `calcs`.
fn read_calc(name: &str, tokens: &mut Tokens<'_>, calcs: &mut Vec<Linear>) -> Part {
    match math(name, tokens) {
        Some(Calc::Math(node)) => {
            let at = calcs.len() as u32;
            calc::encode(&node, calcs);
            Part::Length(Length::Calc(at))
        }
        Some(Calc::Number(value)) => Part::Number { value, int: value.fract() == 0.0 },
        Some(Calc::Length(lin)) => match lin.single() {
            Some(Length::Percent(p)) => Part::Percent(p),
            Some(l) => Part::Length(l),
            None => {
                calcs.push(lin);
                Part::Length(Length::Calc(calcs.len() as u32 - 1))
            }
        },
        None => Part::Bad,
    }
}

/// After `url(`: `"address")`. A function with anything else inside is not an address that we know.
fn read_url(tokens: &mut Tokens<'_>) -> Part {
    let mut address = Part::Other;
    while let Some(token) = tokens.next() {
        match token {
            Token::Whitespace => {}
            Token::String(text) if matches!(address, Part::Other) => address = Part::Url(crate::urls::intern(text.trim())),
            Token::CloseParen => return address,
            _ => {
                skip_block(tokens);
                return Part::Other;
            }
        }
    }
    address
}

/// A function that no other property reads: `url(...)`, a gradient or `image-set(...)` are pictures, the others are skipped.
#[inline(never)]
fn picture_function(name: &str, tokens: &mut Tokens<'_>, side: &mut Side) -> Part {
    if name.eq_ignore_ascii_case("url") {
        return read_url(tokens);
    }
    if !is_gradient(name) {
        skip_block(tokens);
        return Part::Other;
    }
    Part::Gradient(crate::gradient::read(name, tokens).map(|g| {
        side.grids.push(crate::grid::Grid::Gradient(Box::new(g)));
        side.grids.len() as u32 - 1
    }))
}

/// `calc()`, `min()` and the like as a sum of units. `None` for a number, or for a `min()` or `max()` that waits for layout.
pub(crate) fn read_linear(name: &str, tokens: &mut Tokens<'_>) -> Option<Linear> {
    let mut calcs = Vec::new();
    let length = match read_calc(name, tokens, &mut calcs) {
        Part::Length(Length::Calc(i)) => return calcs.get(i as usize).copied().filter(|l| !calc::is_tree(*l)),
        Part::Length(l) => l,
        Part::Percent(p) => Length::Percent(p),
        _ => return None,
    };
    (!matches!(length, Length::Calc(_))).then(|| Linear::from_length(length))
}

/// `linear-gradient`, `radial-gradient`, `conic-gradient`, their `repeating-` forms, and `image-set`.
fn is_gradient(name: &str) -> bool {
    let name = name.strip_prefix("repeating-").unwrap_or(name);
    let b = name.as_bytes();
    name.eq_ignore_ascii_case("image-set") || b.len() > 8 && b[b.len() - 8..].eq_ignore_ascii_case(b"gradient")
}

/// Read to the end of the block that was just opened. A stack of depth only: a deep `((((` cannot overflow the call stack.
pub(crate) fn skip_block(tokens: &mut Tokens<'_>) {
    let mut depth = 1u32;
    while depth > 0 {
        match tokens.next() {
            Some(Token::Function(_) | Token::OpenParen | Token::OpenSquare | Token::OpenCurly) => depth += 1,
            Some(Token::CloseParen | Token::CloseSquare | Token::CloseCurly) => depth -= 1,
            Some(_) => {}
            None => return,
        }
    }
}

/// A word: a keyword, a color name, `inherit`, or something we do not know.
fn ident(name: &str) -> Part {
    // The longest word that we know has 20 letters. A longer one is not ours. This way we lowercase on the stack.
    let mut buf = [0u8; 24];
    let Some(slot) = buf.get_mut(..name.len()) else { return Part::Other };
    slot.copy_from_slice(name.as_bytes());
    slot.make_ascii_lowercase();
    let Ok(lower) = std::str::from_utf8(slot) else { return Part::Other };
    match lower {
        "inherit" => return Part::Wide(Value::Inherit),
        "initial" => return Part::Wide(Value::Initial),
        "unset" => return Part::Wide(Value::Unset),
        "revert" => return Part::Wide(Value::Keyword(Keyword::Revert)),
        "revert-layer" => return Part::Wide(Value::RevertLayer),
        _ => {}
    }
    if let Some(keyword) = Keyword::from_name(lower) {
        return Part::Keyword(keyword);
    }
    Color::named(lower).map_or(Part::Other, Part::Color)
}

thread_local! {
    /// Did a style sheet of this thread have a container unit? Then the styles can need the sizes of a layout (`container.rs`).
    pub static CONTAINER_UNITS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Did a style sheet of this thread have `ex`, `ch` or `lh`? Then the styles need the font of each element.
    pub static FONT_UNITS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The x-height, the width of the `0` and the line height in em for a style with its font properties and `line-height`. The layout crate reads the fonts and sets it.
    pub static FONT_UNITS_OF: std::cell::Cell<fn(&crate::cascade::ComputedStyle) -> (f32, f32, f32)> = const { std::cell::Cell::new(built_in_units) };
}

/// The x-height of Noto Sans Mono (`OS/2` `sxHeight` 536 of 1000), the `0` of Noto Sans (572 of 1000 wide), and the line height.
fn built_in_units(style: &crate::cascade::ComputedStyle) -> (f32, f32, f32) {
    let lh = match style.get(Property::LineHeight) {
        Value::Number(n) => n,
        Value::Keyword(_) => 1.362,
        _ => style.px(Property::LineHeight) / style.px(Property::FontSize),
    };
    (0.536, 0.572, lh)
}

#[cold]
fn font_length(l: Length) -> Option<Length> {
    FONT_UNITS.set(true);
    Some(l)
}

#[cold]
fn container_length(value: f32, unit: &str) -> Option<Length> {
    // The inline axis is the width: the container units do not follow `writing-mode`.
    let make = match &*unit.to_ascii_lowercase() {
        "cqw" | "cqi" => Length::Cqw,
        "cqh" | "cqb" => Length::Cqh,
        "cqmin" => Length::Cqmin,
        "cqmax" => Length::Cqmax,
        _ => return None,
    };
    CONTAINER_UNITS.set(true);
    Some(make(value))
}

/// A number with a unit. `None` for a unit that we do not know.
pub(crate) fn length(value: f32, unit: &str) -> Option<Length> {
    // 96 px in an inch: this is fixed by the CSS standard, for every screen.
    let px = |per_unit: f32| Some(Length::Px(value * per_unit));
    let is = |name: &str| unit.eq_ignore_ascii_case(name);
    if is("px") {
        px(1.0)
    } else if is("em") {
        Some(Length::Em(value))
    } else if is("rem") {
        Some(Length::Rem(value))
    } else if is("vw") || is("dvw") || is("svw") || is("lvw") {
        Some(Length::Vw(value))
    } else if is("vh") || is("dvh") || is("svh") || is("lvh") {
        Some(Length::Vh(value))
    } else if is("vmin") {
        Some(Length::Vmin(value))
    } else if is("vmax") {
        Some(Length::Vmax(value))
    } else if unit.len() > 2 && unit.as_bytes()[..2].eq_ignore_ascii_case(b"cq") {
        container_length(value, unit)
    } else if is("pt") {
        px(96.0 / 72.0)
    } else if is("pc") {
        px(16.0)
    } else if is("in") {
        px(96.0)
    } else if is("cm") {
        px(96.0 / 2.54)
    } else if is("mm") {
        px(96.0 / 25.4)
    } else if is("q") {
        px(96.0 / 101.6)
    } else if is("ex") {
        font_length(Length::Ex(value))
    } else if is("cap") {
        // The cap height of the built-in fonts (`OS/2` `sCapHeight` 714 of 1000).
        Some(Length::Em(value * 0.714))
    } else if is("ch") {
        font_length(Length::Ch(value))
    } else if is("lh") {
        font_length(Length::Lh(value))
    } else {
        Option::None
    }
}

/// Give each longhand of the declaration `name` to `emit`. `false` if the name or the value is not good.
#[inline(always)]
fn expand(name: &str, value: &str, parts: &Parts, mirror: &std::cell::Cell<u8>, emit: &mut dyn FnMut(Property, Value)) -> bool {
    use Property::*;
    let slice = parts.as_slice();
    // `inherit`, `initial` and `unset` are the whole value, for a longhand and for a shorthand.
    if let [Part::Wide(wide)] = slice {
        return match all_longhands(name) {
            Some(list) => {
                list.iter().for_each(|&p| emit(p, *wide));
                true
            }
            None => match Property::from_name(name) {
                Some(p) => {
                    emit(p, *wide);
                    true
                }
                None => logical(name).is_some_and(|list| {
                    mirror.set(mirrors(name));
                    list.iter().for_each(|&p| emit(p, *wide));
                    true
                }),
            },
        };
    }
    if parts.more && name != "font" && name != "font-family" {
        return false;
    }
    match name {
        "margin" => sides(slice, [MarginTop, MarginRight, MarginBottom, MarginLeft], emit),
        "inset" => sides(slice, [Top, Right, Bottom, Left], emit),
        "flex" => flex(slice, emit),
        "flex-flow" => {
            let (mut dir, mut wrap) = (Option::None, Option::None);
            for &part in slice {
                match (longhand(FlexDirection, part), longhand(FlexWrap, part)) {
                    (Some(v), _) if dir.is_none() => dir = Some(v),
                    (_, Some(v)) if wrap.is_none() => wrap = Some(v),
                    _ => return false,
                }
            }
            if slice.is_empty() || slice.len() > 2 {
                return false;
            }
            emit(FlexDirection, dir.unwrap_or(Value::Keyword(Keyword::Row)));
            emit(FlexWrap, wrap.unwrap_or(Value::Keyword(Keyword::Nowrap)));
            true
        }
        "gap" => match *slice {
            [r] | [r, _] => {
                let c = slice[slice.len() - 1];
                let (Some(r), Some(c)) = (longhand(RowGap, r), longhand(ColumnGap, c)) else { return false };
                emit(RowGap, r);
                emit(ColumnGap, c);
                true
            }
            _ => false,
        },
        // `border-spacing: h v`. With one value, both are the same.
        "border-spacing" => match *slice {
            [h] | [h, _] => {
                let v = slice[slice.len() - 1];
                let (Some(h), Some(v)) = (longhand(BorderSpacingH, h), longhand(BorderSpacingV, v)) else { return false };
                emit(BorderSpacingH, h);
                emit(BorderSpacingV, v);
                true
            }
            _ => false,
        },
        // `first baseline`, `last baseline`, `safe center`: two words for one value.
        "align-items" | "align-self" | "align-content" | "justify-content" | "justify-items" | "justify-self" if slice.len() == 2 => {
            let Some(property) = Property::from_name(name) else { return false };
            let value = match *slice {
                [Part::Keyword(Keyword::First), Part::Keyword(Keyword::Baseline)] => Part::Keyword(Keyword::Baseline),
                [Part::Keyword(Keyword::Last), Part::Keyword(Keyword::Baseline)] => Part::Keyword(Keyword::LastBaseline),
                [Part::Keyword(Keyword::Safe | Keyword::Unsafe), p @ Part::Keyword(Keyword::Center | Keyword::Start | Keyword::End | Keyword::FlexStart | Keyword::FlexEnd | Keyword::SelfStart | Keyword::SelfEnd | Keyword::Left | Keyword::Right)] => p,
                _ => return false,
            };
            longhand(property, value).map(|v| emit(property, v)).is_some()
        }
        "place-items" | "place-self" | "place-content" => {
            let list = crate::grid::longhands(name).unwrap();
            let (first, second) = match *slice {
                [a] => (a, a),
                [a, b] => (a, b),
                _ => return false,
            };
            let (Some(a), Some(b)) = (longhand(list[0], first), longhand(list[1], second)) else { return false };
            emit(list[0], a);
            emit(list[1], b);
            true
        }
        "padding" => sides(slice, [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft], emit),
        "border-width" => sides(slice, [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth], emit),
        "border-style" => sides(slice, [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle], emit),
        "border-color" => sides(slice, [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor], emit),
        "border" => border(slice, &[(BorderTopWidth, BorderTopStyle, BorderTopColor), (BorderRightWidth, BorderRightStyle, BorderRightColor), (BorderBottomWidth, BorderBottomStyle, BorderBottomColor), (BorderLeftWidth, BorderLeftStyle, BorderLeftColor)], emit),
        "border-top" => border(slice, &[(BorderTopWidth, BorderTopStyle, BorderTopColor)], emit),
        "border-right" => border(slice, &[(BorderRightWidth, BorderRightStyle, BorderRightColor)], emit),
        "border-bottom" => border(slice, &[(BorderBottomWidth, BorderBottomStyle, BorderBottomColor)], emit),
        "border-left" => border(slice, &[(BorderLeftWidth, BorderLeftStyle, BorderLeftColor)], emit),
        "border-inline-start" => {
            mirror.set(1);
            border(slice, &[(BorderLeftWidth, BorderLeftStyle, BorderLeftColor)], emit)
        }
        "border-inline-end" => {
            mirror.set(1);
            border(slice, &[(BorderRightWidth, BorderRightStyle, BorderRightColor)], emit)
        }
        "border-block-start" => {
            mirror.set(2);
            border(slice, &[(BorderTopWidth, BorderTopStyle, BorderTopColor)], emit)
        }
        "border-block-end" => {
            mirror.set(2);
            border(slice, &[(BorderBottomWidth, BorderBottomStyle, BorderBottomColor)], emit)
        }
        "border-inline" => {
            mirror.set(1);
            border(slice, &[(BorderLeftWidth, BorderLeftStyle, BorderLeftColor), (BorderRightWidth, BorderRightStyle, BorderRightColor)], emit)
        }
        "border-block" => {
            mirror.set(2);
            border(slice, &[(BorderTopWidth, BorderTopStyle, BorderTopColor), (BorderBottomWidth, BorderBottomStyle, BorderBottomColor)], emit)
        }
        // With a `/` the corners are ellipses: `rare::common`.
        "border-radius" => {
            sides(slice, [BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius], emit)
        }
        // `auto`, `<w> / <h>` or both words. The value is `auto` or the ratio as a number. A ratio with a 0 is `auto` (CSS Sizing 4).
        // With both words the number is negative: the ratio is then of the content box, whatever `box-sizing` says.
        "aspect-ratio" => {
            let ratio = match *slice {
                [Part::Keyword(Keyword::Auto), ref rest @ ..] | [ref rest @ .., Part::Keyword(Keyword::Auto)] if !rest.is_empty() => rest,
                ref all => all,
            };
            let value = match *ratio {
                [Part::Keyword(Keyword::Auto)] => 0.0,
                [Part::Number { value: w, .. }] if w >= 0.0 => w,
                [Part::Number { value: w, .. }, Part::Slash, Part::Number { value: h, .. }] if w >= 0.0 && h >= 0.0 => if h == 0.0 { 0.0 } else { w / h },
                _ => return false,
            };
            let value = if ratio.len() < slice.len() { -value } else { value };
            emit(AspectRatio, if value != 0.0 && value.is_finite() { Value::Number(value) } else { Value::Keyword(Keyword::Auto) });
            true
        }
        "font" => font(slice, value, emit),
        "font-family" => is_family(slice) && family(value, 0).map(|v| emit(FontFamily, v)).is_some(),
        "list-style" => match slice {
            [one] => longhand(ListStyleType, *one).map(|v| {
                emit(ListStyleType, v);
                emit(ListStyleImage, Value::Initial);
                emit(ListStylePosition, Value::Initial);
            }).is_some(),
            _ => false,
        },
        // With a style, a color or a second line: `rare::common`.
        "text-decoration" => match slice {
            [one] => longhand(TextDecoration, *one).map(|v| emit(TextDecoration, v)).is_some(),
            _ => false,
        },
        // `overflow: x y`. With one value, both are the same.
        "overflow" => match *slice {
            [x] | [x, _] => {
                let y = slice[slice.len() - 1];
                let (Some(x), Some(y)) = (longhand(OverflowX, x), longhand(OverflowY, y)) else { return false };
                emit(OverflowX, x);
                emit(OverflowY, y);
                true
            }
            _ => false,
        },
        _ => {
            // A physical name goes first: it pays nothing for the table of logical names.
            if let Some(property) = Property::from_core_name(name) {
                let [one] = slice else { return false };
                return longhand(property, *one).map(|v| emit(property, v)).is_some();
            }
            // The picture names are not core properties: they are looked up after this miss, in a cold function.
            if let Some(ok) = picture_expand(name, parts, emit) {
                return ok;
            }
            let Some(list) = logical(name) else { return false };
            mirror.set(mirrors(name));
            match (list, slice) {
                (&[p], &[one]) => longhand(p, one).map(|v| emit(p, v)).is_some(),
                // `margin-inline: a b`: the start and the end. One value is for both.
                (&[a, b], &[x] | &[x, _]) => {
                    let y = slice[slice.len() - 1];
                    let (Some(x), Some(y)) = (longhand(a, x), longhand(b, y)) else { return false };
                    emit(a, x);
                    emit(b, y);
                    true
                }
                _ => false,
            }
        }
    }
}

/// The physical longhands of a logical name, for a horizontal writing mode and `ltr`: the inline axis is left to right, the block axis top to bottom.
/// `None` if `name` is not a logical property. The cascade swaps left and right in an `rtl` element (`mirrors`). Other writing modes are not built.
fn logical(name: &str) -> Option<&'static [Property]> {
    use Property::*;
    Some(match name {
        "margin-inline" => &[MarginLeft, MarginRight],
        "margin-inline-start" => &[MarginLeft],
        "margin-inline-end" => &[MarginRight],
        "margin-block" => &[MarginTop, MarginBottom],
        "margin-block-start" => &[MarginTop],
        "margin-block-end" => &[MarginBottom],
        "padding-inline" => &[PaddingLeft, PaddingRight],
        "padding-inline-start" => &[PaddingLeft],
        "padding-inline-end" => &[PaddingRight],
        "padding-block" => &[PaddingTop, PaddingBottom],
        "padding-block-start" => &[PaddingTop],
        "padding-block-end" => &[PaddingBottom],
        "inset-inline" => &[Left, Right],
        "inset-inline-start" => &[Left],
        "inset-inline-end" => &[Right],
        "inset-block" => &[Top, Bottom],
        "inset-block-start" => &[Top],
        "inset-block-end" => &[Bottom],
        "border-inline-width" => &[BorderLeftWidth, BorderRightWidth],
        "border-inline-start-width" => &[BorderLeftWidth],
        "border-inline-end-width" => &[BorderRightWidth],
        "border-block-width" => &[BorderTopWidth, BorderBottomWidth],
        "border-block-start-width" => &[BorderTopWidth],
        "border-block-end-width" => &[BorderBottomWidth],
        "border-inline-style" => &[BorderLeftStyle, BorderRightStyle],
        "border-inline-start-style" => &[BorderLeftStyle],
        "border-inline-end-style" => &[BorderRightStyle],
        "border-block-style" => &[BorderTopStyle, BorderBottomStyle],
        "border-block-start-style" => &[BorderTopStyle],
        "border-block-end-style" => &[BorderBottomStyle],
        "border-inline-color" => &[BorderLeftColor, BorderRightColor],
        "border-inline-start-color" => &[BorderLeftColor],
        "border-inline-end-color" => &[BorderRightColor],
        "border-block-color" => &[BorderTopColor, BorderBottomColor],
        "border-block-start-color" => &[BorderTopColor],
        "border-block-end-color" => &[BorderBottomColor],
        "border-inline" => &[BorderLeftWidth, BorderRightWidth, BorderLeftStyle, BorderRightStyle, BorderLeftColor, BorderRightColor],
        "border-inline-start" => &[BorderLeftWidth, BorderLeftStyle, BorderLeftColor],
        "border-inline-end" => &[BorderRightWidth, BorderRightStyle, BorderRightColor],
        "border-block" => &[BorderTopWidth, BorderBottomWidth, BorderTopStyle, BorderBottomStyle, BorderTopColor, BorderBottomColor],
        "border-block-start" => &[BorderTopWidth, BorderTopStyle, BorderTopColor],
        "border-block-end" => &[BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
        "border-start-start-radius" => &[BorderTopLeftRadius],
        "border-start-end-radius" => &[BorderTopRightRadius],
        "border-end-start-radius" => &[BorderBottomLeftRadius],
        "border-end-end-radius" => &[BorderBottomRightRadius],
        "inline-size" => &[Width],
        "block-size" => &[Height],
        "min-inline-size" => &[MinWidth],
        "max-inline-size" => &[MaxWidth],
        "min-block-size" => &[MinHeight],
        "max-block-size" => &[MaxHeight],
        _ => return None,
    })
}

/// `expand` for the picture properties and the shorthands of `background` and `mask`. `None` for any other name. Only a name that is not a
/// core property comes here (`expand`), so a declaration of the other properties pays for none of this. A value with a comma is a list of
/// layers: `rare::layers` reads it.
#[cold]
#[inline(never)]
fn picture_expand(name: &str, parts: &Parts, emit: &mut dyn FnMut(Property, Value)) -> Option<bool> {
    use Property::*;
    if !matches!(name.as_bytes().first(), Some(b'b' | b'i' | b'm' | b's' | b't' | b'-')) {
        return None;
    }
    // More than one layer: `rare::layers`.
    if parts.layer < parts.len {
        return Some(false);
    }
    let slice = parts.as_slice();
    Some(match name {
        "background" => layer_shorthand(slice, &BACKGROUND, emit),
        "mask" => layer_shorthand(slice, &MASK, emit),
        "background-size" => size(slice, [BackgroundSizeX, BackgroundSizeY], emit),
        "mask-size" => size(slice, [MaskSizeX, MaskSizeY], emit),
        "background-position" => position(slice, [BackgroundPositionX, BackgroundPositionY], emit),
        "mask-position" => position(slice, [MaskPositionX, MaskPositionY], emit),
        "background-repeat" => repeat(slice, BackgroundRepeat, emit),
        "mask-repeat" => repeat(slice, MaskRepeat, emit),
        "background-image" | "mask-image" | "background-position-x" | "background-position-y" | "mask-position-x" | "mask-position-y" | "backdrop-filter" | "scrollbar-width" | "text-overflow" | "-webkit-line-clamp" | "box-shadow" | "isolation" | "stroke-dasharray" | "stroke-dashoffset" => {
            let ([one], Some(p)) = (slice, Property::from_name(name)) else { return Some(false) };
            return Some(longhand(p, *one).map(|v| emit(p, v)).is_some());
        }
        _ => return None,
    })
}

/// `Declared::mirror` of a name. The sizes and the block axis are the same in an `rtl` element, so they are 2.
pub(crate) fn mirrors(name: &str) -> u8 {
    // Each declaration with a shorthand or a logical name asks this, so it is one walk over the dashes and no text search.
    let b = name.as_bytes();
    if b.starts_with(b"inline-size") || b.starts_with(b"block-size") {
        return 2;
    }
    for (i, _) in b.iter().enumerate().filter(|e| *e.1 == b'-') {
        match b.get(i + 1) {
            Some(b'i') if b[i..].starts_with(b"-inline") => return if b.ends_with(b"-size") { 2 } else { 1 },
            Some(b'b') if b[i..].starts_with(b"-block") => return 2,
            Some(b's' | b'e') if i == 6 && (b.starts_with(b"border-start-") || b.starts_with(b"border-end-")) => return 1,
            _ => {}
        }
    }
    0
}

/// The property on the other side: left for right, `border-top-left-radius` for `border-top-right-radius`. The others stay.
pub fn mirror(p: Property) -> Property {
    use Property::*;
    match p {
        MarginLeft => MarginRight,
        MarginRight => MarginLeft,
        PaddingLeft => PaddingRight,
        PaddingRight => PaddingLeft,
        Left => Right,
        Right => Left,
        BorderLeftWidth => BorderRightWidth,
        BorderRightWidth => BorderLeftWidth,
        BorderLeftStyle => BorderRightStyle,
        BorderRightStyle => BorderLeftStyle,
        BorderLeftColor => BorderRightColor,
        BorderRightColor => BorderLeftColor,
        BorderTopLeftRadius => BorderTopRightRadius,
        BorderTopRightRadius => BorderTopLeftRadius,
        BorderBottomLeftRadius => BorderBottomRightRadius,
        BorderBottomRightRadius => BorderBottomLeftRadius,
        ScrollMarginLeft => ScrollMarginRight,
        ScrollMarginRight => ScrollMarginLeft,
        ScrollPaddingLeft => ScrollPaddingRight,
        ScrollPaddingRight => ScrollPaddingLeft,
        other => other,
    }
}

/// The shorthands that `parse_declaration` splits into longhands: every name for which `shorthand_longhands` answers.
pub const SHORTHANDS: &[&str] = &[
    "margin", "padding", "inset", "flex", "flex-flow", "gap", "border-spacing", "border-width", "border-style", "border-color",
    "border", "border-top", "border-right", "border-bottom", "border-left", "background", "font", "list-style", "text-decoration",
    "overflow", "border-radius", "grid-row", "grid-column", "grid-area", "grid-template", "place-items", "place-self", "place-content", "transition", "animation", "background-size", "background-position", "mask", "mask-size", "mask-position",
    // The shorthands of `rare.rs`.
    "outline", "column-rule", "columns", "text-emphasis", "-webkit-text-stroke", "border-image", "container", "contain-intrinsic-size", "offset", "font-variant", "font-synthesis",
    "marker", "text-wrap", "scroll-margin", "scroll-margin-block", "scroll-margin-inline", "scroll-padding", "scroll-padding-block", "scroll-padding-inline", "overscroll-behavior", "grid", "all",
];

/// The longhands of a shorthand, for `inherit` and the like. `None` if `name` is not a shorthand. `transform` and `translate` are one property for
/// the object model, and two for the cascade.
pub fn all_longhands(name: &str) -> Option<&'static [Property]> {
    use Property::*;
    Some(match name {
        "transform" => &[TranslateX, TranslateY],
        _ => return shorthand_longhands(name),
    })
}

pub fn shorthand_longhands(name: &str) -> Option<&'static [Property]> {
    core_shorthand(name).or_else(|| crate::grid::longhands(name)).or_else(|| crate::motion::longhands(name)).or_else(|| crate::rare::longhands(name))
}

/// The shorthands of `shorthand_longhands` that this file reads.
fn core_shorthand(name: &str) -> Option<&'static [Property]> {
    use Property::*;
    let list: &'static [Property] = match name {
        "margin" => &[MarginTop, MarginRight, MarginBottom, MarginLeft],
        "padding" => &[PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
        "inset" => &[Top, Right, Bottom, Left],
        "flex" => &[FlexGrow, FlexShrink, FlexBasis],
        "flex-flow" => &[FlexDirection, FlexWrap],
        "gap" => &[RowGap, ColumnGap],
        "border-spacing" => &[BorderSpacingH, BorderSpacingV],
        "border-width" => &[BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth],
        "border-style" => &[BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle],
        "border-color" => &[BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor],
        "border" => &[
            BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth, BorderTopStyle, BorderRightStyle,
            BorderBottomStyle, BorderLeftStyle, BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor,
        ],
        "border-top" => &[BorderTopWidth, BorderTopStyle, BorderTopColor],
        "border-right" => &[BorderRightWidth, BorderRightStyle, BorderRightColor],
        "border-bottom" => &[BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
        "border-left" => &[BorderLeftWidth, BorderLeftStyle, BorderLeftColor],
        "font" => &[FontStyle, FontWeight, FontSize, LineHeight, FontFamily],
        "background" => &[BackgroundColor, BackgroundImage, BackgroundSizeX, BackgroundSizeY, BackgroundPositionX, BackgroundPositionY, BackgroundRepeat, BackgroundOrigin, BackgroundClip, BackgroundAttachment],
        "mask" => &[MaskImage, MaskSizeX, MaskSizeY, MaskPositionX, MaskPositionY, MaskRepeat, MaskOrigin, MaskClip, MaskMode, MaskComposite],
        "background-size" => &[BackgroundSizeX, BackgroundSizeY],
        "mask-size" => &[MaskSizeX, MaskSizeY],
        "background-position" => &[BackgroundPositionX, BackgroundPositionY],
        "mask-position" => &[MaskPositionX, MaskPositionY],
        "text-decoration" => &[TextDecoration, TextDecorationStyle, TextDecorationColor, TextDecorationThickness],
        "list-style" => &[ListStyleType, ListStyleImage, ListStylePosition],
        "overflow" => &[OverflowX, OverflowY],
        "border-radius" => &[BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius],
        _ => return None,
    };
    Some(list)
}

/// `margin: a`, `a b`, `a b c`, `a b c d`: the four sides, in the order top, right, bottom, left.
fn sides(slice: &[Part], props: [Property; 4], emit: &mut dyn FnMut(Property, Value)) -> bool {
    let (t, r, b, l) = match *slice {
        [a] => (a, a, a, a),
        [a, b] => (a, b, a, b),
        [a, b, c] => (a, b, c, b),
        [a, b, c, d] => (a, b, c, d),
        _ => return false,
    };
    // Each side has its own property, and the same rules. So the shorthand is good only if each part is good for it.
    // The width, style and color shorthands use the same longhand rules as the longhands.
    let values = [t, r, b, l].map(|part| longhand(props[0], part));
    // The first property is enough to check the part, because the four of a shorthand take the same kind of value.
    if values.iter().any(Option::is_none) {
        return false;
    }
    for (property, value) in props.into_iter().zip(values) {
        emit(property, value.unwrap());
    }
    true
}

/// `border: 1px solid red`: a width, a style and a color, in any order, each at most once. The ones that are missing get the starting values.
fn border(slice: &[Part], which: &[(Property, Property, Property)], emit: &mut dyn FnMut(Property, Value)) -> bool {
    use Property::{BorderTopColor, BorderTopStyle, BorderTopWidth};
    let (mut width, mut style, mut color) = (Option::None, Option::None, Option::None);
    if slice.len() > 3 {
        return false;
    }
    for &part in slice {
        // The first side is enough to find the kind of a part. The kinds are the same for the four sides.
        if let Some(v) = longhand(BorderTopWidth, part) {
            if width.replace(v).is_some() {
                return false;
            }
        } else if let Some(v) = longhand(BorderTopStyle, part) {
            if style.replace(v).is_some() {
                return false;
            }
        } else if let Some(v) = longhand(BorderTopColor, part) {
            if color.replace(v).is_some() {
                return false;
            }
        } else {
            return false;
        }
    }
    for &(w, s, c) in which {
        emit(w, width.unwrap_or(Value::Length(Length::Px(3.0))));
        // `medium` is 3px.
        emit(s, style.unwrap_or(Value::Keyword(Keyword::None)));
        emit(c, color.unwrap_or(Value::Keyword(Keyword::CurrentColor)));
    }
    true
}

/// The longhands of a shorthand with layers: `background` and `mask`.
struct Layer {
    image: Property,
    size: [Property; 2],
    position: [Property; 2],
    repeat: Property,
    /// `background` has a color, and `mask` does not.
    color: Option<Property>,
    /// The other longhands: the fast path gives them their starting value.
    reset: &'static [Property],
}

const BACKGROUND: Layer = Layer {
    image: Property::BackgroundImage,
    size: [Property::BackgroundSizeX, Property::BackgroundSizeY],
    position: [Property::BackgroundPositionX, Property::BackgroundPositionY],
    repeat: Property::BackgroundRepeat,
    color: Some(Property::BackgroundColor),
    reset: &[Property::BackgroundOrigin, Property::BackgroundClip, Property::BackgroundAttachment],
};

const MASK: Layer = Layer {
    image: Property::MaskImage,
    size: [Property::MaskSizeX, Property::MaskSizeY],
    position: [Property::MaskPositionX, Property::MaskPositionY],
    repeat: Property::MaskRepeat,
    color: None,
    reset: &[Property::MaskOrigin, Property::MaskClip, Property::MaskMode, Property::MaskComposite],
};

/// The image of a layer: a `url()` is its number, a gradient is its list, `none` and an image that we do not draw are `none`.
fn image(part: Part) -> Option<Value> {
    match part {
        Part::Keyword(Keyword::None) | Part::Url(0) => Some(Value::Keyword(Keyword::None)),
        Part::Gradient(Some(i)) => Some(Value::Grid(i)),
        Part::Url(id) => Some(Value::Number(id as f32)),
        _ => Option::None,
    }
}

/// A length or percent that is not negative (`0` is a length).
fn non_negative(part: Part) -> Option<Length> {
    match part {
        Part::Length(Length::Px(v) | Length::Em(v) | Length::Rem(v) | Length::Vw(v) | Length::Vh(v) | Length::Vmin(v) | Length::Vmax(v) | Length::Cqw(v) | Length::Cqh(v) | Length::Cqmin(v) | Length::Cqmax(v) | Length::Ex(v) | Length::Ch(v) | Length::Lh(v)) if v < 0.0 => Option::None,
        Part::Length(l) => Some(l),
        Part::Percent(p) if p >= 0.0 => Some(Length::Percent(p)),
        Part::Number { value: 0.0, .. } => Some(Length::Px(0.0)),
        _ => Option::None,
    }
}

/// `auto`, `cover`, `contain`, or one or two lengths. The values are the width and the height: `cover` and `contain` are in the width.
fn size_values(slice: &[Part]) -> Option<[Value; 2]> {
    let one = |p: Part| match p {
        Part::Keyword(Keyword::Auto) => Some(Value::Keyword(Keyword::Auto)),
        p => non_negative(p).map(Value::Length),
    };
    let auto = Value::Keyword(Keyword::Auto);
    match *slice {
        [Part::Keyword(k @ (Keyword::Cover | Keyword::Contain))] => Some([Value::Keyword(k), auto]),
        [x] => Some([one(x)?, auto]),
        [x, y] => Some([one(x)?, one(y)?]),
        _ => Option::None,
    }
}

fn size(slice: &[Part], to: [Property; 2], emit: &mut dyn FnMut(Property, Value)) -> bool {
    let Some([x, y]) = size_values(slice) else { return false };
    emit(to[0], x);
    emit(to[1], y);
    true
}

/// A position as a percent or a length: `left` is 0%, `center` is 50%, `right` is 100%. Edge offsets (`right 10px`) are not read.
/// Gives the value, and which side it can be: 1 horizontal only, 2 vertical only, 3 either.
fn place(part: Part) -> Option<(Value, u8)> {
    let pct = |p| Value::Length(Length::Percent(p));
    match part {
        Part::Keyword(Keyword::Left) => Some((pct(0.0), 1)),
        Part::Keyword(Keyword::Right) => Some((pct(100.0), 1)),
        Part::Keyword(Keyword::Top) => Some((pct(0.0), 2)),
        Part::Keyword(Keyword::Bottom) => Some((pct(100.0), 2)),
        Part::Keyword(Keyword::Center) => Some((pct(50.0), 3)),
        Part::Length(l) => Some((Value::Length(l), 3)),
        Part::Percent(p) => Some((pct(p), 3)),
        Part::Number { value: 0.0, .. } => Some((Value::Length(Length::Px(0.0)), 3)),
        _ => Option::None,
    }
}

/// One or two places, in any order when they are words (`top left`, `center right`): the horizontal and the vertical one.
fn position_values(slice: &[Part]) -> Option<[Value; 2]> {
    let half = Value::Length(Length::Percent(50.0));
    match *slice {
        [a] => match place(a)? {
            (v, 2) => Some([half, v]),
            (v, _) => Some([v, half]),
        },
        [a, b] => {
            let ((x, xs), (y, ys)) = (place(a)?, place(b)?);
            match (xs, ys) {
                (1 | 3, 2 | 3) => Some([x, y]),
                (2 | 3, 1 | 3) => Some([y, x]),
                _ => Option::None,
            }
        }
        _ => Option::None,
    }
}

fn position(slice: &[Part], to: [Property; 2], emit: &mut dyn FnMut(Property, Value)) -> bool {
    let Some([x, y]) = position_values(slice) else { return false };
    emit(to[0], x);
    emit(to[1], y);
    true
}

/// `repeat`, `no-repeat`, `repeat-x`, `repeat-y`, or two of `repeat` and `no-repeat`. (`space` and `round` are not read.)
fn repeat_value(slice: &[Part]) -> Option<Value> {
    use Keyword as K;
    let k = match *slice {
        [Part::Keyword(k @ (K::Repeat | K::NoRepeat | K::RepeatX | K::RepeatY))] => k,
        [Part::Keyword(x @ (K::Repeat | K::NoRepeat)), Part::Keyword(y @ (K::Repeat | K::NoRepeat))] => match (x, y) {
            (K::Repeat, K::NoRepeat) => K::RepeatX,
            (K::NoRepeat, K::Repeat) => K::RepeatY,
            (k, _) => k,
        },
        _ => return Option::None,
    };
    Some(Value::Keyword(k))
}

fn repeat(slice: &[Part], to: Property, emit: &mut dyn FnMut(Property, Value)) -> bool {
    repeat_value(slice).map(|v| emit(to, v)).is_some()
}

/// `background: ...` and `mask: ...`: an image, a position with a size after a `/`, a repeat, and for `background` a color. The words that
/// we do not use (the attachment, the boxes, the mask mode and compositing) are checked a little and ignored.
/// The check: no bad part, no word of another property (`bold`), no number with no unit (but `0`).
/// This is not the whole grammar, and so some wrong values pass. We checked 2,600 values against Chrome: see `docs/internal/progress.md`.
/// All the longhands are set, so that `background: red` takes an image, a size, a position and a repeat away.
/// `slice` is the first layer. `later` is what follows it (`, ...`): the color of `background` is the one of the last layer.
fn layer_shorthand(slice: &[Part], l: &Layer, emit: &mut dyn FnMut(Property, Value)) -> bool {
    use Keyword as K;
    let mut color = l.color.map(|_| Value::Color(Color::TRANSPARENT));
    let (mut img, mut rep, mut rep_len) = (Value::Keyword(K::None), [Part::Other; 2], 0);
    let (mut at, mut at_len, mut by, mut by_len, mut slash) = ([Part::Other; 4], 0, [Part::Other; 2], 0, false);
    for &part in slice {
        match part {
            Part::Color(c) if color.is_some() => color = Some(Value::Color(c)),
            Part::ColorExpr(i) if color.is_some() => color = Some(Value::ColorExpr(i)),
            Part::Keyword(K::CurrentColor) if color.is_some() => color = Some(Value::Keyword(K::CurrentColor)),
            Part::Keyword(K::None) | Part::Gradient(Some(_)) | Part::Url(_) => img = image(part).unwrap_or(img),
            Part::Keyword(K::Repeat | K::NoRepeat | K::RepeatX | K::RepeatY) => {
                if rep_len == 2 {
                    return false;
                }
                rep[rep_len] = part;
                rep_len += 1;
            }
            Part::Slash if !slash && at_len > 0 => slash = true,
            Part::Keyword(K::Auto | K::Cover | K::Contain) | Part::Length(_) | Part::Percent(_) | Part::Number { value: 0.0, .. } if slash => {
                if by_len == 2 {
                    return false;
                }
                by[by_len] = part;
                by_len += 1;
            }
            Part::Keyword(K::Center | K::Left | K::Right | K::Top | K::Bottom) | Part::Length(_) | Part::Percent(_) | Part::Number { value: 0.0, .. } if !slash => {
                if at_len == 4 {
                    return false;
                }
                at[at_len] = part;
                at_len += 1;
            }
            _ => return false,
        }
    }
    let (pos, sz) = (position_values(&at[..at_len]), size_values(&by[..by_len]));
    if (at_len > 0 && pos.is_none()) || (by_len > 0 && sz.is_none()) || (slash && by_len == 0) || (rep_len > 0 && repeat_value(&rep[..rep_len]).is_none()) {
        return false;
    }
    if let (Some(p), Some(c)) = (l.color, color) {
        emit(p, c);
    }
    emit(l.image, img);
    {
        let [px, py] = pos.unwrap_or([Value::Length(Length::Percent(0.0)); 2]);
        let [sx, sy] = sz.unwrap_or([Value::Keyword(K::Auto); 2]);
        emit(l.position[0], px);
        emit(l.position[1], py);
        emit(l.size[0], sx);
        emit(l.size[1], sy);
        emit(l.repeat, repeat_value(&rep[..rep_len]).unwrap_or(Value::Keyword(K::Repeat)));
        l.reset.iter().for_each(|&p| emit(p, Value::Initial));
    }
    true
}

/// `flex: none | auto | <grow> [<shrink>] || <basis>`. A number alone sets the basis to 0, not `auto` (CSS Flexbox 1, 7.1).
fn flex(slice: &[Part], emit: &mut dyn FnMut(Property, Value)) -> bool {
    use Keyword as K;
    use Property::{FlexBasis, FlexGrow, FlexShrink};
    let n = Value::Number;
    let (grow, shrink, basis) = match *slice {
        [Part::Keyword(K::None)] => (n(0.0), n(0.0), Value::Keyword(K::Auto)),
        [Part::Keyword(K::Auto)] => (n(1.0), n(1.0), Value::Keyword(K::Auto)),
        _ => {
            let (mut numbers, mut basis) = (Vec::new(), Option::None);
            let mut last_number = false;
            for &part in slice {
                match part {
                    // The two numbers go together: `flex: 1 10px 2` is not valid. A 0 is a number here, unless both
                    // numbers are there already: then it is the basis.
                    Part::Number { value, .. } if value >= 0.0 && numbers.len() < 2 && (numbers.is_empty() || last_number) => {
                        numbers.push(value);
                        last_number = true;
                        continue;
                    }
                    _ if basis.is_none() => {
                        let Some(v) = longhand(FlexBasis, part) else { return false };
                        basis = Some(v);
                    }
                    _ => return false,
                }
                last_number = false;
            }
            if numbers.is_empty() && basis.is_none() {
                return false;
            }
            let grow = numbers.first().copied().unwrap_or(1.0);
            let shrink = numbers.get(1).copied().unwrap_or(1.0);
            (n(grow), n(shrink), basis.unwrap_or(Value::Length(Length::Percent(0.0))))
        }
    };
    emit(FlexGrow, grow);
    emit(FlexShrink, shrink);
    emit(FlexBasis, basis);
    true
}

/// Is a list of parts a font family list: words, strings and commas, and no numbers? (A list that is too long is cut at 8 parts, and that is fine.)
fn is_family(parts: &[Part]) -> bool {
    !parts.is_empty() && parts.iter().all(|p| matches!(p, Part::Keyword(_) | Part::Color(_) | Part::ColorExpr(_) | Part::Other))
}

/// The value of a `font-family` list, after the first `skip` parts of `value`: see `families`. `None` when the list is not good. A part is one token, or one block.
fn family(value: &str, skip: usize) -> Option<Value> {
    let mut tokens = tokenize(value);
    for _ in 0..skip {
        while let Some(token) = tokens.next() {
            match token {
                Token::Whitespace => continue,
                Token::Function(_) | Token::OpenParen | Token::OpenSquare | Token::OpenCurly => skip_block(&mut tokens),
                _ => {}
            }
            break;
        }
    }
    crate::families::parse(tokens)
}

/// `font: [style] [weight] size[/line-height] family`. The family is the last part: see `family`.
fn font(slice: &[Part], value: &str, emit: &mut dyn FnMut(Property, Value)) -> bool {
    use Property::*;
    let mut style = Value::Keyword(Keyword::Normal);
    let mut weight = Value::Number(400.0);
    let (mut style_seen, mut weight_seen, mut i) = (false, false, 0);
    // Up to 3 words before the size: `normal` (which means the starting value), a style, a weight. Each one at most once.
    while i < slice.len() && i < 3 {
        match slice[i] {
            Part::Keyword(Keyword::Normal) => {}
            part @ Part::Keyword(Keyword::Italic | Keyword::Oblique) => {
                if std::mem::replace(&mut style_seen, true) {
                    return false;
                }
                style = longhand(FontStyle, part).unwrap();
            }
            part => match longhand(FontWeight, part) {
                Some(w) => {
                    if std::mem::replace(&mut weight_seen, true) {
                        return false;
                    }
                    weight = w;
                }
                None => break,
            },
        }
        i += 1;
    }
    let Some(&size_part) = slice.get(i) else { return false };
    let Some(size) = longhand(FontSize, size_part) else { return false };
    i += 1;
    let mut line_height = Value::Keyword(Keyword::Normal);
    if slice.get(i) == Some(&Part::Slash) {
        let Some(&lh) = slice.get(i + 1) else { return false };
        let Some(v) = longhand(LineHeight, lh) else { return false };
        line_height = v;
        i += 2;
    }
    if !is_family(&slice[i.min(slice.len())..]) {
        return false;
    }
    let Some(family) = family(value, i) else { return false };
    emit(FontStyle, style);
    emit(FontWeight, weight);
    emit(FontSize, size);
    emit(LineHeight, line_height);
    emit(FontFamily, family);
    true
}

/// The value of one longhand property from one part. `None` if the part is not good for the property.
fn longhand(property: Property, part: Part) -> Option<Value> {
    use Keyword as K;
    use Property::*;
    // A number that is 0 is a length. Another number with no unit is not.
    let length = |part: Part| match part {
        Part::Length(l) => Some(l),
        Part::Number { value: 0.0, .. } => Some(Length::Px(0.0)),
        Part::Percent(p) => Some(Length::Percent(p)),
        _ => Option::None,
    };
    // A length that is not negative.
    let positive = |part: Part| {
        length(part).filter(|l| match *l {
            Length::Px(v) | Length::Em(v) | Length::Rem(v) | Length::Percent(v) | Length::Vw(v) | Length::Vh(v) | Length::Vmin(v) | Length::Vmax(v) | Length::Cqw(v) | Length::Cqh(v) | Length::Cqmin(v) | Length::Cqmax(v) | Length::Ex(v) | Length::Ch(v) | Length::Lh(v) => v >= 0.0,
            Length::Calc(_) => true,
        })
    };
    let one_of = |part: Part, list: &[Keyword]| match part {
        Part::Keyword(k) if list.contains(&k) => Some(Value::Keyword(k)),
        _ => Option::None,
    };
    let border_styles = [K::None, K::Hidden, K::Solid, K::Dashed, K::Dotted, K::Double, K::Groove, K::Ridge, K::Inset, K::Outset];
    match property {
        // `-webkit-box` lays out as `block` (a gap: its flex-like children are not laid out as a box).
        Display if part == Part::Keyword(K::WebkitBox) => Some(Value::Keyword(K::Block)),
        Display => one_of(part, &[
            K::None, K::Block, K::Inline, K::InlineBlock, K::ListItem, K::Table, K::TableRow, K::TableCell, K::TableRowGroup,
            K::TableHeaderGroup, K::TableFooterGroup, K::TableColumn, K::TableColumnGroup, K::TableCaption, K::Flex, K::InlineFlex,
            K::Grid, K::InlineGrid, K::FlowRoot, K::InlineTable, K::Contents,
        ]),
        Float => one_of(part, &[K::None, K::Left, K::Right, K::InlineStart, K::InlineEnd]),
        Clear => one_of(part, &[K::None, K::Left, K::Right, K::Both]),
        Visibility => one_of(part, &[K::Visible, K::Hidden, K::Collapse]),
        Direction => one_of(part, &[K::Ltr, K::Rtl]),
        WhiteSpace => one_of(part, &[K::Normal, K::Nowrap, K::Pre, K::PreWrap, K::PreLine, K::BreakSpaces]),
        OverflowWrap => one_of(part, &[K::Normal, K::Anywhere, K::BreakWord]),
        WordBreak => one_of(part, &[K::Normal, K::BreakAll]),
        TextAlign => one_of(part, &[K::Left, K::Right, K::Center, K::Justify, K::Start, K::End, K::WebkitLeft, K::WebkitRight, K::WebkitCenter]),
        TextDecoration => one_of(part, &[K::None, K::Underline, K::Overline, K::LineThrough]),
        TextTransform => one_of(part, &[K::None, K::Uppercase, K::Lowercase, K::Capitalize]),
        ListStyleType => one_of(part, &[K::None, K::Disc, K::Circle, K::Square, K::Decimal]),
        BoxSizing => one_of(part, &[K::ContentBox, K::BorderBox]),
        FontStyle => one_of(part, &[K::Normal, K::Italic, K::Oblique]),
        FlexDirection => one_of(part, &[K::Row, K::RowReverse, K::Column, K::ColumnReverse]),
        FlexWrap => one_of(part, &[K::Nowrap, K::Wrap, K::WrapReverse]),
        FlexGrow | FlexShrink => match part {
            Part::Number { value, .. } if value >= 0.0 => Some(Value::Number(value)),
            _ => Option::None,
        },
        FlexBasis => match part {
            Part::Keyword(k @ (K::Auto | K::Content)) => Some(Value::Keyword(k)),
            _ => positive(part).map(Value::Length),
        },
        Order => match part {
            Part::Number { value, int: true } => Some(Value::Number(value)),
            _ => Option::None,
        },
        JustifyContent => one_of(part, &[K::Normal, K::FlexStart, K::FlexEnd, K::Center, K::SpaceBetween, K::SpaceAround, K::SpaceEvenly, K::Start, K::End, K::Left, K::Right, K::Stretch]),
        AlignContent => one_of(part, &[K::Normal, K::FlexStart, K::FlexEnd, K::Center, K::SpaceBetween, K::SpaceAround, K::SpaceEvenly, K::Start, K::End, K::Stretch, K::Baseline, K::LastBaseline]),
        AlignItems => one_of(part, &[K::Normal, K::Stretch, K::FlexStart, K::FlexEnd, K::Center, K::Baseline, K::LastBaseline, K::Start, K::End, K::SelfStart, K::SelfEnd]),
        AlignSelf => one_of(part, &[K::Auto, K::Normal, K::Stretch, K::FlexStart, K::FlexEnd, K::Center, K::Baseline, K::LastBaseline, K::Start, K::End, K::SelfStart, K::SelfEnd]),
        JustifyItems => one_of(part, &[K::Normal, K::Stretch, K::FlexStart, K::FlexEnd, K::Center, K::Baseline, K::LastBaseline, K::Start, K::End, K::SelfStart, K::SelfEnd, K::Left, K::Right]),
        JustifySelf => one_of(part, &[K::Auto, K::Normal, K::Stretch, K::FlexStart, K::FlexEnd, K::Center, K::Baseline, K::LastBaseline, K::Start, K::End, K::SelfStart, K::SelfEnd, K::Left, K::Right]),
        ObjectFit => one_of(part, &[K::Fill, K::Contain, K::Cover, K::None, K::ScaleDown]),
        // A ratio has more than one part: `expand` reads it.
        AspectRatio => Option::None,
        // `auto`, or `none` for a `rect()` with no area: `clip_declaration` reads it.
        Clip => one_of(part, &[K::Auto]),
        // The paint of an SVG shape: a color, `none` or a gradient (`url(#a)`, the number of the address).
        Fill | Stroke => match part {
            Part::Color(c) => Some(Value::Color(c)),
            Part::ColorExpr(i) => Some(Value::ColorExpr(i)),
            Part::Keyword(k @ (K::None | K::CurrentColor)) => Some(Value::Keyword(k)),
            Part::Url(id) => Some(Value::Number(id as f32)),
            _ => Option::None,
        },
        BackgroundImage => image(part),
        MaskImage => image(part),
        BackgroundSizeX | MaskSizeX => size_values(&[part]).map(|v| v[0]),
        BackgroundSizeY | MaskSizeY => match part {
            Part::Keyword(K::Auto) => Some(Value::Keyword(K::Auto)),
            _ => non_negative(part).map(Value::Length),
        },
        BackgroundPositionX | MaskPositionX => place(part).filter(|p| p.1 & 1 != 0).map(|p| p.0),
        BackgroundPositionY | MaskPositionY => place(part).filter(|p| p.1 & 2 != 0).map(|p| p.0),
        BackgroundRepeat | MaskRepeat => one_of(part, &[K::Repeat, K::NoRepeat, K::RepeatX, K::RepeatY]),
        // These are read as text (`grid.rs`), and never come here.
        GridTemplateColumns | GridTemplateRows | GridTemplateAreas | GridAutoColumns | GridAutoRows | GridAutoFlow | GridRowStart | GridRowEnd | GridColumnStart | GridColumnEnd => Option::None,
        // Read as text (`motion.rs`, `content.rs`).
        Content => Option::None,
        TransitionProperty | TransitionDuration | TransitionDelay | TransitionTimingFunction | AnimationName | AnimationDuration | AnimationDelay | AnimationIterationCount => Option::None,
        RowGap | ColumnGap => match part {
            Part::Keyword(K::Normal) => Some(Value::Keyword(K::Normal)),
            _ => positive(part).map(Value::Length),
        },
        BorderCollapse => one_of(part, &[K::Separate, K::Collapse]),
        BorderSpacingH | BorderSpacingV => match part {
            Part::Percent(_) => Option::None,
            _ => positive(part).map(Value::Length),
        },
        TableLayout => one_of(part, &[K::Auto, K::Fixed]),
        CaptionSide => one_of(part, &[K::Top, K::Bottom]),
        // A table cell reads `baseline`, `top`, `middle` and `bottom` (the others act as `baseline`). An inline box and an atomic inline read all of them (`layout/src/inline.rs`).
        VerticalAlign => match part {
            Part::Keyword(k @ (K::Baseline | K::Top | K::Middle | K::Bottom | K::Sub | K::Super | K::TextTop | K::TextBottom)) => Some(Value::Keyword(k)),
            _ => length(part).map(Value::Length),
        },
        Position => one_of(part, &[K::Static, K::Relative, K::Absolute, K::Fixed, K::Sticky]),
        ZIndex => match part {
            Part::Keyword(K::Auto) => Some(Value::Keyword(K::Auto)),
            Part::Number { value, int: true } => Some(Value::Number(value.clamp(-2_147_483_648.0, 2_147_483_647.0))),
            _ => Option::None,
        },
        // A percent is the same as the number (`50%` is 0.5). Over 1 is 1, and under 0 is 0.
        Opacity => match part {
            Part::Number { value, .. } => Some(Value::Number(value.clamp(0.0, 1.0))),
            Part::Percent(p) => Some(Value::Number((p / 100.0).clamp(0.0, 1.0))),
            _ => Option::None,
        },
        // Set by `transform_declaration`; a plain value is a length or a percent.
        TranslateX | TranslateY => length(part).map(Value::Length),
        BorderTopLeftRadius | BorderTopRightRadius | BorderBottomRightRadius | BorderBottomLeftRadius => positive(part).map(Value::Length),
        Appearance => one_of(part, &[K::None, K::Auto, K::Button, K::Checkbox, K::Radio, K::Textfield, K::Textarea, K::Menulist]),
        Cursor => one_of(part, &[K::Auto, K::Default, K::Pointer]),
        // `thin` draws as `auto` (a gap). `none`: the box still scrolls, with no bar.
        ScrollbarWidth => one_of(part, &[K::Auto, K::Thin, K::None]),
        TextOverflow => one_of(part, &[K::Clip, K::Ellipsis]),
        // `isolate` makes a stacking context (paint).
        Isolation => one_of(part, &[K::Auto, K::Isolate]),
        // Read by `origin_declaration`, never here.
        TransformOrigin => Option::None,
        // The number of lines to show: a whole number over 0, or `none`.
        LineClamp => match part {
            Part::Keyword(K::None) => Some(Value::Keyword(K::None)),
            Part::Number { value, int: true } if value >= 1.0 => Some(Value::Number(value)),
            _ => Option::None,
        },
        // A list of functions is read by `filter_declaration`.
        BackdropFilter => one_of(part, &[K::None]),
        // A list of shadows is read by `shadow_declaration`.
        BoxShadow => one_of(part, &[K::None]),
        // A list of lengths is read by `dash_declaration`.
        StrokeDasharray => one_of(part, &[K::None]),
        // A number is in user units: `px`.
        StrokeDashoffset => match part {
            Part::Number { value, .. } => Some(Value::Length(Length::Px(value))),
            Part::Length(l) if !matches!(l, Length::Percent(_)) => Some(Value::Length(l)),
            _ => Option::None,
        },
        // A list, read by `family` from the text of the value. It is no one part.
        FontFamily => Option::None,
        UserSelect => one_of(part, &[K::Auto, K::Text, K::None, K::Contain, K::All]),
        PointerEvents => one_of(part, &[K::Auto, K::None, K::Visible, K::VisiblePainted, K::VisibleFill, K::VisibleStroke, K::Painted, K::Fill, K::Stroke, K::All]),
        Top | Right | Bottom | Left => match part {
            Part::Keyword(K::Auto) => Some(Value::Keyword(K::Auto)),
            _ => length(part).map(Value::Length),
        },
        OverflowX | OverflowY => one_of(part, &[K::Visible, K::Hidden, K::Clip, K::Scroll, K::Auto]),
        TextColor | BackgroundColor | BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => match part {
            Part::Color(c) => Some(Value::Color(c)),
            Part::ColorExpr(i) => Some(Value::ColorExpr(i)),
            Part::Keyword(K::CurrentColor) => Some(Value::Keyword(K::CurrentColor)),
            _ => Option::None,
        },
        BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle => one_of(part, &border_styles),
        BorderTopWidth | BorderRightWidth | BorderBottomWidth | BorderLeftWidth => match part {
            Part::Keyword(K::Thin) => Some(Value::Length(Length::Px(1.0))),
            Part::Keyword(K::Medium) => Some(Value::Length(Length::Px(3.0))),
            Part::Keyword(K::Thick) => Some(Value::Length(Length::Px(5.0))),
            // Border widths take no percent.
            Part::Percent(_) => Option::None,
            _ => positive(part).map(Value::Length),
        },
        FontSize => match part {
            Part::Keyword(k @ (K::Larger | K::Smaller | K::XxSmall | K::XSmall | K::Small | K::Medium | K::Large | K::XLarge | K::XxLarge | K::XxxLarge)) => Some(Value::Keyword(k)),
            _ => positive(part).map(Value::Length),
        },
        FontWeight => match part {
            Part::Keyword(K::Normal) => Some(Value::Number(400.0)),
            Part::Keyword(K::Bold) => Some(Value::Number(700.0)),
            Part::Keyword(k @ (K::Bolder | K::Lighter)) => Some(Value::Keyword(k)),
            Part::Number { value, .. } if (1.0..=1000.0).contains(&value) => Some(Value::Number(value)),
            _ => Option::None,
        },
        LineHeight => match part {
            Part::Keyword(K::Normal) => Some(Value::Keyword(K::Normal)),
            Part::Number { value, .. } if value >= 0.0 => Some(Value::Number(value)),
            _ => positive(part).map(Value::Length),
        },
        // `normal` is no extra space. A length may be negative. A percent is not valid.
        LetterSpacing | WordSpacing => match part {
            Part::Keyword(K::Normal) => Some(Value::Keyword(K::Normal)),
            Part::Percent(_) => Option::None,
            _ => length(part).map(Value::Length),
        },
        // A content size of a height is its `auto` height. Only an absolute box with two fixed sides tells them apart (`block.rs`).
        Height => match part {
            Part::Keyword(k @ (K::Auto | K::MinContent | K::MaxContent | K::FitContent)) => Some(Value::Keyword(k)),
            _ => positive(part).map(Value::Length),
        },
        Width => match part {
            Part::Keyword(k @ (K::Auto | K::MinContent | K::MaxContent | K::FitContent)) => Some(Value::Keyword(k)),
            _ => positive(part).map(Value::Length),
        },
        MinWidth | MinHeight => match part {
            Part::Keyword(k @ (K::Auto | K::MinContent | K::MaxContent | K::FitContent)) => Some(Value::Keyword(k)),
            _ => positive(part).map(Value::Length),
        },
        MaxWidth | MaxHeight => match part {
            Part::Keyword(k @ (K::None | K::MinContent | K::MaxContent | K::FitContent)) => Some(Value::Keyword(k)),
            _ => positive(part).map(Value::Length),
        },
        MarginTop | MarginRight | MarginBottom | MarginLeft => match part {
            Part::Keyword(K::Auto) => Some(Value::Keyword(K::Auto)),
            _ => length(part).map(Value::Length),
        },
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => positive(part).map(Value::Length),
        // The properties of `rare.rs`.
        _ => Option::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Keyword as K;
    use Property::*;

    #[test]
    fn object_fit_keywords() {
        for value in ["fill", "contain", "cover", "none", "scale-down"] {
            assert_eq!(parse("object-fit", value).len(), 1, "{value}");
        }
    }

    /// `SHORTHANDS` is the list of every shorthand name, and no longhand is in it.
    #[test]
    fn shorthand_list_matches_longhands() {
        for n in SHORTHANDS {
            assert!(shorthand_longhands(n).is_some_and(|l| !l.is_empty()), "{n}");
            assert!(Property::from_name(n).is_none(), "{n}");
        }
        for p in Property::ALL {
            assert!(shorthand_longhands(p.name()).is_none(), "{}", p.name());
        }
    }

    fn parse(name: &str, value: &str) -> Vec<(Property, Value)> {
        let mut out = Vec::new();
        if parse_declaration(name, value, false, &mut Side::default(), &mut out) {
            out.into_iter().map(|d| (d.property, d.value)).collect()
        } else {
            assert!(out.is_empty(), "{name}: {value} added items and still failed");
            vec![]
        }
    }

    #[test]
    fn transform_translate() {
        let px = |x| Value::Length(Length::Px(x));
        let pct = |x| Value::Length(Length::Percent(x));
        assert_eq!(parse("transform", "translateX(-100%)"), vec![(TranslateX, pct(-100.0)), (TranslateY, px(0.0))]);
        assert_eq!(parse("transform", "translateY(12px)"), vec![(TranslateX, px(0.0)), (TranslateY, px(12.0))]);
        assert_eq!(parse("transform", "translate(10px, 50%)"), vec![(TranslateX, px(10.0)), (TranslateY, pct(50.0))]);
        // A z move that is not 0 is a 3D step: the list is a matrix, and layout moves nothing.
        assert!(matches!(parse("transform", "translate3d(-50%, 2px, 9px) scale(2)")[0].1, Value::Grid(_)));
        assert_eq!(parse("transform", "translate3d(-50%, 2px, 0)"), vec![(TranslateX, pct(-50.0)), (TranslateY, px(2.0))]);
        assert_eq!(parse("transform", "translateX(5px) translateX(7px)"), vec![(TranslateX, px(12.0)), (TranslateY, px(0.0))]);
        assert_eq!(parse("transform", "none"), vec![(TranslateX, px(0.0)), (TranslateY, px(0.0))]);
        assert_eq!(parse("transform", "inherit"), vec![(TranslateX, Value::Inherit), (TranslateY, Value::Inherit)]);
        assert_eq!(parse("translate", "-100%"), vec![(Translate, pct(-100.0))]);
        assert!(matches!(parse("translate", "10px 20px")[..], [(Translate, Value::Grid(_))]));
        assert!(parse("translate", "10px 20px 30%").is_empty() && parse("translate", "10").is_empty());
        // Any other list is a matrix (`Value::Grid`) in `TranslateX`, and `TranslateY` is 0: a turn, a scale, a zero move, a mix of units.
        for list in ["rotate(90deg)", "scale(2)", "translate(0, 0)", "translateX(5px) translateX(-5px)", "translateX(5px) translateX(7%)", "skewX(10deg) matrix(1, 0, 0, 1, 2, 3)", "translateX(2em) rotate(1turn)"] {
            let got = parse("transform", list);
            assert!(matches!(got[0].1, Value::Grid(_)) && got[1] == (TranslateY, px(0.0)), "{list}: {got:?}");
        }
        // Not good: a name that is not a transform, a bare number, a bad angle, a `calc()` in a matrix.
        assert!(parse("transform", "rotate(90)").is_empty());
        assert!(parse("transform", "scale(2px)").is_empty());
        assert!(parse("transform", "translateX(min(1px, 2%)) rotate(1deg)").is_empty());
        assert_eq!(parse("transform", "translateX(calc(1px + 2%)) rotate(1deg)").len(), 2);
        assert!(parse("transform", "wobble(1px)").is_empty());
        assert!(parse("transform", "translateX(5)").is_empty());
        assert!(parse("translate", "5").is_empty());
    }

    fn face(v: Value) -> Value {
        Value::Keyword(crate::families::generic(v))
    }

    fn one(name: &str, value: &str) -> Option<Value> {
        let list = parse(name, value);
        assert!(list.len() <= 1, "{name}: {value} gave {list:?}");
        list.first().map(|&(_, v)| v)
    }

    fn px(v: f32) -> Option<Value> {
        Some(Value::Length(Length::Px(v)))
    }

    #[test]
    fn sizes_are_small() {
        assert_eq!(std::mem::size_of::<Value>(), 8);
        assert_eq!(std::mem::size_of::<Side>(), 3 * std::mem::size_of::<Vec<()>>());
        assert_eq!(std::mem::size_of::<Declared>(), 12);
        assert_eq!(std::mem::size_of::<Property>(), 2);
    }

    #[test]
    fn keyword_names_round_trip() {
        for word in ["auto", "none", "inline-block", "xxx-large", "currentcolor", "thick"] {
            assert_eq!(Keyword::from_name(word).map(Keyword::name), Some(word));
        }
        assert_eq!(Keyword::from_name("Auto"), None);
    }

    #[test]
    fn property_names_round_trip() {
        for &p in Property::ALL {
            assert_eq!(Property::from_name(p.name()), Some(p));
            assert_eq!(Property::ALL[p as usize], p);
        }
        assert_eq!(Property::from_name("margin"), None);
        assert_eq!(Property::from_name("MARGIN-TOP"), None);
        assert_eq!(Property::from_name(""), None);
    }

    #[test]
    fn lengths() {
        assert_eq!(one("width", "10px"), px(10.0));
        assert_eq!(one("width", "0"), px(0.0));
        assert_eq!(one("width", "-0"), px(0.0));
        assert_eq!(one("width", "1.5em"), Some(Value::Length(Length::Em(1.5))));
        assert_eq!(one("width", "2REM"), Some(Value::Length(Length::Rem(2.0))));
        assert_eq!(one("width", "50%"), Some(Value::Length(Length::Percent(50.0))));
        assert_eq!(one("width", "10vw"), Some(Value::Length(Length::Vw(10.0))));
        for unit in ["dvh", "svh", "lvh"] {
            assert_eq!(one("height", &format!("10{unit}")), Some(Value::Length(Length::Vh(10.0))));
        }
        assert_eq!(one("height", "10vh"), Some(Value::Length(Length::Vh(10.0))));
        assert_eq!(one("width", "auto"), Some(Value::Keyword(K::Auto)));
        assert_eq!(one("width", "AUTO"), Some(Value::Keyword(K::Auto)));
    }

    #[test]
    fn fixed_units_become_pixels() {
        assert_eq!(one("width", "1in"), px(96.0));
        assert_eq!(one("width", "72pt"), px(96.0));
        assert_eq!(one("width", "6pc"), px(96.0));
        assert_eq!(one("width", "2.54cm"), px(96.0));
        assert_eq!(one("width", "25.4mm"), px(96.0));
        assert_eq!(one("width", "101.6q"), px(96.0));
    }

    #[test]
    fn bad_lengths() {
        for bad in ["10", "10 px", "px", "10xx", "1.5", "-5px", "-1%", "var(--x", "var(x)", "auto auto", "#fff", "red", "10px 20px", "\"10px\"", "url(a)", "10px;", "10px)", "{10px}"] {
            assert_eq!(parse("width", bad), vec![], "{bad}");
        }
    }

    #[test]
    fn margins_may_be_negative_and_paddings_may_not() {
        assert_eq!(one("margin-left", "-5px"), px(-5.0));
        assert_eq!(one("margin-left", "-5%"), Some(Value::Length(Length::Percent(-5.0))));
        assert_eq!(one("margin-left", "auto"), Some(Value::Keyword(K::Auto)));
        assert_eq!(parse("padding-left", "-5px"), vec![]);
        assert_eq!(parse("padding-left", "auto"), vec![]);
        assert_eq!(one("padding-left", "5%"), Some(Value::Length(Length::Percent(5.0))));
    }

    #[test]
    fn min_and_max() {
        assert_eq!(one("max-width", "none"), Some(Value::Keyword(K::None)));
        assert_eq!(one("max-width", "100%"), Some(Value::Length(Length::Percent(100.0))));
        assert_eq!(parse("max-width", "auto"), vec![]);
        assert_eq!(one("min-height", "0"), px(0.0));
        assert_eq!(parse("min-height", "none"), vec![]);
    }

    #[test]
    fn shorthand_sides() {
        let top = |v: &str| parse("margin", v).into_iter().map(|(_, v)| v).collect::<Vec<_>>();
        let p = |v: f32| Value::Length(Length::Px(v));
        assert_eq!(top("1px"), [p(1.0), p(1.0), p(1.0), p(1.0)]);
        assert_eq!(top("1px 2px"), [p(1.0), p(2.0), p(1.0), p(2.0)]);
        assert_eq!(top("1px 2px 3px"), [p(1.0), p(2.0), p(3.0), p(2.0)]);
        assert_eq!(top("1px 2px 3px 4px"), [p(1.0), p(2.0), p(3.0), p(4.0)]);
        assert_eq!(top("0 auto"), [p(0.0), Value::Keyword(K::Auto), p(0.0), Value::Keyword(K::Auto)]);
        assert_eq!(parse("margin", "1px")[0].0, MarginTop);
        assert_eq!(parse("margin", "1px")[3].0, MarginLeft);
        assert_eq!(parse("margin", "1px 2px 3px 4px 5px"), vec![]);
        assert_eq!(parse("margin", "1px red"), vec![]);
        assert_eq!(parse("padding", "1px auto"), vec![]);
        assert_eq!(parse("padding", "1px -2px"), vec![]);
    }

    #[test]
    fn table_properties() {
        let k = |w| Value::Keyword(w);
        let px = |v| Value::Length(Length::Px(v));
        assert_eq!(parse("border-spacing", "2px"), vec![(BorderSpacingH, px(2.0)), (BorderSpacingV, px(2.0))]);
        assert_eq!(parse("border-spacing", "1px 4px"), vec![(BorderSpacingH, px(1.0)), (BorderSpacingV, px(4.0))]);
        assert_eq!(parse("border-spacing", "0"), vec![(BorderSpacingH, px(0.0)), (BorderSpacingV, px(0.0))]);
        assert_eq!(parse("border-spacing", "1px 2px 3px"), vec![]);
        assert_eq!(parse("border-spacing", "-1px"), vec![]);
        assert_eq!(parse("border-spacing", "5%"), vec![]);
        assert_eq!(parse("border-spacing", "inherit").len(), 2);
        assert_eq!(parse("border-collapse", "collapse"), vec![(BorderCollapse, k(K::Collapse))]);
        assert_eq!(parse("border-collapse", "auto"), vec![]);
        assert_eq!(parse("table-layout", "fixed"), vec![(TableLayout, k(K::Fixed))]);
        assert_eq!(parse("table-layout", "collapse"), vec![]);
        assert_eq!(parse("caption-side", "bottom"), vec![(CaptionSide, k(K::Bottom))]);
        assert_eq!(parse("vertical-align", "middle"), vec![(VerticalAlign, k(K::Middle))]);
        assert_eq!(parse("vertical-align", "2px"), vec![(VerticalAlign, px(2.0))]);
        assert_eq!(parse("vertical-align", "bogus"), vec![]);
        assert_eq!(parse("display", "inline-table"), vec![(Display, k(K::InlineTable))]);
    }

    #[test]
    fn flex_shorthands() {
        let k = |w| Value::Keyword(w);
        let n = Value::Number;
        let pct = |v| Value::Length(Length::Percent(v));
        let px = |v| Value::Length(Length::Px(v));
        let f = |v: &str| parse("flex", v).into_iter().map(|(_, v)| v).collect::<Vec<_>>();
        assert_eq!(f("1"), [n(1.0), n(1.0), pct(0.0)]);
        assert_eq!(f("none"), [n(0.0), n(0.0), k(K::Auto)]);
        assert_eq!(f("auto"), [n(1.0), n(1.0), k(K::Auto)]);
        assert_eq!(f("2 3"), [n(2.0), n(3.0), pct(0.0)]);
        assert_eq!(f("10px"), [n(1.0), n(1.0), px(10.0)]);
        assert_eq!(f("0 0 auto"), [n(0.0), n(0.0), k(K::Auto)]);
        assert_eq!(f("1 1 0"), [n(1.0), n(1.0), px(0.0)]);
        assert_eq!(f("30px 2 3"), [n(2.0), n(3.0), px(30.0)]);
        assert_eq!(f("1 10px 2"), vec![]);
        assert_eq!(f("-1"), vec![]);
        assert_eq!(parse("flex-flow", "wrap column"), vec![(FlexDirection, k(K::Column)), (FlexWrap, k(K::Wrap))]);
        assert_eq!(parse("flex-flow", "wrap wrap"), vec![]);
        assert_eq!(parse("gap", "10px 5%"), vec![(RowGap, px(10.0)), (ColumnGap, pct(5.0))]);
        assert_eq!(parse("align-items", "first baseline"), vec![(AlignItems, k(K::Baseline))]);
        assert_eq!(parse("justify-content", "safe center"), vec![(JustifyContent, k(K::Center))]);
        assert_eq!(parse("order", "-2"), vec![(Order, n(-2.0))]);
        assert_eq!(parse("order", "1.5"), vec![]);
        assert_eq!(parse("aspect-ratio", "5 / 2"), vec![(AspectRatio, n(2.5))]);
        assert_eq!(parse("aspect-ratio", "auto 4/1"), vec![(AspectRatio, n(-4.0))]);
        assert_eq!(parse("aspect-ratio", "2 auto"), vec![(AspectRatio, n(-2.0))]);
        assert_eq!(parse("aspect-ratio", "auto"), vec![(AspectRatio, k(K::Auto))]);
        assert_eq!(parse("aspect-ratio", "0 / 1"), vec![(AspectRatio, k(K::Auto))]);
        assert_eq!(parse("aspect-ratio", "1 / 0"), vec![(AspectRatio, k(K::Auto))]);
        assert_eq!(parse("aspect-ratio", "-1"), vec![]);
        assert_eq!(parse("aspect-ratio", "1 / 2 / 3"), vec![]);
        assert_eq!(parse("align-self", "space-between"), vec![]);
    }

    #[test]
    fn position() {
        let k = |w| Value::Keyword(w);
        assert_eq!(parse("position", "sticky"), vec![(Position, k(K::Sticky))]);
        assert_eq!(one("z-index", "-3"), Some(Value::Number(-3.0)));
        assert_eq!(one("z-index", "auto"), Some(Value::Keyword(K::Auto)));
        assert_eq!(one("z-index", "1.5"), None);
        assert_eq!(one("z-index", "10px"), None);
        assert_eq!(one("opacity", "0.5"), Some(Value::Number(0.5)));
        assert_eq!(one("opacity", "50%"), Some(Value::Number(0.5)));
        assert_eq!(one("opacity", "7"), Some(Value::Number(1.0)));
        assert_eq!(one("opacity", "-1"), Some(Value::Number(0.0)));
        assert_eq!(one("opacity", "1px"), None);
        assert_eq!(one("appearance", "none"), Some(Value::Keyword(K::None)));
        assert_eq!(one("appearance", "textfield"), Some(Value::Keyword(K::Textfield)));
        // `user-select` takes the CSS UI 4 keywords. `-webkit-user-select` is the same property.
        assert_eq!(one("user-select", "none"), Some(Value::Keyword(K::None)));
        assert_eq!(one("user-select", "text"), Some(Value::Keyword(K::Text)));
        assert_eq!(one("user-select", "contain"), Some(Value::Keyword(K::Contain)));
        assert_eq!(one("user-select", "all"), Some(Value::Keyword(K::All)));
        assert_eq!(one("user-select", "element"), None);
        assert_eq!(parse("-webkit-user-select", "none"), [(Property::UserSelect, Value::Keyword(K::None))]);
        assert_eq!(parse("-webkit-user-select", "none"), parse("user-select", "none"));
        assert_eq!(Property::from_name("-webkit-user-select"), Some(Property::UserSelect));
        assert_eq!(one("border-top-left-radius", "4px"), px(4.0));
        assert_eq!(one("border-top-left-radius", "-4px"), None);
        let all = |v: f32| vec![BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius].into_iter().map(|p| (p, Value::Length(Length::Px(v)))).collect::<Vec<_>>();
        assert_eq!(parse("border-radius", "6px"), all(6.0));
        let two = parse("border-radius", "1px 2px");
        assert_eq!(two.iter().map(|&(_, v)| v).collect::<Vec<_>>(), [1.0, 2.0, 1.0, 2.0].map(|v| Value::Length(Length::Px(v))));
        let four = parse("border-radius", "1px 2px 3px 4px / 9px");
        assert_eq!(four.iter().map(|&(_, v)| v).collect::<Vec<_>>(), [0, 1, 2, 3].map(Value::Grid));
        assert_eq!(parse("border-radius", "1px 2px 3px 4px 5px"), vec![]);
        assert_eq!(parse("border-radius", "50%")[0].1, Value::Length(Length::Percent(50.0)));
        assert_eq!(parse("position", "auto"), vec![]);
        assert_eq!(parse("top", "-10px"), vec![(Top, Value::Length(Length::Px(-10.0)))]);
        assert_eq!(parse("left", "50%"), vec![(Left, Value::Length(Length::Percent(50.0)))]);
        assert_eq!(parse("bottom", "auto"), vec![(Bottom, k(K::Auto))]);
        assert_eq!(parse("right", "3"), vec![]);
        let px = |v| Value::Length(Length::Px(v));
        assert_eq!(parse("inset", "0 auto"), vec![(Top, px(0.0)), (Right, k(K::Auto)), (Bottom, px(0.0)), (Left, k(K::Auto))]);
    }

    #[test]
    fn overflow() {
        let k = |w| Value::Keyword(w);
        assert_eq!(parse("overflow", "hidden"), vec![(OverflowX, k(K::Hidden)), (OverflowY, k(K::Hidden))]);
        assert_eq!(parse("overflow", "clip scroll"), vec![(OverflowX, k(K::Clip)), (OverflowY, k(K::Scroll))]);
        assert_eq!(parse("overflow-y", "auto"), vec![(OverflowY, k(K::Auto))]);
        assert_eq!(parse("overflow", "hidden auto visible"), vec![]);
        assert_eq!(parse("overflow", "none"), vec![]);
        assert_eq!(parse("overflow-x", "clip"), vec![(OverflowX, k(K::Clip))]);
    }

    #[test]
    fn wrapping_properties_and_the_legacy_alias_parse() {
        for (name, words) in [("overflow-wrap", &["normal", "anywhere", "break-word"][..]), ("word-wrap", &["normal", "anywhere", "break-word"][..]), ("word-break", &["normal", "break-all", "keep-all"][..])] {
            for word in words {
                let parsed = parse(name, word);
                assert_eq!(parsed.len(), 1, "{name}: {word}");
                let Value::Keyword(k) = parsed[0].1 else { panic!("keyword") };
                assert_eq!(k.name(), *word);
            }
        }
        assert_eq!(Property::from_name("word-wrap"), Property::from_name("overflow-wrap"));
        for (name, bad) in [("overflow-wrap", "break-all"), ("word-break", "anywhere"), ("overflow-wrap", "anywhere normal")] {
            assert!(parse(name, bad).is_empty());
        }
    }

    #[test]
    fn border_shorthands() {
        let p = |v: f32| Value::Length(Length::Px(v));
        let list = parse("border", "1px solid red");
        assert_eq!(list.len(), 12);
        let get = |prop| list.iter().find(|(p, _)| *p == prop).unwrap().1;
        for (w, s, c) in [(BorderTopWidth, BorderTopStyle, BorderTopColor), (BorderLeftWidth, BorderLeftStyle, BorderLeftColor)] {
            assert_eq!(get(w), p(1.0));
            assert_eq!(get(s), Value::Keyword(K::Solid));
            assert_eq!(get(c), Value::Color(Color { r: 255, g: 0, b: 0, a: 255 }));
        }
        // Any order.
        assert_eq!(parse("border", "red 1px solid"), list);
        assert_eq!(parse("border", "solid red 1px"), list);
        // What is missing gets the starting value: medium (3px), none, currentcolor.
        let list = parse("border-top", "dashed");
        assert_eq!(list, [(BorderTopWidth, p(3.0)), (BorderTopStyle, Value::Keyword(K::Dashed)), (BorderTopColor, Value::Keyword(K::CurrentColor))]);
        assert_eq!(parse("border-bottom", "2px")[0], (BorderBottomWidth, p(2.0)));
        assert_eq!(parse("border", "0").len(), 12);
        assert_eq!(parse("border", "none")[1].1, Value::Keyword(K::None));
        // Twice the same kind, too many parts, a part that is no kind.
        assert_eq!(parse("border", "1px 2px"), vec![]);
        assert_eq!(parse("border", "red blue"), vec![]);
        assert_eq!(parse("border", "1px solid red red"), vec![]);
        assert_eq!(parse("border", "1px bold"), vec![]);
        assert_eq!(parse("border", "1px solid red inherit"), vec![]);
        assert_eq!(parse("border-width", "1px 2px 3px 4px").len(), 4);
        assert_eq!(parse("border-style", "solid none").len(), 4);
        assert_eq!(parse("border-color", "red").len(), 4);
        assert_eq!(parse("border-width", "solid"), vec![]);
    }

    #[test]
    fn border_width_words() {
        assert_eq!(one("border-top-width", "thin"), px(1.0));
        assert_eq!(one("border-top-width", "medium"), px(3.0));
        assert_eq!(one("border-top-width", "thick"), px(5.0));
        assert_eq!(parse("border", "thick solid")[0], (BorderTopWidth, Value::Length(Length::Px(5.0))));
        assert_eq!(parse("border-top-width", "-1px"), vec![]);
        assert_eq!(parse("border-top-width", "50%"), vec![]);
    }

    #[test]
    fn colors() {
        let red = Value::Color(Color { r: 255, g: 0, b: 0, a: 255 });
        assert_eq!(one("color", "red"), Some(red));
        assert_eq!(one("color", "RED"), Some(red));
        assert_eq!(one("color", "#f00"), Some(red));
        assert_eq!(one("color", "#FF0000"), Some(red));
        assert_eq!(one("color", "rgb(255, 0, 0)"), Some(red));
        assert_eq!(one("background-color", "rgb(255 0 0 / 100%)"), Some(red));
        assert_eq!(one("color", "hsl(0 100% 50%)"), Some(red));
        assert_eq!(one("color", "transparent"), Some(Value::Color(Color::TRANSPARENT)));
        assert_eq!(one("color", "currentcolor"), Some(Value::Keyword(K::CurrentColor)));
        assert_eq!(one("color", "CurrentColor"), Some(Value::Keyword(K::CurrentColor)));
        for bad in ["#ff", "#ggg", "rgb(1,2)", "notacolor", "10px", "red blue", "rgb(1 2 3) red", "1"] {
            assert_eq!(parse("color", bad), vec![], "{bad}");
        }
    }

    #[test]
    fn keyword_properties() {
        assert_eq!(one("display", "block"), Some(Value::Keyword(K::Block)));
        assert_eq!(one("display", "Inline-Block"), Some(Value::Keyword(K::InlineBlock)));
        assert_eq!(one("display", "flow-root"), Some(Value::Keyword(K::FlowRoot)));
        assert_eq!(one("display", "none"), Some(Value::Keyword(K::None)));
        assert_eq!(parse("display", "bold"), vec![]);
        assert_eq!(parse("display", "block inline"), vec![]);
        assert_eq!(one("float", "left"), Some(Value::Keyword(K::Left)));
        assert_eq!(parse("float", "both"), vec![]);
        assert_eq!(one("clear", "both"), Some(Value::Keyword(K::Both)));
        assert_eq!(one("text-align", "center"), Some(Value::Keyword(K::Center)));
        assert_eq!(one("white-space", "pre-wrap"), Some(Value::Keyword(K::PreWrap)));
        assert_eq!(one("text-overflow", "ellipsis"), Some(Value::Keyword(K::Ellipsis)));
        assert_eq!(one("visibility", "hidden"), Some(Value::Keyword(K::Hidden)));
        assert_eq!(one("text-transform", "uppercase"), Some(Value::Keyword(K::Uppercase)));
        assert_eq!(one("box-sizing", "border-box"), Some(Value::Keyword(K::BorderBox)));
        assert_eq!(one("list-style-type", "disc"), Some(Value::Keyword(K::Disc)));
        assert_eq!(parse("list-style", "none").first(), Some(&(ListStyleType, Value::Keyword(K::None))));
        assert_eq!(one("text-decoration", "underline"), Some(Value::Keyword(K::Underline)));
        assert_eq!(one("text-decoration-line", "line-through"), Some(Value::Keyword(K::LineThrough)));
        assert_eq!(parse("text-decoration", "underline red").first().map(|d| d.1), Some(Value::Keyword(K::Underline)));
    }

    #[test]
    fn fonts() {
        assert_eq!(one("font-size", "12px"), px(12.0));
        assert_eq!(one("font-size", "120%"), Some(Value::Length(Length::Percent(120.0))));
        assert_eq!(one("font-size", "larger"), Some(Value::Keyword(K::Larger)));
        assert_eq!(parse("font-size", "-1px"), vec![]);
        assert_eq!(one("font-weight", "bold"), Some(Value::Number(700.0)));
        assert_eq!(one("font-weight", "normal"), Some(Value::Number(400.0)));
        assert_eq!(one("font-weight", "600"), Some(Value::Number(600.0)));
        assert_eq!(one("font-weight", "bolder"), Some(Value::Keyword(K::Bolder)));
        assert_eq!(parse("font-weight", "0"), vec![]);
        assert_eq!(parse("font-weight", "1001"), vec![]);
        assert_eq!(parse("font-weight", "10px"), vec![]);
        assert_eq!(one("font-style", "italic"), Some(Value::Keyword(K::Italic)));
        assert_eq!(one("font-family", "Verdana, sans-serif").map(face), Some(Value::Keyword(K::SansSerif)));
        assert_eq!(one("font-family", "\"Courier New\", Verdana").map(face), Some(Value::Keyword(K::Monospace)));
        assert_eq!(one("font-family", "COURIER NEW").map(face), Some(Value::Keyword(K::Monospace)));
        for mono in ["\"Source Code Pro\", monospace", "\"Fira Code\"", "\"JetBrains Mono\", monospace", "\"SF Mono\"", "\"Cascadia Code\", Consolas", "\"IBM Plex Mono\", monospace"] {
            assert_eq!(one("font-family", mono).map(face), Some(Value::Keyword(K::Monospace)), "{mono}");
        }
        assert_eq!(one("font-family", "Verdana, monospace").map(face), Some(Value::Keyword(K::SansSerif)), "the first entry decides");
        for serif in ["serif", "SERIF", "ui-serif", "Times", "\"Times New Roman\", Times, serif", "Georgia, serif", "Cambria", "Garamond", "\"EB Garamond\"", "Palatino", "\"Palatino Linotype\"", "\"Book Antiqua\"", "\"Noto Serif\"", "\"Source Serif Pro\"", "Baskerville"] {
            assert_eq!(one("font-family", serif).map(face), Some(Value::Keyword(K::Serif)), "{serif}");
        }
        for sans in ["Verdana, serif", "sans-serif", "ui-sans-serif, serif", "\"Noto Sans\", serif", "\"IBM Plex Sans\"", "system-ui", "Arial, \"Times New Roman\"", "\"Serif Mono\"", "Unknown, Georgia"] {
            assert_ne!(one("font-family", sans), Some(Value::Keyword(K::Serif)), "{sans}");
        }
        assert_eq!(one("font-family", "\"Noto Serif Mono\", serif").map(face), Some(Value::Keyword(K::Monospace)), "a monospace name beats serif");
        assert_eq!(one("font-family", "-apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, \"Helvetica Neue\", Arial, sans-serif").map(face), Some(Value::Keyword(K::SansSerif)));
        assert_eq!(parse("font-family", "12px"), vec![]);
        assert_eq!(parse("font-family", ""), vec![]);
        assert_eq!(one("line-height", "1.5"), Some(Value::Number(1.5)));
        assert_eq!(one("line-height", "20px"), px(20.0));
        assert_eq!(one("line-height", "150%"), Some(Value::Length(Length::Percent(150.0))));
        assert_eq!(one("line-height", "normal"), Some(Value::Keyword(K::Normal)));
        assert_eq!(parse("line-height", "-1"), vec![]);
    }

    #[test]
    fn font_size_words() {
        for word in ["xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large", "larger"] {
            assert!(matches!(one("font-size", word), Some(Value::Keyword(k)) if k.name() == word), "{word}");
        }
    }

    #[test]
    fn font_shorthand() {
        let mut list = parse("font", "italic bold 12px/1.5 Arial, sans-serif");
        list[4].1 = face(list[4].1);
        assert_eq!(
            list,
            [
                (FontStyle, Value::Keyword(K::Italic)),
                (FontWeight, Value::Number(700.0)),
                (FontSize, Value::Length(Length::Px(12.0))),
                (LineHeight, Value::Number(1.5)),
                (FontFamily, Value::Keyword(K::SansSerif)),
            ]
        );
        assert_eq!(face(parse("font", "12px/1.5 \"Courier New\", monospace")[4].1), Value::Keyword(K::Monospace));
        assert_eq!(face(parse("font", "bold calc(10px + 2px) Menlo")[4].1), Value::Keyword(K::Monospace));
        let list = parse("font", "12px serif");
        assert_eq!(list[4], (FontFamily, Value::Keyword(K::Serif)));
        assert_eq!(list[0], (FontStyle, Value::Keyword(K::Normal)));
        assert_eq!(list[1], (FontWeight, Value::Number(400.0)));
        assert_eq!(list[3], (LineHeight, Value::Keyword(K::Normal)));
        assert_eq!(parse("font", "bold 100%/120% \"Helvetica Neue\", Arial, sans-serif, serif, x, y, z")[2].1, Value::Length(Length::Percent(100.0)));
        assert_eq!(parse("font", "normal normal normal 1em a")[2].0, FontSize);
        assert_eq!(parse("font", "1px 2px 3px 4px"), vec![]);
        assert_eq!(parse("font", "12px"), vec![]);
        assert_eq!(parse("font", "serif"), vec![]);
        assert_eq!(parse("font", "12px/ serif"), vec![]);
        assert_eq!(parse("font", "bold italic bold 12px serif"), vec![]);
    }

    #[test]
    fn text_decoration_shorthand() {
        let line = |v: &str| parse("text-decoration", v).first().map(|&(_, v)| v);
        assert_eq!(line("underline"), Some(Value::Keyword(K::Underline)));
        assert_eq!(line("underline red wavy 2px"), Some(Value::Keyword(K::Underline)));
        assert_eq!(line("red"), Some(Value::Keyword(K::None)));
        assert_eq!(line("underline overline"), Some(Value::Keyword(K::UnderlineOverline)));
        assert_eq!(line("1px solid red"), Some(Value::Keyword(K::None)));
        assert_eq!(line("bold"), None);
        assert_eq!(line("#ff"), None);
        assert_eq!(line("5"), None);
    }

    #[test]
    fn vmin_and_vmax() {
        assert_eq!(one("width", "6vmin"), Some(Value::Length(Length::Vmin(6.0))));
        assert_eq!(one("width", "6VMAX"), Some(Value::Length(Length::Vmax(6.0))));
    }

    #[test]
    fn background_shorthand() {
        let red = Value::Color(Color { r: 255, g: 0, b: 0, a: 255 });
        let none = Value::Keyword(K::None);
        assert_eq!(parse("background", "red").len(), 10);
        assert_eq!(parse("background", "red")[..2], [(BackgroundColor, red), (BackgroundImage, none)]);
        assert_eq!(parse("background", "#f00 url(a.png)").len(), 10);
        assert_eq!(parse("background", "none")[..2], [(BackgroundColor, Value::Color(Color::TRANSPARENT)), (BackgroundImage, none)]);
        assert_eq!(parse("background", "bold"), vec![]);
        assert_eq!(parse("background", "#ff"), vec![]);
        assert_eq!(parse("background", "1px solid red"), vec![]);
        assert_eq!(parse("background", "red 10"), vec![]);
        assert_eq!(parse("background", "image-set(a.png 1x)"), vec![]);
    }

    #[test]
    fn image_properties() {
        let (none, auto, pct) = (Value::Keyword(K::None), Value::Keyword(K::Auto), |p| Value::Length(Length::Percent(p)));
        let px = |v| Value::Length(Length::Px(v));
        let id = |u: &str| Value::Number(crate::urls::intern(u) as f32);
        assert_eq!(parse("background-image", "url(a.png)"), [(BackgroundImage, id("a.png"))]);
        assert_eq!(parse("background-image", "URL( \"b.png\" )"), [(BackgroundImage, id("b.png"))]);
        assert_eq!(parse("background-image", "url('data:image/svg+xml,<svg a=\"1\"/>')"), [(BackgroundImage, id("data:image/svg+xml,<svg a=\"1\"/>"))]);
        assert_eq!(parse("background-image", "none"), [(BackgroundImage, none)]);
        assert_eq!(parse("background-image", "image-set(a.png 1x)"), vec![]);
        assert_eq!(parse("background-image", "image-set('a2.png' 2x, 'a1.png' 1x)"), [(BackgroundImage, id("a1.png"))]);
        // Two layers are a list.
        assert_eq!(parse("background-image", "url(a.png), url(b.png)"), [(BackgroundImage, Value::Grid(0))]);
        assert_eq!(parse("background-image", "url(\"a,b.png\"), none"), [(BackgroundImage, Value::Grid(0))]);
        assert_eq!(parse("background-image", "bold"), vec![]);
        assert_eq!(parse("background-image", "url(a.png) url(b.png)"), vec![]);
        assert_eq!(parse("background-size", "cover"), [(BackgroundSizeX, Value::Keyword(K::Cover)), (BackgroundSizeY, auto)]);
        assert_eq!(parse("background-size", "contain"), [(BackgroundSizeX, Value::Keyword(K::Contain)), (BackgroundSizeY, auto)]);
        assert_eq!(parse("background-size", "20px"), [(BackgroundSizeX, px(20.0)), (BackgroundSizeY, auto)]);
        assert_eq!(parse("background-size", "50% auto"), [(BackgroundSizeX, pct(50.0)), (BackgroundSizeY, auto)]);
        assert_eq!(parse("background-size", "auto 2em"), [(BackgroundSizeX, auto), (BackgroundSizeY, Value::Length(Length::Em(2.0)))]);
        assert_eq!(parse("background-size", "-1px"), vec![]);
        assert_eq!(parse("background-size", "cover cover"), vec![]);
        assert_eq!(parse("background-position", "center"), [(BackgroundPositionX, pct(50.0)), (BackgroundPositionY, pct(50.0))]);
        assert_eq!(parse("background-position", "right"), [(BackgroundPositionX, pct(100.0)), (BackgroundPositionY, pct(50.0))]);
        assert_eq!(parse("background-position", "bottom"), [(BackgroundPositionX, pct(50.0)), (BackgroundPositionY, pct(100.0))]);
        assert_eq!(parse("background-position", "10px 25%"), [(BackgroundPositionX, px(10.0)), (BackgroundPositionY, pct(25.0))]);
        assert_eq!(parse("background-position", "bottom left"), [(BackgroundPositionX, pct(0.0)), (BackgroundPositionY, pct(100.0))]);
        assert_eq!(parse("background-position", "right 5px"), [(BackgroundPositionX, pct(100.0)), (BackgroundPositionY, px(5.0))]);
        assert_eq!(parse("background-position", "left right"), vec![]);
        assert_eq!(parse("background-position", "right 10px bottom 5px"), [(BackgroundPositionX, Value::Length(Length::Calc(0))), (BackgroundPositionY, Value::Length(Length::Calc(1)))]);
        assert_eq!(parse("background-position-x", "right"), [(BackgroundPositionX, pct(100.0))]);
        assert_eq!(parse("background-position-y", "right"), vec![]);
        assert_eq!(parse("background-repeat", "no-repeat"), [(BackgroundRepeat, Value::Keyword(K::NoRepeat))]);
        assert_eq!(parse("background-repeat", "repeat-x"), [(BackgroundRepeat, Value::Keyword(K::RepeatX))]);
        assert_eq!(parse("background-repeat", "repeat no-repeat"), [(BackgroundRepeat, Value::Keyword(K::RepeatX))]);
        assert_eq!(parse("background-repeat", "no-repeat repeat"), [(BackgroundRepeat, Value::Keyword(K::RepeatY))]);
        assert_eq!(parse("background-repeat", "no-repeat no-repeat"), [(BackgroundRepeat, Value::Keyword(K::NoRepeat))]);
        assert_eq!(parse("background-repeat", "repeat-x repeat"), vec![]);
        // The shorthand.
        let all = parse("background", "#f00 url(a.png) no-repeat 10px 20% / 30px auto");
        assert_eq!(all.len(), 10);
        assert!(all.contains(&(BackgroundImage, id("a.png"))));
        assert!(all.contains(&(BackgroundPositionX, px(10.0))) && all.contains(&(BackgroundPositionY, pct(20.0))));
        assert!(all.contains(&(BackgroundSizeX, px(30.0))) && all.contains(&(BackgroundSizeY, auto)));
        assert!(all.contains(&(BackgroundRepeat, Value::Keyword(K::NoRepeat))));
        assert_eq!(parse("background", "url(a.png) center / cover").len(), 10);
        assert_eq!(parse("background", "url(a.png) / cover"), vec![]);
        assert_eq!(parse("background", "center cover"), vec![]);
        assert_eq!(parse("background", "url(a.png) top left right bottom 1px"), vec![]);
        // `mask` has the same parts and no color; `-webkit-mask` is the same property.
        let mask = parse("mask", "url(m.svg) no-repeat center / 20px");
        assert_eq!(mask.len(), 10);
        assert!(mask.contains(&(MaskImage, id("m.svg"))) && mask.contains(&(MaskSizeX, px(20.0))) && mask.contains(&(MaskRepeat, Value::Keyword(K::NoRepeat))));
        assert_eq!(parse("mask", "red url(m.svg)"), vec![]);
        assert_eq!(parse("-webkit-mask", "url(m.svg) no-repeat"), parse("mask", "url(m.svg) no-repeat"));
        assert_eq!(parse("-webkit-mask-image", "url(m.svg)"), [(MaskImage, id("m.svg"))]);
        assert_eq!(parse("-webkit-mask-size", "contain"), parse("mask-size", "contain"));
        assert_eq!(parse("mask-position", "center"), [(MaskPositionX, pct(50.0)), (MaskPositionY, pct(50.0))]);
        assert_eq!(parse("mask-repeat", "repeat-y"), [(MaskRepeat, Value::Keyword(K::RepeatY))]);
        assert_eq!(parse("mask", "none").len(), 10);
        // A `calc()` that mixes units keeps its place in the list.
        let mut side = Side::default();
        let mut out = Vec::new();
        assert!(parse_declaration("mask-size", "calc(100% - 4px)", false, &mut side, &mut out));
        assert_eq!(out[0].value, Value::Length(Length::Calc(0)));
    }

    #[test]
    fn css_wide_keywords() {
        assert_eq!(one("color", "inherit"), Some(Value::Inherit));
        assert_eq!(one("width", "INITIAL"), Some(Value::Initial));
        assert_eq!(one("display", "unset"), Some(Value::Unset));
        assert_eq!(parse("margin", "inherit").len(), 4);
        assert_eq!(parse("border", "initial").len(), 12);
        assert_eq!(parse("font", "inherit").len(), 5);
        assert_eq!(parse("background", "inherit").len(), 10);
        assert_eq!(parse("mask", "initial").len(), 10);
        assert_eq!(parse("margin", "inherit auto"), vec![]);
        assert_eq!(parse("nope", "inherit"), vec![]);
    }

    #[test]
    fn unknown_names_and_empty_values() {
        assert_eq!(parse("nope", "1px"), vec![]);
        assert_eq!(parse("--custom", "1px"), vec![]);
        assert_eq!(parse("width", ""), vec![]);
        assert_eq!(parse("width", "   "), vec![]);
        assert_eq!(parse("", "1px"), vec![]);
    }

    #[test]
    fn important_is_kept() {
        let mut out = Vec::new();
        assert!(parse_declaration("margin", "0", true, &mut Side::default(), &mut out));
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|d| d.important));
        let mut out = Vec::new();
        assert!(parse_declaration("margin", "0", false, &mut Side::default(), &mut out));
        assert!(out.iter().all(|d| !d.important));
    }

    #[test]
    fn a_wrong_value_leaves_the_list_as_it_was() {
        let mut out = Vec::new();
        parse_declaration("width", "1px", false, &mut Side::default(), &mut out);
        assert!(!parse_declaration("border", "1px solid red red", false, &mut Side::default(), &mut out));
        assert!(!parse_declaration("margin", "1px 2px 3px 4px 5px", false, &mut Side::default(), &mut out));
        assert!(!parse_declaration("padding", "1px -1px", false, &mut Side::default(), &mut out));
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn deep_blocks_in_a_value_do_not_overflow() {
        let value = format!("{}{}", "(".repeat(100_000), ")".repeat(100_000));
        assert_eq!(parse("width", &value), vec![]);
        assert_eq!(parse("width", &"var(".repeat(100_000)), vec![]);
    }

    #[test]
    fn a_long_value_is_fine() {
        let value = format!("1px {}", "a ".repeat(10_000));
        assert_eq!(parse("margin", &value), vec![]);
        assert_eq!(parse("font", &format!("12px {}", "a, ".repeat(10_000) + "a")).len(), 5);
    }

    #[test]
    fn random_input_never_panics() {
        let alphabet: Vec<char> = "ab1.0%-+/#(),; px emnrgbhsl\"\\{}[]!".chars().collect();
        let names = ["margin", "border", "font", "background", "color", "width", "font-weight", "line-height", "text-decoration", "padding"];
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = next() % 20;
            let text: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            let mut out = Vec::new();
            let _ = parse_declaration(names[(next() % names.len() as u64) as usize], &text, false, &mut Side::default(), &mut out);
        }
    }

    #[test]
    fn calc_values() {
        let w = |v: &str| one("width", v);
        assert_eq!(w("calc(10px + 5px)"), Some(Value::Length(Length::Px(15.0))));
        assert_eq!(w("calc(2 * 1em)"), Some(Value::Length(Length::Em(2.0))));
        assert_eq!(w("calc(50% / 2)"), Some(Value::Length(Length::Percent(25.0))));
        assert_eq!(w("CALC( 1in - 4px )"), Some(Value::Length(Length::Px(92.0))));
        assert_eq!(w("-webkit-calc(1px + 1px)"), Some(Value::Length(Length::Px(2.0))));
        assert_eq!(w("calc(1px + calc(1px + 1px))"), Some(Value::Length(Length::Px(3.0))));
        assert_eq!(w("calc(100% - 20px)"), Some(Value::Length(Length::Calc(0))));
        assert_eq!(one("line-height", "calc(1 + 0.5)"), Some(Value::Number(1.5)));
        assert_eq!(one("font-weight", "calc(300 + 400)"), Some(Value::Number(700.0)));
        // Not good: the whole declaration goes.
        for bad in ["calc(1 + 2px)", "calc(1px + )", "calc(1px*2px)", "calc(1px/0)", "calc()", "calc(1px 2px)", "calc(1px+2px)"] {
            assert_eq!(parse("width", bad), vec![], "{bad}");
        }
        // A `calc()` that is not closed ends with the value.
        assert_eq!(w("calc(1px + 1px"), Some(Value::Length(Length::Px(2.0))));
    }

    #[test]
    fn mixed_calc_goes_to_the_list() {
        let mut side = Side::default();
        let mut out = Vec::new();
        assert!(parse_declaration("margin", "calc(100% - 1px) calc(50% + 2em)", false, &mut side, &mut out));
        assert_eq!(side.calcs.len(), 2);
        assert_eq!(out[0].value, Value::Length(Length::Calc(0)));
        assert_eq!(out[1].value, Value::Length(Length::Calc(1)));
        assert_eq!(out[2].value, Value::Length(Length::Calc(0)));
        assert!(!parse_declaration("width", "calc(1px +)", false, &mut side, &mut out));
        assert_eq!(side.calcs.len(), 2);
    }
}
