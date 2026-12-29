//! Grid values (CSS Grid Layout 1): track lists, line placements and area names.
//!
//! A `Value` is 8 bytes and `Copy`, and a track list does not fit in it. So the list lives in a side list and the value
//! is `Value::Grid(i)`, the place in that list. This is the way `Length::Calc` works too. Two lists, as for `calc()`:
//! - `Side::grids`: what the parser read. The lengths are not computed yet (`em`, `vw`, ...).
//! - `Styles::grids`: after the cascade. All lengths are pixels or percents, and a list that two elements have is kept once.
//!
//! What fits in 8 bytes stays in the `Value`: `none` and `auto` are keywords, and `grid-auto-flow` is a number
//! (`FLOW_COLUMN` and `FLOW_DENSE` added).
//!
//! The text of these properties is read here, from the tokens, because a `Part` list cannot hold `repeat(...)`, `[a b]`
//! or `1fr`.
//!
//! Left out:
//! - `masonry`: the declaration is dropped.
//! - The `grid` shorthand. (`grid-template` reads `rows / columns`, `none` and the form with area strings.)
//! - `grid-template-areas` also does not read `repeat()`, as nothing does.

use crate::calc::{self, Calc};
use crate::tokenizer::{Token, tokenize};
use crate::values::{Declared, Keyword, Length, Property, Side, Value, length};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// `grid-auto-flow` is a number: the bits that follow. `row` is 0.
pub const FLOW_COLUMN: f32 = 1.0;
pub const FLOW_DENSE: f32 = 2.0;

/// The most tracks that a grid has in one direction. Chrome stops at 10,000 too.
pub const MAX_TRACKS: usize = 10_000;

/// One side of the size of a track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bound {
    Auto,
    MinContent,
    MaxContent,
    /// A length or a percent. A `Length::Calc` is a place in the tables of `calc.rs` for lists.
    Len(Length),
    /// A share of the free space: `1fr` is `Fr(1.0)`. Only for the end (max) side.
    Fr(f32),
    /// `fit-content(L)`: the max-content size, but not more than `L`. Only for the end (max) side. The start side is `Auto`.
    Fit(Length),
}

// The `f32` of a bound is never NaN: the parser takes numbers from tokens. So `==` is a good equality.
impl Eq for Bound {}

impl Hash for Bound {
    fn hash<H: Hasher>(&self, h: &mut H) {
        let (tag, x) = match *self {
            Bound::Auto => (0u8, 0.0),
            Bound::MinContent => (1, 0.0),
            Bound::MaxContent => (2, 0.0),
            Bound::Len(l) => (3 + len_tag(l), len_value(l)),
            Bound::Fr(x) => (8, x),
            Bound::Fit(l) => (9 + len_tag(l), len_value(l)),
        };
        tag.hash(h);
        x.to_bits().hash(h);
    }
}

pub(crate) fn len_tag(l: Length) -> u8 {
    match l {
        Length::Percent(_) => 1,
        Length::Calc(_) => 2,
        _ => 0,
    }
}

pub(crate) fn len_value(l: Length) -> f32 {
    match l {
        Length::Px(x) | Length::Percent(x) | Length::Em(x) | Length::Rem(x) | Length::Vw(x) | Length::Vh(x) | Length::Vmin(x) | Length::Vmax(x) | Length::Cqw(x) | Length::Cqh(x) | Length::Cqmin(x) | Length::Cqmax(x) | Length::Ex(x) | Length::Ch(x) | Length::Lh(x) => x,
        // Only its place: a sign is not known before the cascade.
        Length::Calc(i) => i as f32,
    }
}

/// The size of one track: `minmax(min, max)`. A plain size is `min == max`, and `1fr` is `minmax(auto, 1fr)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Track {
    pub min: Bound,
    pub max: Bound,
}

/// How many times a `repeat()` repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Count {
    Times(u32),
    /// As many as fit. An empty one stays (`auto-fill`) or goes to 0 width (`auto-fit`).
    Fill,
    Fit,
}

/// One part of a track list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Part {
    /// `[a b]`: names for the line at this place.
    Names(Box<[Box<str>]>),
    Track(Track),
    /// `subgrid`: the tracks of the parent grid. It is the first part, and after it each `Names` is for the next line.
    Subgrid,
    /// `repeat(count, ...)`. Inside are only `Names` and `Track`.
    Repeat(Count, Vec<Part>),
}

/// How one grid item is placed on one side: `grid-row-start` and the three like it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Line {
    Auto,
    /// `3`, `-1`. Never 0.
    Num(i32),
    /// `name`, `name 2`: the n-th line with this name (from the end if n is negative). Or an area name, for n = 1.
    Name(Box<str>, i32),
    /// `span 2`, `span name`, `span name 2`. The count is at least 1.
    Span(Option<Box<str>>, u32),
}

/// `grid-template-areas`: the names of the areas, and the lines of each (row start, row end, column start, column end).
/// The lines count from 1, and the end line is after the last cell.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Areas {
    pub rows: u32,
    pub columns: u32,
    pub names: Vec<(Box<str>, [u32; 4])>,
}

/// What `Value::Grid(i)` points to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Grid {
    /// `grid-template-columns`, `grid-template-rows`, `grid-auto-columns`, `grid-auto-rows`.
    Tracks(Vec<Part>),
    Line(Line),
    Areas(Areas),
    /// `transition-*` and `animation-*` lists (`motion.rs`). They share this table, so the cascade keeps them like a track list.
    Motion(crate::motion::Motion),
    /// `transform` that is not a plain move (`transform.rs`). Shares this table for the same reason.
    Transform(Vec<crate::transform::Func>),
    /// `transform-origin`: the x, the y (a length or a percent of the border box) and the z. `center` is a keyword, not this.
    Origin(Origin),
    /// `box-shadow`, in the order of the page: the first one paints on top.
    Shadows(Vec<Shadow>),
    /// `linear-gradient()` and the other gradients of `background-image` (`gradient.rs`). The box keeps `Grid` small.
    Gradient(Box<crate::gradient::Gradient>),
    /// `stroke-dasharray`: the lengths of the dashes and the gaps, `px` after the cascade.
    Dash(Dash),
    /// A list of the properties of `rare.rs`.
    Rare(crate::rare::Rare),
}

/// The place of `Grid::Origin`.
#[derive(Debug, Clone, PartialEq)]
pub struct Origin(pub [Length; 3]);

