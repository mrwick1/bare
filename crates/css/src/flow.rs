//! `writing-mode`: where the lines of an element go, and what that does to the names of its sides.
//!
//! Layout knows one flow: the inline axis is x and the block axis is y. For vertical text it reads the styles turned (`Flow::logical`: its `left` is
//! the `top` of the page), and turns the boxes back when they are done (`bare_layout::flow`). A page with no vertical text pays nothing.
//!
//! The cascade turns the other way: a logical name (`margin-block-start`) is parsed as its side in horizontal text, and `Flow::place` moves it.

use crate::cascade::{ComputedStyle, Origin};
use crate::values::{Declared, Keyword, Property, Value};

/// The writing mode of an element. The two last ones only live in the cascade: the inline axis goes the other way for `rtl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Flow {
    #[default]
    Horizontal,
    /// `vertical-rl` and `sideways-rl`: the letters lie on their right side, and the next line is on the left.
    Rl,
    /// `vertical-lr`: the same letters, and the next line is on the right.
    Lr,
    /// `sideways-lr`: the letters lie on their left side, and the text goes up.
    Up,
    RlBack,
    LrBack,
    UpBack,
}

use Property::*;

/// The sides of each kind, in the order top, right, bottom, left.
const SIDES: [[Property; 4]; 8] = [
    [MarginTop, MarginRight, MarginBottom, MarginLeft],
    [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
    [Top, Right, Bottom, Left],
    [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth],
    [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle],
    [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor],
    [ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft],
    [ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft],
];

/// The properties of one axis: x, then y.
const AXES: [[Property; 2]; 7] = [
    [Width, Height],
    [MinWidth, MinHeight],
    [MaxWidth, MaxHeight],
    [OverflowX, OverflowY],
    [OverscrollBehaviorX, OverscrollBehaviorY],
    [ContainIntrinsicWidth, ContainIntrinsicHeight],
    [BorderSpacingH, BorderSpacingV],
];

/// The corners: each one lies between a side of the block axis and a side of the inline axis, as places in `SIDES`.
const CORNERS: [(Property, usize, usize); 4] = [(BorderTopLeftRadius, 0, 3), (BorderTopRightRadius, 0, 1), (BorderBottomRightRadius, 2, 1), (BorderBottomLeftRadius, 2, 3)];

impl Flow {
    pub fn vertical(self) -> bool {
        self != Flow::Horizontal
    }

    /// The flow of an element.
    pub fn of(style: &ComputedStyle) -> Flow {
        match style.picture(WritingMode) {
            Value::Keyword(Keyword::VerticalRl | Keyword::SidewaysRl) => Flow::Rl,
            Value::Keyword(Keyword::VerticalLr) => Flow::Lr,
            Value::Keyword(Keyword::SidewaysLr) => Flow::Up,
            _ => Flow::Horizontal,
        }
    }

    /// The same with the inline axis the other way.
    pub(crate) fn rtl(self) -> Flow {
        match self {
            Flow::Rl => Flow::RlBack,
            Flow::Lr => Flow::LrBack,
            Flow::Up => Flow::UpBack,
            f => f,
        }
    }

    /// The side of the page for the side `i` of horizontal text (0 is the top: the start of the block axis. 3 is the left: the start of a line).
    fn side(self, i: usize) -> usize {
        match self {
            Flow::Horizontal => i,
            Flow::Rl => [1, 2, 3, 0][i],
            Flow::RlBack => [1, 0, 3, 2][i],
            Flow::Lr | Flow::UpBack => [3, 2, 1, 0][i],
            Flow::LrBack | Flow::Up => [3, 0, 1, 2][i],
        }
    }

    /// The property of the page that `p`, a property of horizontal text, is in this flow.
    pub fn page(self, p: Property) -> Property {
        if self == Flow::Horizontal {
            return p;
        }
        if let Some((set, i)) = SIDES.iter().find_map(|s| s.iter().position(|&q| q == p).map(|i| (s, i))) {
            return set[self.side(i)];
        }
        if let Some((set, i)) = AXES.iter().find_map(|s| s.iter().position(|&q| q == p).map(|i| (s, i))) {
            return set[1 - i];
        }
        if let Some(&(_, a, b)) = CORNERS.iter().find(|c| c.0 == p) {
            let (a, b) = (self.side(a), self.side(b));
            return CORNERS.iter().find(|c| (c.1, c.2) == (a, b) || (c.1, c.2) == (b, a)).map_or(p, |c| c.0);
        }
        p
    }

    /// Where a declaration goes. The sheet of the browser has only physical names, and means logical ones (`margin: 1em 0` of a paragraph).
    pub(crate) fn place(self, d: &Declared, origin: Origin) -> Property {
        if d.mirror != 0 || origin == Origin::UserAgent { self.page(d.property) } else { d.property }
    }

    /// The other way: the property of horizontal text that lands on `p`.
    pub(crate) fn back(self, p: Property) -> Property {
        SIDES.iter().flatten().chain(AXES.iter().flatten()).copied().chain(CORNERS.iter().map(|c| c.0)).find(|&q| self.page(q) == p).unwrap_or(p)
    }

    /// What `logical` copies: each property of a side or an axis, and the property of the page that it reads.
    pub(crate) fn moves(self) -> Vec<(Property, Property)> {
        SIDES.iter().flatten().chain(AXES.iter().flatten()).copied().chain(CORNERS.iter().map(|c| c.0)).filter(|p| !p.is_picture()).map(|p| (p, self.page(p))).collect()
    }

    /// The style as the layout of this flow reads it. `moves`: the `moves` of this flow.
    pub(crate) fn logical(self, style: &ComputedStyle, moves: &[(Property, Property)]) -> ComputedStyle {
        let mut out = style.clone();
        for &(p, q) in moves {
            out.0[p as usize] = style.0[q as usize];
        }
        if let Value::Number(r) = style.get(AspectRatio) {
            out.0[AspectRatio as usize] = Value::Number(1.0 / r);
        }
        if self != Flow::Up && style.picture(TextOrientation) == Value::Keyword(Keyword::Upright) && matches!(Flow::of(style), Flow::Rl | Flow::Lr) {
            out.0[FontFamily as usize] = Value::Keyword(Keyword::Upright);
        }
        if combined(style) {
            // One em square, whose text is horizontal.
            let em = Value::Length(crate::values::Length::Px(style.px(FontSize)));
            out.0[Display as usize] = Value::Keyword(Keyword::InlineBlock);
            (out.0[Width as usize], out.0[Height as usize]) = (em, em);
        }
        out
    }
}

/// Is it an inline box whose text stands as one letter in vertical text (`text-combine-upright: all`)?
pub fn combined(style: &ComputedStyle) -> bool {
    style.get(Display) == Value::Keyword(Keyword::Inline) && style.picture(TextCombineUpright) == Value::Keyword(Keyword::All) && Flow::of(style) != Flow::Horizontal
}