// The numbers come from the parser, so they are never NaN: `==` is a good equality.
impl Eq for Origin {}

impl Hash for Origin {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.0.map(|l| (len_tag(l), len_value(l).to_bits())).hash(h);
    }
}

/// The list of `Grid::Dash`.
#[derive(Debug, Clone, PartialEq)]
pub struct Dash(pub Vec<Length>);

// The numbers come from the parser, so they are never NaN: `==` is a good equality.
impl Eq for Dash {}

impl Hash for Dash {
    fn hash<H: Hasher>(&self, h: &mut H) {
        for &l in &self.0 {
            (len_tag(l), len_value(l).to_bits()).hash(h);
        }
    }
}

/// One shadow of `box-shadow`. The lengths are `px` after the cascade. `color` is `None` for `currentcolor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub x: Length,
    pub y: Length,
    pub blur: Length,
    pub spread: Length,
    pub color: Option<crate::color::Color>,
    pub inset: bool,
}

// The numbers come from the parser, so they are never NaN: `==` is a good equality.
impl Eq for Shadow {}

impl Hash for Shadow {
    fn hash<H: Hasher>(&self, h: &mut H) {
        for l in [self.x, self.y, self.blur, self.spread] {
            (len_tag(l), len_value(l).to_bits()).hash(h);
        }
        (self.color.map(|c| [c.r, c.g, c.b, c.a]), self.inset).hash(h);
    }
}

impl Grid {
    /// Give each length of the value to `f`, and keep what it returns. The cascade turns `em` and the like into pixels.
    pub fn map_lengths(&mut self, f: &mut dyn FnMut(Length) -> Length) {
        fn bound(b: &mut Bound, f: &mut dyn FnMut(Length) -> Length) {
            if let Bound::Len(l) | Bound::Fit(l) = b {
                *l = f(*l);
            }
        }
        fn parts(list: &mut [Part], f: &mut dyn FnMut(Length) -> Length) {
            for part in list {
                match part {
                    Part::Track(t) => {
                        bound(&mut t.min, f);
                        bound(&mut t.max, f);
                    }
                    Part::Repeat(_, inner) => parts(inner, f),
                    Part::Names(_) | Part::Subgrid => {}
                }
            }
        }
        match self {
            Grid::Tracks(list) => parts(list, f),
            Grid::Transform(list) => {
                list.iter_mut().for_each(|step| step.map_lengths(f));
            }
            Grid::Origin(o) => o.0.iter_mut().for_each(|l| *l = f(*l)),
            Grid::Gradient(gradient) => gradient.map_lengths(f),
            Grid::Rare(rare) => rare.0.iter_mut().for_each(|a| {
                // Only the corners of a box come here: two lengths. The picture pass computes the other lists (`Rare::compute`).
                if let crate::rare::Atom::Len(l) = a {
                    *l = f(*l);
                }
            }),
            Grid::Dash(Dash(list)) => list.iter_mut().for_each(|l| *l = f(*l)),
            Grid::Shadows(list) => {
                for s in list {
                    (s.x, s.y, s.blur, s.spread) = (f(s.x), f(s.y), f(s.blur), f(s.spread));
                    // A calculation can give a blur below 0.
                    if let Length::Px(x) = &mut s.blur {
                        *x = x.max(0.0);
                    }
                }
            }
            _ => {}
        }
    }

    /// A hash, to find a list that is kept already.
    pub fn hash_value(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
}

/// The computed grid values, each one once: two elements with the same list share a number, so their styles can be shared too.
#[derive(Default, Clone)]
pub struct Kept {
    pub list: Vec<Grid>,
    by_hash: HashMap<u64, Vec<u32>>,
}

impl Kept {
    pub fn keep(&mut self, grid: Grid) -> u32 {
        let hash = grid.hash_value();
        let found = self.by_hash.entry(hash).or_default();
        if let Some(&i) = found.iter().find(|&&i| self.list[i as usize] == grid) {
            return i;
        }
        self.list.push(grid);
        found.push(self.list.len() as u32 - 1);
        self.list.len() as u32 - 1
    }
}

/// The CSS text of a track list or of areas, as specified. `None` for the other kinds and for `calc()`. The style object
/// writes a longhand of `grid-template` with it, and checks that the text reads back to the same value.
pub fn text(g: &Grid) -> Option<String> {
    fn len(l: Length) -> Option<String> {
        let (x, u) = match l {
            Length::Px(x) => (x, "px"),
            Length::Percent(x) => (x, "%"),
            Length::Em(x) => (x, "em"),
            Length::Rem(x) => (x, "rem"),
            Length::Vw(x) => (x, "vw"),
            Length::Vh(x) => (x, "vh"),
            Length::Vmin(x) => (x, "vmin"),
            Length::Vmax(x) => (x, "vmax"),
            Length::Cqw(x) => (x, "cqw"),
            Length::Cqh(x) => (x, "cqh"),
            Length::Cqmin(x) => (x, "cqmin"),
            Length::Cqmax(x) => (x, "cqmax"),
            Length::Ex(x) => (x, "ex"),
            Length::Ch(x) => (x, "ch"),
            Length::Lh(x) => (x, "lh"),
            Length::Calc(_) => return None,
        };
        Some(format!("{x}{u}"))
    }
    fn bound(b: Bound) -> Option<String> {
        Some(match b {
            Bound::Auto => "auto".into(),
            Bound::MinContent => "min-content".into(),
            Bound::MaxContent => "max-content".into(),
            Bound::Len(l) => len(l)?,
            Bound::Fr(x) => format!("{x}fr"),
            Bound::Fit(l) => format!("fit-content({})", len(l)?),
        })
    }
    fn parts(list: &[Part]) -> Option<String> {
        let mut out = Vec::with_capacity(list.len());
        for p in list {
            out.push(match p {
                Part::Subgrid => "subgrid".into(),
                Part::Names(n) => format!("[{}]", n.join(" ")),
                Part::Track(t) => match (t.min, t.max) {
                    (a, b) if a == b => bound(a)?,
                    (Bound::Auto, b @ (Bound::Fr(_) | Bound::Fit(_))) => bound(b)?,
                    (a, b) => format!("minmax({}, {})", bound(a)?, bound(b)?),
                },
                Part::Repeat(c, inner) => {
                    let c = match c {
                        Count::Times(n) => n.to_string(),
                        Count::Fill => "auto-fill".into(),
                        Count::Fit => "auto-fit".into(),
                    };
                    format!("repeat({c}, {})", parts(inner)?)
                }
            });
        }
        Some(out.join(" "))
    }
    match g {
        Grid::Tracks(list) => parts(list),
        Grid::Areas(a) => {
            let (rows, cols) = (a.rows as usize, a.columns as usize);
            let mut cells = vec![vec!["."; cols]; rows];
            for (name, [r0, r1, c0, c1]) in &a.names {
                for row in cells.get_mut(*r0 as usize - 1..*r1 as usize - 1)? {
                    for cell in row.get_mut(*c0 as usize - 1..*c1 as usize - 1)? {
                        *cell = name;
                    }
                }
            }
            Some(cells.iter().map(|r| format!("\"{}\"", r.join(" "))).collect::<Vec<_>>().join(" "))
        }
        _ => None,
    }
}

/// The longhands of the shorthands that this file reads. `None` for any other name.
pub fn longhands(name: &str) -> Option<&'static [Property]> {
    use Property::*;
    Some(match name {
        "grid-row" => &[GridRowStart, GridRowEnd],
        "grid-column" => &[GridColumnStart, GridColumnEnd],
        "grid-area" => &[GridRowStart, GridColumnStart, GridRowEnd, GridColumnEnd],
        "grid-template" => &[GridTemplateRows, GridTemplateColumns, GridTemplateAreas],
        "place-items" => &[AlignItems, JustifyItems],
        "place-self" => &[AlignSelf, JustifySelf],
        "place-content" => &[AlignContent, JustifyContent],
        _ => return Option::None,
    })
}

/// Read the properties whose text is not a list of simple parts. `None`: this is not one of them. `Some(false)`: the
/// value is not good, and `out` is as before. `Some(true)`: the longhands are in `out`.
pub fn declaration(name: &str, value: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> Option<bool> {
    use Property::*;
    let text = value.trim();
    let wide = |t: &str| match t {
        t if t.eq_ignore_ascii_case("inherit") => Some(Value::Inherit),
        t if t.eq_ignore_ascii_case("initial") => Some(Value::Initial),
        t if t.eq_ignore_ascii_case("unset") => Some(Value::Unset),
        t if t.eq_ignore_ascii_case("revert-layer") => Some(Value::RevertLayer),
        _ => Option::None,
    };
    let list: &[Property] = match name {
        "grid-template-columns" => &[GridTemplateColumns],
        "grid-template-rows" => &[GridTemplateRows],
        "grid-auto-columns" => &[GridAutoColumns],
        "grid-auto-rows" => &[GridAutoRows],
        "grid-auto-flow" => &[GridAutoFlow],
        "grid-template-areas" => &[GridTemplateAreas],
        "grid-row-start" => &[GridRowStart],
        "grid-row-end" => &[GridRowEnd],
        "grid-column-start" => &[GridColumnStart],
        "grid-column-end" => &[GridColumnEnd],
        // Most declarations are not grid: leave before the lookup of the shorthands.
        _ if !name.starts_with("grid-") => return Option::None,
        _ => longhands(name)?,
    };
    if let Some(w) = wide(text) {
        out.extend(list.iter().map(|&property| Declared { property, value: w, important, mirror: 0 }));
        return Some(true);
    }
    let start = out.len();
    let mut emit = |property, value| out.push(Declared { property, value, important, mirror: 0 });
    let ok = read(name, text, side, &mut emit);
    if !ok {
        out.truncate(start);
    }
    Some(ok)
}

/// The unit of the token that stands for a calculation: `value` is its place in the table. No text of a page has a space in a unit.
const KEPT: &str = " calc";

/// The tokens with no white space, and with one token for each `calc()`, `min()`, `max()` and `clamp()`. `None`: a calculation is not good.
fn tokens(text: &str) -> Option<Vec<Token<'_>>> {
    let mut all = tokenize(text);
    let mut out = Vec::new();
    while let Some(t) = all.next() {
        match t {
            Token::Whitespace => {}
            Token::Function(f) if calc::is_calc(&f) || calc::is_math(&f) => out.push(match crate::values::math(&f, &mut all)? {
                Calc::Number(value) => Token::Number { value: value.round(), is_int: true },
                c => match calc::keep_declared(c)? {
                    Length::Calc(i) => Token::Dimension { value: i as f32, is_int: true, unit: KEPT.into() },
                    _ => return None,
                },
            }),
            t => out.push(t),
        }
    }
    Some(out)
}

fn read(name: &str, text: &str, side: &mut Side, emit: &mut dyn FnMut(Property, Value)) -> bool {
    use Property::*;
    let mut keep = |grid: Grid| {
        side.grids.push(grid);
        Value::Grid(side.grids.len() as u32 - 1)
    };
    let Some(tokens) = tokens(text) else { return false };
    match name {
        "grid-template-columns" | "grid-template-rows" => {
            let Some(v) = template(&tokens) else { return false };
            let property = if name.ends_with("columns") { GridTemplateColumns } else { GridTemplateRows };
            emit(property, v.map_or(Value::Keyword(Keyword::None), &mut keep));
            true
        }
        "grid-auto-columns" | "grid-auto-rows" => {
            let Some(list) = auto_tracks(&tokens) else { return false };
            let property = if name.ends_with("columns") { GridAutoColumns } else { GridAutoRows };
            emit(property, if list.is_empty() { Value::Keyword(Keyword::Auto) } else { keep(Grid::Tracks(list)) });
            true
        }
        "grid-auto-flow" => {
            let Some(flow) = auto_flow(&tokens) else { return false };
            emit(GridAutoFlow, Value::Number(flow));
            true
        }
        "grid-template-areas" => {
            let Some(areas) = areas(&tokens) else { return false };
            emit(GridTemplateAreas, areas.map_or(Value::Keyword(Keyword::None), |a| keep(Grid::Areas(a))));
            true
        }
        "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end" => {
            let Some(line) = line(&tokens) else { return false };
            let property = match name {
                "grid-row-start" => GridRowStart,
                "grid-row-end" => GridRowEnd,
                "grid-column-start" => GridColumnStart,
                _ => GridColumnEnd,
            };
            emit(property, line_value(line, &mut keep));
            true
        }
        // `rows / columns`, or `none`. The areas are `none`, as the shorthand resets them.
        // Or area strings, each with an optional row size and line names, then an optional `/ columns`.
        "grid-template" if tokens.iter().any(|t| matches!(t, Token::String(_))) => {
            let mut sides = tokens.split(|t| *t == Token::Delim('/'));
            let (Some(left), right, Option::None) = (sides.next(), sides.next(), sides.next()) else { return false };
            let Some((rows, strings)) = area_rows(left) else { return false };
            let Some(Some(areas)) = areas(&strings) else { return false };
            let columns = match right.map(template) {
                Option::None => Option::None,
                // The columns take no auto repeat.
                Some(Some(Some(Grid::Tracks(t)))) if !t.iter().any(|p| matches!(p, Part::Repeat(Count::Fill | Count::Fit, _))) => Some(Grid::Tracks(t)),
                _ => return false,
            };
            emit(GridTemplateRows, keep(Grid::Tracks(rows)));
            emit(GridTemplateColumns, columns.map_or(Value::Keyword(Keyword::None), &mut keep));
            emit(GridTemplateAreas, keep(Grid::Areas(areas)));
            true
        }
        "grid-template" => {
            let mut sides = tokens.split(|t| *t == Token::Delim('/'));
            let (rows, columns) = match (sides.next(), sides.next(), sides.next()) {
                (Some(r), Some(c), Option::None) => (template(r), template(c)),
                (Some(n), Option::None, _) => (template(n), template(n)),
                _ => return false,
            };
            let (Some(rows), Some(columns)) = (rows, columns) else { return false };
            // One side alone must be `none`.
            if !tokens.contains(&Token::Delim('/')) && rows.is_some() {
                return false;
            }
            emit(GridTemplateRows, rows.map_or(Value::Keyword(Keyword::None), &mut keep));
            emit(GridTemplateColumns, columns.map_or(Value::Keyword(Keyword::None), &mut keep));
            emit(GridTemplateAreas, Value::Keyword(Keyword::None));
            true
        }
        // `a / b`, and for `grid-area` up to four.
        "grid-row" | "grid-column" | "grid-area" => {
            let mut lines: Vec<Line> = Vec::new();
            for part in tokens.split(|t| *t == Token::Delim('/')) {
                let Some(l) = line(part) else { return false };
                lines.push(l);
            }
            let max = if name == "grid-area" { 4 } else { 2 };
            if lines.len() > max {
                return false;
            }
            // What is missing is the same name if the first line is a name, else `auto`.
            let same = |l: &Line| match l {
                Line::Name(n, 1) => Line::Name(n.clone(), 1),
                _ => Line::Auto,
            };
            let first = lines[0].clone();
            let get = |i: usize| lines.get(i).cloned();
            let order: Vec<(Property, Line)> = match name {
                "grid-row" => vec![(GridRowStart, first.clone()), (GridRowEnd, get(1).unwrap_or(same(&first)))],
                "grid-column" => vec![(GridColumnStart, first.clone()), (GridColumnEnd, get(1).unwrap_or(same(&first)))],
                // row-start / column-start / row-end / column-end. The end of the columns copies the start of the columns.
                _ => {
                    let column = get(1).unwrap_or(same(&first));
                    let column_end = get(3).unwrap_or(same(&column));
                    vec![(GridRowStart, first.clone()), (GridColumnStart, column), (GridRowEnd, get(2).unwrap_or(same(&first))), (GridColumnEnd, column_end)]
                }
            };
            for (property, l) in order {
                emit(property, line_value(l, &mut keep));
            }
            true
        }
        _ => false,
    }
}

fn line_value(line: Line, keep: &mut dyn FnMut(Grid) -> Value) -> Value {
    match line {
        Line::Auto => Value::Keyword(Keyword::Auto),
        l => keep(Grid::Line(l)),
    }
}

/// `none`, or a track list. `Some(None)` is `none`.
fn template(tokens: &[Token]) -> Option<Option<Grid>> {
    if let [Token::Ident(w)] = tokens
        && w.eq_ignore_ascii_case("none")
    {
        return Some(None);
    }
    if let [Token::Ident(w), rest @ ..] = tokens
        && w.eq_ignore_ascii_case("subgrid")
    {
        return sub_names(rest).map(|names| Some(Grid::Tracks(std::iter::once(Part::Subgrid).chain(names).collect())));
    }
    let mut at = 0;
    let (parts, auto) = track_list(tokens, &mut at, false)?;
    // An auto repeat needs all the other tracks to be fixed.
    if auto && !fixed_only(&parts) {
        return None;
    }
    (at == tokens.len() && parts.iter().any(|p| !matches!(p, Part::Names(_)))).then_some(Some(Grid::Tracks(parts)))
}

/// The names after `subgrid`: one list for each line, also in a `repeat()`.
fn sub_names(mut tokens: &[Token]) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    let mut auto = false;
    while let Some(first) = tokens.first() {
        let end = tokens.iter().position(|t| *t == if *first == Token::OpenSquare { Token::CloseSquare } else { Token::CloseParen })?;
        match first {
            Token::OpenSquare => parts.extend(track_list(&tokens[..=end], &mut 0, false)?.0),
            Token::Function(f) if f.eq_ignore_ascii_case("repeat") => {
                let count = match tokens.get(1)? {
                    Token::Number { value, is_int: true } if *value >= 1.0 => Count::Times(value.min(MAX_TRACKS as f32) as u32),
                    Token::Ident(w) if w.eq_ignore_ascii_case("auto-fill") && !std::mem::replace(&mut auto, true) => Count::Fill,
                    _ => return None,
                };
                let inner = tokens.get(3..end).filter(|l| l.first() == Some(&Token::OpenSquare) && tokens[2] == Token::Comma)?;
                parts.push(Part::Repeat(count, sub_names(inner)?));
            }
            _ => return None,
        }
        tokens = &tokens[end + 1..];
    }
    Some(parts)
}

/// The rows of the areas form of `grid-template`: `[names]? "string" size? [names]?`, again and again. Gives the row tracks
/// (`auto` where a string has no size) and the strings.
fn area_rows<'a>(tokens: &[Token<'a>]) -> Option<(Vec<Part>, Vec<Token<'a>>)> {
    let (mut parts, mut strings, mut at) = (Vec::new(), Vec::new(), 0);
    while at < tokens.len() {
        let mut names = Vec::new();
        if tokens[at] == Token::OpenSquare {
            let end = tokens[at..].iter().position(|t| *t == Token::CloseSquare)? + at;
            names = track_list(&tokens[at..=end], &mut 0, false)?.0;
            at = end + 1;
        }
        // Names after the last row and before the next are one list.
        if let ([Part::Names(n)], Some(Part::Names(prev))) = (names.as_slice(), parts.last_mut()) {
            *prev = prev.iter().chain(n.iter()).cloned().collect();
        } else {
            parts.extend(names);
        }
        let Token::String(_) = tokens.get(at)? else { return None };
        strings.push(tokens[at].clone());
        at += 1;
        let size = match tokens.get(at) {
            Some(Token::String(_) | Token::OpenSquare) | Option::None => Track { min: Bound::Auto, max: Bound::Auto },
            _ => track_size(tokens, &mut at)?,
        };
        parts.push(Part::Track(size));
        if tokens.get(at) == Some(&Token::OpenSquare) {
            let end = tokens[at..].iter().position(|t| *t == Token::CloseSquare)? + at;
            parts.extend(track_list(&tokens[at..=end], &mut 0, false)?.0);
            at = end + 1;
        }
    }
    Some((parts, strings))
}

fn auto_tracks(tokens: &[Token]) -> Option<Vec<Part>> {
    let mut at = 0;
    let mut list = Vec::new();
    while at < tokens.len() {
        list.push(Part::Track(track_size(tokens, &mut at)?));
    }
    // `auto` alone is the starting value: the caller gets an empty list for it.
    if list == [Part::Track(Track { min: Bound::Auto, max: Bound::Auto })] {
        return Some(Vec::new());
    }
    (!list.is_empty()).then_some(list)
}

/// A track list from `at`. `inner`: inside a `repeat()`, where no other `repeat()` goes. Gives the parts and if an auto
/// repeat is in them. Stops before a `)`.
fn track_list(tokens: &[Token], at: &mut usize, inner: bool) -> Option<(Vec<Part>, bool)> {
    let mut parts: Vec<Part> = Vec::new();
    let mut auto = false;
    while let Some(token) = tokens.get(*at) {
        match token {
            Token::OpenSquare => {
                *at += 1;
                let mut names = Vec::new();
                loop {
                    match tokens.get(*at)? {
                        Token::Ident(n) if !is_reserved(n) => names.push(n.as_ref().into()),
                        Token::CloseSquare => break,
                        _ => return None,
                    }
                    *at += 1;
                }
                *at += 1;
                // Two lists of names in a row are one.
                if let Some(Part::Names(prev)) = parts.last_mut() {
                    let mut all = prev.to_vec();
                    all.extend(names);
                    *prev = all.into();
                } else {
                    parts.push(Part::Names(names.into()));
                }
            }
            Token::CloseParen if inner => break,
            Token::Function(f) if f.eq_ignore_ascii_case("repeat") && !inner => {
                *at += 1;
                let count = match tokens.get(*at)? {
                    Token::Number { value, is_int: true } if *value >= 1.0 => Count::Times(value.min(MAX_TRACKS as f32) as u32),
                    Token::Ident(w) if w.eq_ignore_ascii_case("auto-fill") => Count::Fill,
                    Token::Ident(w) if w.eq_ignore_ascii_case("auto-fit") => Count::Fit,
                    _ => return None,
                };
                *at += 1;
                if tokens.get(*at)? != &Token::Comma {
                    return None;
                }
                *at += 1;
                let (list, _) = track_list(tokens, at, true)?;
                if tokens.get(*at)? != &Token::CloseParen {
                    return None;
                }
                *at += 1;
                if !list.iter().any(|p| matches!(p, Part::Track(_))) {
                    return None;
                }
                if matches!(count, Count::Fill | Count::Fit) {
                    // An auto repeat: the tracks inside are fixed, and there is only one.
                    if auto || !fixed_only(&list) {
                        return None;
                    }
                    auto = true;
                }
                parts.push(Part::Repeat(count, list));
            }
            _ => parts.push(Part::Track(track_size(tokens, at)?)),
        }
    }
    Some((parts, auto))
}

/// Is every track fixed (standard 7.2.3.2: a length or a percent on one side, and no `fr` or `fit-content()` alone)? A `repeat(<int>)` inside counts by its tracks.
fn fixed_only(parts: &[Part]) -> bool {
    parts.iter().all(|p| match p {
        Part::Names(_) => true,
        // A length at the start (`minmax(100px, 1fr)` is fixed), or at the end with no flexible start.
        Part::Track(t) => matches!(t.min, Bound::Len(_)) || (matches!(t.max, Bound::Len(_)) && !matches!(t.min, Bound::Fr(_) | Bound::Fit(_))),
        Part::Repeat(_, inner) => fixed_only(inner),
        Part::Subgrid => false,
    })
}

/// Words that a name of a line or an area cannot be.
fn is_reserved(name: &str) -> bool {
    ["span", "auto", "inherit", "initial", "unset", "default"].iter().any(|w| name.eq_ignore_ascii_case(w))
}

/// One track size: a breadth, `minmax(a, b)` or `fit-content(L)`.
fn track_size(tokens: &[Token], at: &mut usize) -> Option<Track> {
    let token = tokens.get(*at)?;
    *at += 1;
    match token {
        Token::Function(f) if f.eq_ignore_ascii_case("minmax") => {
            let min = breadth(tokens.get(*at)?)?;
            *at += 1;
            if tokens.get(*at)? != &Token::Comma {
                return None;
            }
            *at += 1;
            let max = breadth(tokens.get(*at)?)?;
            *at += 1;
            if tokens.get(*at)? != &Token::CloseParen {
                return None;
            }
            *at += 1;
            // The start side takes no `fr`.
            (!matches!(min, Bound::Fr(_))).then_some(Track { min, max })
        }
        Token::Function(f) if f.eq_ignore_ascii_case("fit-content") => {
            let Bound::Len(l) = breadth(tokens.get(*at)?)? else { return None };
            *at += 1;
            if tokens.get(*at)? != &Token::CloseParen {
                return None;
            }
            *at += 1;
            Some(Track { min: Bound::Auto, max: Bound::Fit(l) })
        }
        t => match breadth(t)? {
            Bound::Fr(x) => Some(Track { min: Bound::Auto, max: Bound::Fr(x) }),
            b => Some(Track { min: b, max: b }),
        },
    }
}

fn breadth(token: &Token) -> Option<Bound> {
    Some(match token {
        Token::Ident(w) if w.eq_ignore_ascii_case("auto") => Bound::Auto,
        Token::Ident(w) if w.eq_ignore_ascii_case("min-content") => Bound::MinContent,
        Token::Ident(w) if w.eq_ignore_ascii_case("max-content") => Bound::MaxContent,
        Token::Number { value: 0.0, .. } => Bound::Len(Length::Px(0.0)),
        Token::Percentage(p) if *p >= 0.0 => Bound::Len(Length::Percent(*p)),
        Token::Dimension { value, unit, .. } if unit == KEPT => Bound::Len(Length::Calc(*value as u32)),
        Token::Dimension { value, unit, .. } if *value >= 0.0 && unit.eq_ignore_ascii_case("fr") => Bound::Fr(*value),
        Token::Dimension { value, unit, .. } if *value >= 0.0 => Bound::Len(length(*value, unit)?),
        _ => return None,
    })
}

fn auto_flow(tokens: &[Token]) -> Option<f32> {
    let (mut axis, mut dense) = (Option::None, false);
    for t in tokens {
        let Token::Ident(w) = t else { return None };
        match w.to_ascii_lowercase().as_str() {
            "row" if axis.is_none() => axis = Some(0.0),
            "column" if axis.is_none() => axis = Some(FLOW_COLUMN),
            "dense" if !dense => dense = true,
            _ => return None,
        }
    }
    (!tokens.is_empty()).then(|| axis.unwrap_or(0.0) + if dense { FLOW_DENSE } else { 0.0 })
}

/// One line: `auto`, `3`, `-1`, `name`, `name 2`, `2 name`, `span 2`, `span name`, `span 2 name`, `span name 2`.
fn line(tokens: &[Token]) -> Option<Line> {
    let mut span = false;
    let (mut int, mut name): (Option<i32>, Option<Box<str>>) = (Option::None, Option::None);
    for t in tokens {
        match t {
            Token::Ident(w) if w.eq_ignore_ascii_case("span") && !span && int.is_none() && name.is_none() => span = true,
            Token::Ident(w) if w.eq_ignore_ascii_case("auto") && tokens.len() == 1 => return Some(Line::Auto),
            Token::Ident(w) if !is_reserved(w) && name.is_none() => name = Some(w.as_ref().into()),
            Token::Number { value, is_int: true } if int.is_none() && *value != 0.0 && value.abs() < 1e9 => int = Some(*value as i32),
            _ => return None,
        }
    }
    if span {
        // A span is at least 1, and takes no sign.
        let n = int.unwrap_or(1);
        return (n >= 1 && (int.is_some() || name.is_some())).then_some(Line::Span(name, n as u32));
    }
    match (int, name) {
        (Some(n), None) => Some(Line::Num(n)),
        (n, Some(name)) => Some(Line::Name(name, n.unwrap_or(1))),
        _ => Option::None,
    }
}

/// `none`, or strings. `Some(None)` is `none`.
fn areas(tokens: &[Token]) -> Option<Option<Areas>> {
    if let [Token::Ident(w)] = tokens {
        return w.eq_ignore_ascii_case("none").then_some(None);
    }
    let mut cells: Vec<Option<&str>> = Vec::new();
    let (mut rows, mut columns) = (0u32, 0usize);
    for t in tokens {
        let Token::String(row) = t else { return None };
        let before = cells.len();
        for word in row.split_ascii_whitespace() {
            if word.bytes().all(|b| b == b'.') {
                cells.push(Option::None);
            } else if word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80) {
                cells.push(Some(word));
            } else {
                return None;
            }
        }
        let n = cells.len() - before;
        if n == 0 || (rows > 0 && n != columns) || rows as usize >= MAX_TRACKS {
            return None;
        }
        columns = n;
        rows += 1;
    }
    if rows == 0 || columns > MAX_TRACKS {
        return None;
    }
    // The box of each name: [row start, row end, column start, column end], and how many cells it has.
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut found: Vec<(&str, [u32; 4], u32)> = Vec::new();
    for (i, cell) in cells.iter().enumerate() {
        let Some(name) = cell else { continue };
        let (r, c) = ((i / columns) as u32, (i % columns) as u32);
        let at = *index.entry(name).or_insert_with(|| {
            found.push((name, [r, r, c, c], 0));
            found.len() - 1
        });
        let (_, b, n) = &mut found[at];
        b[0] = b[0].min(r);
        b[1] = b[1].max(r);
        b[2] = b[2].min(c);
        b[3] = b[3].max(c);
        *n += 1;
    }
    // Each area is a rectangle with no hole: its cells are all its box.
    let mut names = Vec::with_capacity(found.len());
    for (name, b, n) in found {
        if n != (b[1] - b[0] + 1) * (b[3] - b[2] + 1) {
            return None;
        }
        names.push((name.into(), [b[0] + 1, b[1] + 2, b[2] + 1, b[3] + 2]));
    }
    Some(Some(Areas { rows, columns: columns as u32, names }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::parse_declaration;

    fn read(name: &str, value: &str) -> (Vec<(Property, Value)>, Side) {
        let (mut side, mut out) = (Side::default(), Vec::new());
        parse_declaration(name, value, false, &mut side, &mut out);
        (out.into_iter().map(|d| (d.property, d.value)).collect(), side)
    }

    fn tracks(value: &str) -> Option<Vec<Part>> {
        let (out, side) = read("grid-template-columns", value);
        match out.first()?.1 {
            Value::Grid(i) => match &side.grids[i as usize] {
                Grid::Tracks(t) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    fn px(v: f32) -> Bound {
        Bound::Len(Length::Px(v))
    }

    fn t(min: Bound, max: Bound) -> Part {
        Part::Track(Track { min, max })
    }

    #[test]
    fn track_sizes() {
        assert_eq!(tracks("100px 1fr auto"), Some(vec![t(px(100.0), px(100.0)), t(Bound::Auto, Bound::Fr(1.0)), t(Bound::Auto, Bound::Auto)]));
        assert_eq!(tracks("minmax(10px, 2fr) 50% min-content max-content 0"), Some(vec![t(px(10.0), Bound::Fr(2.0)), t(Bound::Len(Length::Percent(50.0)), Bound::Len(Length::Percent(50.0))), t(Bound::MinContent, Bound::MinContent), t(Bound::MaxContent, Bound::MaxContent), t(px(0.0), px(0.0))]));
        assert_eq!(tracks("fit-content(30px)"), Some(vec![t(Bound::Auto, Bound::Fit(Length::Px(30.0)))]));
        // Fixed units are pixels already. `em` waits for the cascade.
        assert_eq!(tracks("1in 2em"), Some(vec![t(px(96.0), px(96.0)), t(Bound::Len(Length::Em(2.0)), Bound::Len(Length::Em(2.0)))]));
        let (out, _) = read("grid-template-columns", "none");
        assert_eq!(out, vec![(Property::GridTemplateColumns, Value::Keyword(Keyword::None))]);
        for bad in ["", "1", "-1px", "-1fr", "minmax(1fr, 2px)", "minmax(1px)", "fit-content(1fr)", "fit-content(auto)", "repeat(0, 1px)", "repeat(2)", "calc(1px + 1)", "calc(1px+1px)", "subgrid 1px", "subgrid repeat(auto-fit, [a])", "none 1px", "[a]", "1px 2px 3", "minmax(1px, 2px", "repeat(auto-fill, 1fr)", "repeat(auto-fill, auto)", "repeat(auto-fill, 1px) repeat(auto-fit, 1px)", "1fr repeat(auto-fill, 1px)", "repeat(2, repeat(2, 1px))", "repeat(2, [a])"] {
            assert_eq!(tracks(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_and_repeats() {
        let names = |n: &[&str]| Part::Names(n.iter().map(|&s| s.into()).collect());
        assert_eq!(tracks("[a b] 1fr [c] [d] 2fr [e]"), Some(vec![names(&["a", "b"]), t(Bound::Auto, Bound::Fr(1.0)), names(&["c", "d"]), t(Bound::Auto, Bound::Fr(2.0)), names(&["e"])]));
        assert_eq!(tracks("repeat(3, [x] 10px 1fr)"), Some(vec![Part::Repeat(Count::Times(3), vec![names(&["x"]), t(px(10.0), px(10.0)), t(Bound::Auto, Bound::Fr(1.0))])]));
        assert_eq!(tracks("10px repeat(auto-fill, minmax(50px, 100px))"), Some(vec![t(px(10.0), px(10.0)), Part::Repeat(Count::Fill, vec![t(px(50.0), px(100.0))])]));
        assert_eq!(tracks("repeat(AUTO-FIT, 5px)"), Some(vec![Part::Repeat(Count::Fit, vec![t(px(5.0), px(5.0))])]));
        // A count over the limit stops at the limit.
        assert_eq!(tracks("repeat(99999999, 1px)"), Some(vec![Part::Repeat(Count::Times(MAX_TRACKS as u32), vec![t(px(1.0), px(1.0))])]));
        // `span` and `auto` are not names.
        assert_eq!(tracks("[span] 1px"), None);
    }

    #[test]
    fn auto_tracks_and_flow() {
        let (out, side) = read("grid-auto-rows", "10px minmax(1px, auto)");
        assert_eq!(out, vec![(Property::GridAutoRows, Value::Grid(0))]);
        assert_eq!(side.grids[0], Grid::Tracks(vec![t(px(10.0), px(10.0)), t(px(1.0), Bound::Auto)]));
        assert_eq!(read("grid-auto-columns", "auto").0, vec![(Property::GridAutoColumns, Value::Keyword(Keyword::Auto))]);
        assert_eq!(read("grid-auto-columns", "repeat(2, 1px)").0, vec![]);
        assert_eq!(read("grid-auto-columns", "[a] 1px").0, vec![]);
        let flow = |v| read("grid-auto-flow", v).0.first().map(|p| p.1);
        assert_eq!(flow("row"), Some(Value::Number(0.0)));
        assert_eq!(flow("column"), Some(Value::Number(FLOW_COLUMN)));
        assert_eq!(flow("dense"), Some(Value::Number(FLOW_DENSE)));
        assert_eq!(flow("dense column"), Some(Value::Number(FLOW_COLUMN + FLOW_DENSE)));
        assert_eq!(flow("row dense"), Some(Value::Number(FLOW_DENSE)));
        for bad in ["", "row column", "dense dense", "auto", "1"] {
            assert_eq!(flow(bad), None, "{bad}");
        }
    }

    fn lines(name: &str, value: &str) -> Vec<(Property, Option<Line>)> {
        let (out, side) = read(name, value);
        out.into_iter()
            .map(|(p, v)| match v {
                Value::Keyword(Keyword::Auto) => (p, Some(Line::Auto)),
                Value::Grid(i) => match &side.grids[i as usize] {
                    Grid::Line(l) => (p, Some(l.clone())),
                    _ => (p, Option::None),
                },
                _ => (p, Option::None),
            })
            .collect()
    }

    #[test]
    fn line_placement() {
        use Property::*;
        let one = |v| lines("grid-row-start", v).into_iter().next().and_then(|x| x.1);
        assert_eq!(one("auto"), Some(Line::Auto));
        assert_eq!(one("3"), Some(Line::Num(3)));
        assert_eq!(one("-2"), Some(Line::Num(-2)));
        assert_eq!(one("span 2"), Some(Line::Span(Option::None, 2)));
        assert_eq!(one("span"), Option::None);
        assert_eq!(one("span a"), Some(Line::Span(Some("a".into()), 1)));
        assert_eq!(one("span a 3"), Some(Line::Span(Some("a".into()), 3)));
        assert_eq!(one("3 span"), None);
        assert_eq!(one("a"), Some(Line::Name("a".into(), 1)));
        assert_eq!(one("2 a"), Some(Line::Name("a".into(), 2)));
        assert_eq!(one("a -1"), Some(Line::Name("a".into(), -1)));
        for bad in ["0", "span 0", "span -1", "1.5", "a b", "1px", "span span", "2 3"] {
            assert_eq!(one(bad), None, "{bad}");
        }
        let l = |n| Some(Line::Num(n));
        assert_eq!(lines("grid-column", "2 / span 3"), vec![(GridColumnStart, l(2)), (GridColumnEnd, Some(Line::Span(Option::None, 3)))]);
        assert_eq!(lines("grid-row", "2"), vec![(GridRowStart, l(2)), (GridRowEnd, Some(Line::Auto))]);
        // A name alone is both lines.
        let n = Some(Line::Name("a".into(), 1));
        assert_eq!(lines("grid-row", "a"), vec![(GridRowStart, n.clone()), (GridRowEnd, n.clone())]);
        assert_eq!(lines("grid-area", "a"), vec![(GridRowStart, n.clone()), (GridColumnStart, n.clone()), (GridRowEnd, n.clone()), (GridColumnEnd, n.clone())]);
        assert_eq!(
            lines("grid-area", "1 / 2 / 3 / 4"),
            vec![(GridRowStart, l(1)), (GridColumnStart, l(2)), (GridRowEnd, l(3)), (GridColumnEnd, l(4))]
        );
        assert_eq!(lines("grid-area", "1 / b"), vec![(GridRowStart, l(1)), (GridColumnStart, Some(Line::Name("b".into(), 1))), (GridRowEnd, Some(Line::Auto)), (GridColumnEnd, Some(Line::Name("b".into(), 1)))]);
        assert_eq!(lines("grid-area", "1 / 2 / 3 / 4 / 5"), vec![]);
        assert_eq!(lines("grid-row", "1 / 2 / 3"), vec![]);
        assert_eq!(lines("grid-row", "1 /"), vec![]);
        assert_eq!(read("grid-row", "inherit").0, vec![(GridRowStart, Value::Inherit), (GridRowEnd, Value::Inherit)]);
        assert_eq!(read("grid-area", "initial").0.len(), 4);
    }

    #[test]
    fn the_template_shorthand_gives_rows_columns_and_no_areas() {
        use Property::*;
        let (out, side) = read("grid-template", "min-content 1fr / 12.25rem minmax(0, 1fr)");
        let props: Vec<Property> = out.iter().map(|d| d.0).collect();
        assert_eq!(props, [GridTemplateRows, GridTemplateColumns, GridTemplateAreas]);
        assert!(matches!(&side.grids[match out[1].1 { Value::Grid(i) => i as usize, _ => panic!() }], Grid::Tracks(t) if t.len() == 2));
        assert_eq!(out[2].1, Value::Keyword(Keyword::None));
        // `none`, rows only and a bad side: `none` gives three, the others none (the areas form is left out).
        assert_eq!(read("grid-template", "none").0.len(), 3);
        for bad in ["1fr", "1fr / ", "/ 1fr", "1fr / 1fr / 1fr", "foo / bar", "'a b' 'c' / 1fr", "'a' 1fr 1fr / 1fr", "'a' / repeat(auto-fill, 10px)", "1fr 'a'"] {
            assert!(read("grid-template", bad).0.is_empty(), "{bad}");
        }
        assert_eq!(read("grid-template", "inherit").0.len(), 3);
    }

    #[test]
    fn the_template_shorthand_reads_area_strings() {
        use Property::*;
        let grid = |side: &Side, v: &Value| match v {
            Value::Grid(i) => side.grids[*i as usize].clone(),
            _ => panic!("{v:?}"),
        };
        // crates.io: one row of names, and the columns after the slash.
        let (out, side) = read("grid-template", "'logo search nav' / 1fr minmax(0, 600px) 1fr");
        assert_eq!(out.iter().map(|d| d.0).collect::<Vec<_>>(), [GridTemplateRows, GridTemplateColumns, GridTemplateAreas]);
        let auto = Part::Track(Track { min: Bound::Auto, max: Bound::Auto });
        assert_eq!(grid(&side, &out[0].1), Grid::Tracks(vec![auto.clone()]));
        assert!(matches!(grid(&side, &out[1].1), Grid::Tracks(t) if t.len() == 3));
        assert!(matches!(grid(&side, &out[2].1), Grid::Areas(a) if a.rows == 1 && a.columns == 3 && a.names.len() == 3));
        // A size after a string sizes its row, names go to the lines, and no slash gives no columns.
        let (out, side) = read("grid-template", "[top] 'a a' 40px [mid] 'b c' [end]");
        let names = |n: &[&str]| Part::Names(n.iter().map(|x| Box::from(*x)).collect());
        let px40 = Part::Track(Track { min: Bound::Len(Length::Px(40.0)), max: Bound::Len(Length::Px(40.0)) });
        assert_eq!(grid(&side, &out[0].1), Grid::Tracks(vec![names(&["top"]), px40, names(&["mid"]), auto, names(&["end"])]));
        assert_eq!(out[1].1, Value::Keyword(Keyword::None));
        assert!(matches!(grid(&side, &out[2].1), Grid::Areas(a) if a.rows == 2 && a.columns == 2));
    }

    #[test]
    fn areas_need_rectangles() {
        let a = |v| {
            let (out, side) = read("grid-template-areas", v);
            match out.first()?.1 {
                Value::Grid(i) => match &side.grids[i as usize] {
                    Grid::Areas(a) => Some(a.clone()),
                    _ => None,
                },
                _ => None,
            }
        };
        let got = a("'h h h' 'n . m' 'n f f'").unwrap();
        assert_eq!((got.rows, got.columns), (3, 3));
        let find = |n: &str| got.names.iter().find(|x| &*x.0 == n).unwrap().1;
        assert_eq!(find("h"), [1, 2, 1, 4]);
        assert_eq!(find("n"), [2, 4, 1, 2]);
        assert_eq!(find("m"), [2, 3, 3, 4]);
        assert_eq!(find("f"), [3, 4, 2, 4]);
        // `...` is one empty cell. An L shape, a hole, rows of different length, no cell: not good.
        assert!(a("'a ...' 'b b'").is_some());
        for bad in ["'a a' 'a b' 'b b'", "'a a a' 'a . a'", "'a b' 'a'", "''", "'a' x", "'a$'", "1"] {
            assert!(a(bad).is_none(), "{bad}");
        }
        assert_eq!(read("grid-template-areas", "none").0, vec![(Property::GridTemplateAreas, Value::Keyword(Keyword::None))]);
    }

    #[test]
    fn a_kept_list_is_kept_once() {
        let mut kept = Kept::default();
        let a = Grid::Tracks(vec![t(px(1.0), px(1.0))]);
        let b = Grid::Tracks(vec![t(px(2.0), px(2.0))]);
        assert_eq!((kept.keep(a.clone()), kept.keep(b.clone()), kept.keep(a), kept.keep(b)), (0, 1, 0, 1));
    }

    #[test]
    fn random_input_never_panics() {
        let alphabet: Vec<char> = "ab1.0%-/ (),[]\"frspan autominmaxrepeat".chars().collect();
        let names = ["grid-template-columns", "grid-template-areas", "grid-area", "grid-row", "grid-auto-flow", "grid-auto-rows"];
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = next() % 24;
            let text: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            let mut out = Vec::new();
            let _ = parse_declaration(names[(next() % names.len() as u64) as usize], &text, false, &mut Side::default(), &mut out);
        }
    }
}
