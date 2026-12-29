//! The CSS parser: turn tokens into rules and declarations.
//!
//! ```text
//! p.big { margin: 10px !important; color: red }        a style rule
//! @media screen { p { color: red } }                    an at-rule with rules inside
//! @import "a.css";                                      an at-rule with no block
//! ```
//!
//! A style sheet is a list of rules. A rule is either:
//! - a style rule: a "prelude" (the selectors, `p.big`) and a block of declarations (`margin: 10px`), or
//! - an at-rule: it starts with `@`, then a name, a prelude, and a block or a `;`.
//!
//! This is CSS Syntax Level 3, section 5. It says exactly what to do with every kind of broken CSS.
//! That is why old pages with CSS errors look the same in all browsers: each browser throws away
//! the same broken piece, and keeps the rest.
//!
//! The error rules, in short:
//! - A declaration that is broken (no `:`, or no name) is skipped up to the next `;`. The ones before
//!   and after it are kept: `a { color: red; oops; margin: 0 }` keeps `color` and `margin`.
//! - A block that is not closed goes to the end of the style sheet, and its content is kept.
//! - A rule with no `{` at the end of the style sheet is thrown away.
//! - `;`, `)`, `]` and `}` inside a string, a url, or a nested block `(...)` `[...]` `{...}` do not end anything.
//!   The tokenizer already made strings and urls one token. The parser skips nested blocks as a whole.
//!
//! What we keep for later:
//! - The prelude of a rule and the value of a declaration stay as text: a slice of the style sheet.
//!   The selector parser (topic 3) and the value parser (topic 4) read them. This way the parser
//!   copies nothing, and it reads each token once.
//! - Names are lowercase. CSS names are not case sensitive, except custom properties (`--Name`).
//!
//! Left out:
//! - CSS nesting (a rule inside a style rule). The inner rule is skipped. Only a conditional rule with declarations in it is read:
//!   `a { @media (x) { color: red } }` gives the rule `@media (x) { a { color: red } }` after the rule `a`.
//! - Nothing here knows what a property or an at-rule means. `@foo {}` is a good at-rule here.
//!
//! Comments compare Rust with JavaScript, because you know JS.

use std::borrow::Cow;

use crate::scan;
use crate::tokenizer::{Token, Tokens, tokenize};

/// A rule of a style sheet.
#[derive(Debug, PartialEq)]
pub enum Rule<'a> {
    // JS: like a TypeScript union of objects, each with its own fields.
    Style(StyleRule<'a>),
    At(AtRule<'a>),
}

/// `p.big { margin: 10px }`.
#[derive(Debug, PartialEq)]
pub struct StyleRule<'a> {
    /// The text before the `{`, without the spaces at the ends: `p.big`. Not parsed yet. A rule nested in a style rule has the
    /// selector that it means: `.a { &:hover { } }` gives `.a:hover`.
    pub prelude: Cow<'a, str>,
    body: Body<'a>,
    /// CSS nesting: what goes after the declarations. A lazy rule has none: a block with a `{` in it is read at once.
    pub nested: Option<Box<Nested<'a>>>,
}

/// The rules in the block of a style rule: the nested ones, and one for the declarations after each nested one.
#[derive(Debug, PartialEq)]
pub struct Nested<'a> {
    pub rules: Vec<Rule<'a>>,
    /// The text of the block from the first nested rule.
    pub text: &'a str,
}

/// The block of a style rule.
#[derive(Debug, PartialEq)]
enum Body<'a> {
    Parsed(Vec<Declaration<'a>>),
    /// Not read yet: the text between the `{` and the `}`, and where it starts in the style sheet.
    /// `motion`: a declaration of it may be a `transition` or an `animation` (`scan::Found::Rule`).
    Lazy { text: &'a str, start: usize, motion: bool },
}

impl<'a> StyleRule<'a> {
    /// The declarations. A lazy block is read now, each time that you ask: keep the result.
    pub fn declarations(&self) -> Cow<'_, [Declaration<'a>]> {
        match &self.body {
            Body::Parsed(list) => Cow::Borrowed(list),
            Body::Lazy { text, .. } => Cow::Owned(parse_block(text)),
        }
    }

    /// Where the block is in the text that was parsed (`parse_stylesheet_lazy`), when it is not read yet, and if a declaration of
    /// it may be a `transition` or an `animation`.
    pub fn lazy_block(&self) -> Option<(std::ops::Range<usize>, bool)> {
        match &self.body {
            Body::Lazy { text, start, motion } => Some((*start..*start + text.len(), *motion)),
            Body::Parsed(_) => None,
        }
    }
}

/// The block of a style rule, or of a conditional rule in one, while we read it.
struct Nest<'a> {
    parent: Cow<'a, str>,
    depth: usize,
    /// The rules that go after the rule of the block: the nested ones, and the declarations after a nested one.
    after: Vec<Rule<'a>>,
    late: Vec<Declaration<'a>>,
    /// The bytes from the first nested rule to the end of the block.
    span: (usize, usize),
}

impl<'a> Nest<'a> {
    fn new(parent: Cow<'a, str>, depth: usize) -> Nest<'a> {
        Nest { parent, depth, after: Vec::new(), late: Vec::new(), span: (0, 0) }
    }

    fn push(&mut self, rule: Rule<'a>, start: usize) {
        self.flush();
        if self.after.is_empty() {
            self.span.0 = start;
        }
        self.after.push(rule);
    }

    fn flush(&mut self) {
        if !self.late.is_empty() {
            self.after.push(Rule::Style(StyleRule { prelude: self.parent.clone(), body: Body::Parsed(std::mem::take(&mut self.late)), nested: None }));
        }
    }
}

/// The longest selector that a nested rule may get. Each `&` is a copy of the parent, so the length can double at each level.
const MAX_NESTED: usize = 1 << 14;

/// The selector that a nested rule means: `&` is the parent, and a selector with no `&` starts with one. `None` when it is empty or too
/// long. The parent goes in `:is()`, but not where its plain text means the same: a rule with plain text is found by its class.
fn nested_selector(parent: &str, child: &str) -> Option<String> {
    let mut depth = 0usize;
    let list = tokenize(parent).any(|t| {
        depth = if block_start(&t).is_some() { depth + 1 } else if block_end(&t).is_some() { depth.saturating_sub(1) } else { depth };
        depth == 0 && t == Token::Comma
    });
    let wrapped = format!(":is({parent})");
    let mut out = String::new();
    let mut one = |part: &str| {
        let part = part.trim_matches(SPACES);
        let mut tokens = tokenize(part);
        let mut spans = Vec::new();
        while let Some(s) = tokens.next_spanned() {
            spans.push(s);
        }
        let first = &spans.first()?.0;
        if !out.is_empty() {
            out.push(',');
        }
        let amp = |t: &Token<'_>| *t == Token::Delim('&');
        if matches!(first, Token::Delim('>' | '+' | '~')) || !spans.iter().any(|s| amp(&s.0)) {
            out.push_str(if list { &wrapped } else { parent });
            out.push(' ');
        }
        let mut done = 0;
        for (i, (token, start, end)) in spans.iter().enumerate() {
            if amp(token) {
                out.push_str(&part[done..*start]);
                // `&-x` is not the name of the parent with `-x` after it.
                let plain = i == 0 && !list && !matches!(spans.get(1), Some((Token::Ident(_) | Token::Function(_), ..)));
                out.push_str(if plain { parent } else { &wrapped });
                done = *end;
            }
        }
        out.push_str(&part[done..]);
        (out.len() <= MAX_NESTED).then_some(())
    };
    let (mut depth, mut from) = (0usize, 0);
    let mut tokens = tokenize(child);
    while let Some((t, start, end)) = tokens.next_spanned() {
        if block_start(&t).is_some() {
            depth += 1;
        } else if block_end(&t).is_some() {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && t == Token::Comma {
            one(&child[from..start])?;
            from = end;
        }
    }
    one(&child[from..])?;
    Some(out)
}

/// The declarations of the block of a style rule, from its text (what is between the `{` and the `}`).
pub fn parse_block(text: &str) -> Vec<Declaration<'_>> {
    Parser::new(text).declaration_list(true, usize::MAX).0
}

/// `@media screen { ... }` or `@import "a.css";`.
#[derive(Debug, PartialEq)]
pub struct AtRule<'a> {
    /// The name in lowercase, without the `@`: `media`.
    pub name: Cow<'a, str>,
    /// The text between the name and the block or the `;`, without the spaces at the ends: `screen`.
    pub prelude: &'a str,
    pub body: AtBody<'a>,
}

/// What is inside the `{ }` of an at-rule.
#[derive(Debug, PartialEq)]
pub enum AtBody<'a> {
    /// No block: the rule ended with `;`, or the style sheet ended.
    None,
    /// Rules, like in `@media` and `@supports`.
    Rules(Vec<Rule<'a>>),
    /// Declarations, like in `@font-face` and `@page`.
    Declarations(Vec<Declaration<'a>>),
    /// A block of an at-rule that we do not know. We read it and throw it away.
    Skipped,
}

/// `margin: 10px !important`.
#[derive(Debug, PartialEq, Clone)]
pub struct Declaration<'a> {
    /// The property name in lowercase: `margin`. A custom property (`--x`) keeps its letter case.
    pub name: Cow<'a, str>,
    /// The text after the `:`, without the spaces at the ends and without `!important`: `10px`. Not parsed yet.
    pub value: &'a str,
    pub important: bool,
}

/// Blocks inside blocks go this deep. Deeper ones are skipped. This protects us from a style sheet
/// like `@media{@media{@media{...` that would make the parser call itself until the stack is full.
const MAX_DEPTH: usize = 32;

/// Parse a style sheet.
pub fn parse_stylesheet(input: &str) -> Vec<Rule<'_>> {
    Parser::new(input).rule_list(false, 0)
}

/// Parse a style sheet, and do not read the blocks of the style rules: a rule keeps the text of its block (`StyleRule::lazy_block`).
/// The rules and the declarations are the same as `parse_stylesheet` gives. The parser finds the end of a block by its bytes
/// (`scan.rs`), and reads a rule with the tokenizer when it is not sure.
pub fn parse_stylesheet_lazy(input: &str) -> Vec<Rule<'_>> {
    let mut parser = Parser::new(input);
    parser.lazy = true;
    parser.rule_list(false, 0)
}

/// The bytes where the rules at the top of a style sheet start (also of a rule that is broken). The text can be cut there: the rules of the pieces are the rules
/// of the whole.
pub fn rule_starts(input: &str) -> Vec<usize> {
    let mut parser = Parser::new(input);
    parser.lazy = true;
    let mut starts = Vec::new();
    loop {
        match parser.peek() {
            None => return starts,
            Some(Token::Whitespace | Token::Cdo | Token::Cdc) => {
                parser.bump();
            }
            Some(token) => {
                let at = matches!(token, Token::AtKeyword(_));
                starts.push(parser.next_start());
                if at {
                    parser.at_rule(false, 0, None);
                } else {
                    parser.style_rule(false, 0, None);
                }
            }
        }
    }
}

/// Parse a list of declarations with no `{ }` around it: the `style="..."` attribute of an element.
pub fn parse_declarations(input: &str) -> Vec<Declaration<'_>> {
    Parser::new(input).declaration_list(false, usize::MAX).0
}

/// Like `parse_declarations`, but retains at most `cap` declarations. One extra valid declaration is parsed to detect
/// overflow, then discarded. The flag is `true` when the input held more than `cap`.
pub fn parse_declarations_capped(input: &str, cap: usize) -> (Vec<Declaration<'_>>, bool) {
    Parser::new(input).declaration_list(false, cap)
}

/// The top-level pieces of a value, as byte ranges: `1px solid rgb(1, 2, 3)` is three. A function or a block is one
/// piece, a string is one piece, and `/` and `,` are pieces of their own. Gives `None` when there are more than `cap`.
pub fn components(input: &str, cap: usize) -> Option<Vec<(usize, usize)>> {
    let mut p = Parser::new(input);
    let mut out = Vec::new();
    loop {
        p.skip_whitespace();
        let Some((token, start, mut end)) = p.bump() else { return Some(out) };
        if let Some(block) = block_start(&token) {
            end = p.skip_block(block);
        }
        if out.len() == cap {
            return None;
        }
        out.push((start, end));
    }
}

/// The three kinds of block.
#[derive(Clone, Copy, PartialEq)]
enum Block {
    Curly,
    Paren,
    Square,
}

/// A token, with the byte where it starts and the byte where it ends.
type Spanned<'a> = (Token<'a>, usize, usize);

/// What `Parser::declaration` found.
enum Read<'a> {
    Yes(Declaration<'a>),
    No,
    /// Not a declaration: the start of a nested rule.
    Rule,
}

struct Parser<'a> {
    input: &'a str,
    tokens: Tokens<'a>,
    peeked: Option<Spanned<'a>>,
    // The next token, when we have looked at it. JS: like `iterator.peek()`, which the tokenizer does not have.
    last_end: usize,
    // Where the last token that we read ends.
    stack: Vec<Block>,
    // Used by `skip_block`. It lives here, so that skipping many blocks does not allocate each time.
    lazy: bool,
    // Do not read the blocks of the style rules (`parse_stylesheet_lazy`).
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Parser<'a> {
        Parser { input, tokens: tokenize(input), peeked: None, last_end: 0, stack: Vec::new(), lazy: false }
    }

    // ---- Reading tokens ----

    /// Look at the next token, and do not read it.
    fn peek(&mut self) -> Option<&Token<'a>> {
        if self.peeked.is_none() {
            self.peeked = self.tokens.next_spanned();
        }
        self.peeked.as_ref().map(|(token, _, _)| token)
    }

    /// Read the next token.
    fn bump(&mut self) -> Option<Spanned<'a>> {
        self.peek();
        let spanned = self.peeked.take()?;
        self.last_end = spanned.2;
        Some(spanned)
    }

    /// Go on at byte `at`, after we found where a rule ends without reading its tokens.
    fn resume(&mut self, at: usize) {
        self.tokens.seek(at);
        self.peeked = None;
        self.last_end = at;
    }

    /// The byte where the next token starts. At the end, the length of the style sheet.
    fn next_start(&mut self) -> usize {
        self.peek();
        self.peeked.as_ref().map_or(self.input.len(), |(_, start, _)| *start)
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(Token::Whitespace)) {
            self.bump();
        }
    }

    /// Skip a block that we just started. `open` is its kind. We stop after the token that closes it,
    /// or at the end of the style sheet. Gives the byte where the block ends.
    /// Blocks inside it are skipped too. A `]` does not close a `(`: only the right closing token does.
    fn skip_block(&mut self, open: Block) -> usize {
        self.stack.clear();
        self.stack.push(open);
        // A list of the blocks that are open now, and not a function that calls itself: a style sheet with
        // 100,000 `(` in a row must not fill the stack.
        while let Some((token, _, end)) = self.bump() {
            if block_end(&token) == self.stack.last().copied() {
                self.stack.pop();
                if self.stack.is_empty() {
                    return end;
                }
            } else if let Some(inner) = block_start(&token) {
                self.stack.push(inner);
            }
        }
        self.last_end
    }

    // ---- Rules ----

    /// Parse rules until the end of the style sheet, or, when `nested`, until the `}` that closes the block we are in.
    fn rule_list(&mut self, nested: bool, depth: usize) -> Vec<Rule<'a>> {
        let mut rules = Vec::new();
        loop {
            match self.peek() {
                None => return rules,
                Some(Token::Whitespace) => {
                    self.bump();
                }
                Some(Token::Cdo | Token::Cdc) if !nested => {
                    // `<!--` and `-->` at the top are ignored. Old pages put CSS inside HTML comments.
                    self.bump();
                }
                Some(Token::CloseCurly) if nested => {
                    self.bump();
                    return rules;
                }
                Some(Token::AtKeyword(_)) => rules.extend(self.at_rule(nested, depth, None).map(Rule::At)),
                Some(_) => self.qualified_rule(nested, depth, &mut rules),
            }
        }
    }

    /// A style rule: the prelude up to `{`, and then the declarations. Adds it to `rules`. Adds nothing when the rule
    /// is broken.
    fn qualified_rule(&mut self, nested: bool, depth: usize, rules: &mut Vec<Rule<'a>>) {
        rules.extend(self.style_rule(nested, depth, None).map(Rule::Style));
    }

    /// `parent` is the selector of the style rule that we are in: then a `;` ends a
    /// rule with no block.
    fn style_rule(&mut self, nested: bool, depth: usize, parent: Option<&str>) -> Option<StyleRule<'a>> {
        let start = self.next_start();
        if self.lazy && depth < MAX_DEPTH && parent.is_none() {
            match scan::rule(self.input, start, nested) {
                scan::Found::Bail => {}
                scan::Found::Cut { at } => {
                    self.resume(at);
                    return None;
                }
                scan::Found::Rule { prelude_end, body_start, body_end, next, motion } => {
                    self.resume(next);
                    let prelude = self.input[start..prelude_end].trim_matches(SPACES);
                    let text = &self.input[body_start..body_end];
                    return (!prelude.is_empty()).then(|| StyleRule { prelude: prelude.into(), body: Body::Lazy { text, start: body_start, motion }, nested: None });
                }
            }
        }
        let mut end = start;
        loop {
            match self.peek() {
                None => return None,
                // The style sheet ended before the `{`. The standard says to throw the rule away.
                Some(Token::CloseCurly) if nested => return None,
                Some(Token::Semicolon) if parent.is_some() => return None,
                // The block that holds us ends. The rule is cut: we throw it away, and the caller reads the `}`.
                Some(Token::OpenCurly) => break,
                Some(_) => {
                    let (token, _, token_end) = self.bump()?;
                    end = match block_start(&token) {
                        Some(block) => self.skip_block(block),
                        None => token_end,
                    };
                }
            }
        }
        let prelude = self.input[start..end].trim_matches(SPACES);
        self.bump(); // The `{`.
        if depth >= MAX_DEPTH {
            self.skip_block(Block::Curly);
            return None;
        }
        let prelude = match parent {
            Some(parent) => nested_selector(parent, prelude).unwrap_or_default().into(),
            None => Cow::Borrowed(prelude),
        };
        if prelude.is_empty() {
            self.skip_block(Block::Curly);
            return None;
        }
        let mut nest = Nest::new(prelude, depth);
        let declarations = self.declarations_in(true, usize::MAX, Some(&mut nest)).0;
        nest.flush();
        let nested = (!nest.after.is_empty()).then(|| Box::new(Nested { rules: nest.after, text: &self.input[nest.span.0..nest.span.1] }));
        Some(StyleRule { prelude: nest.parent, body: Body::Parsed(declarations), nested })
    }

    /// An at-rule. We are at the `@name` token.
    /// In the block of the style rule `parent`, only a conditional rule is read. Its block has declarations: they go in a rule
    /// `parent { ... }`.
    fn at_rule(&mut self, nested: bool, depth: usize, parent: Option<&Cow<'a, str>>) -> Option<AtRule<'a>> {
        let (Token::AtKeyword(name), _, _) = self.bump()? else { return None };
        let name = lowercase(name);
        let start = self.next_start();
        let mut end = start;
        let has_block = loop {
            match self.peek() {
                None => break false,
                Some(Token::Semicolon) => {
                    self.bump();
                    break false;
                }
                Some(Token::CloseCurly) if nested => break false,
                // The `}` of the block that holds us. We do not read it.
                Some(Token::OpenCurly) => {
                    self.bump();
                    break true;
                }
                Some(_) => {
                    let (token, _, token_end) = self.bump()?;
                    end = match block_start(&token) {
                        Some(block) => self.skip_block(block),
                        None => token_end,
                    };
                }
            }
        };
        let prelude = self.input[start..end].trim_matches(SPACES);
        let body = if !has_block {
            AtBody::None
        } else if depth >= MAX_DEPTH {
            self.skip_block(Block::Curly);
            AtBody::Skipped
        } else if let Some(parent) = parent {
            if matches!(&*name, "media" | "supports" | "layer" | "container" | "scope" | "starting-style") {
                let mut nest = Nest::new(parent.clone(), depth + 1);
                let declarations = self.declarations_in(true, usize::MAX, Some(&mut nest)).0;
                nest.flush();
                let style = (!declarations.is_empty()).then(|| Rule::Style(StyleRule { prelude: nest.parent, body: Body::Parsed(declarations), nested: None }));
                AtBody::Rules(style.into_iter().chain(nest.after).collect())
            } else {
                self.skip_block(Block::Curly);
                AtBody::Skipped
            }
        } else {
            match &*name {
                "media" | "supports" | "layer" | "container" | "document" | "-moz-document" | "scope" | "starting-style" => AtBody::Rules(self.rule_list(true, depth + 1)),
                // The blocks in it name the letter shapes of a font: `@styleset { disambiguation: 2 }`.
                "font-feature-values" => AtBody::Rules(self.rule_list(true, depth + 1)),
                "annotation" | "character-variant" | "ornaments" | "styleset" | "stylistic" | "swash" => AtBody::Declarations(self.declaration_list(true, usize::MAX).0),
                n if n.ends_with("keyframes") => AtBody::Rules(self.rule_list(true, depth + 1)),
                "font-face" | "page" | "property" | "counter-style" | "viewport" | "-ms-viewport" | "font-palette-values" => AtBody::Declarations(self.declaration_list(true, usize::MAX).0),
                _ => {
                    self.skip_block(Block::Curly);
                    AtBody::Skipped
                }
            }
        };
        Some(AtRule { name, prelude, body })
    }

    // ---- Declarations ----

    /// Parse declarations until the end of the style sheet, or, when `nested`, until the `}` of our block.
    /// Retains at most `cap` declarations, with a flag when another valid declaration is found.
    fn declaration_list(&mut self, nested: bool, cap: usize) -> (Vec<Declaration<'a>>, bool) {
        self.declarations_in(nested, cap, None)
    }

    /// `declaration_list`. With `nest`, the block is the block of a style rule: the rules in it go there.
    fn declarations_in(&mut self, nested: bool, cap: usize, mut nest: Option<&mut Nest<'a>>) -> (Vec<Declaration<'a>>, bool) {
        let mut declarations = Vec::new();
        loop {
            match self.peek() {
                None => {
                    if let Some(nest) = nest {
                        nest.span.1 = self.input.len();
                    }
                    return (declarations, false);
                }
                Some(Token::Whitespace | Token::Semicolon) => {
                    self.bump();
                }
                Some(Token::CloseCurly) if nested => {
                    if let Some(nest) = nest {
                        nest.span.1 = self.next_start();
                    }
                    self.bump();
                    return (declarations, false);
                }
                Some(Token::AtKeyword(_)) => match &mut nest {
                    Some(nest) => {
                        let start = self.next_start();
                        if let Some(at) = self.at_rule(nested, nest.depth, Some(&nest.parent)) && matches!(at.body, AtBody::Rules(_)) {
                            nest.push(Rule::At(at), start);
                        }
                    }
                    None => self.skip_statement(nested, true),
                    // An at-rule inside a block: we do not use it. We skip it, with its block.
                },
                Some(Token::Ident(_)) => {
                    let start = self.next_start();
                    match self.declaration(nested, nest.is_some()) {
                        Read::Yes(d) => match &mut nest {
                            Some(nest) if !nest.after.is_empty() => nest.late.push(d),
                            _ if declarations.len() == cap => return (declarations, true),
                            _ => declarations.push(d),
                        },
                        Read::No => {}
                        Read::Rule => {
                            self.resume(start);
                            self.nested_rule(&mut nest);
                        }
                    }
                }
                // Something that cannot start a declaration. The standard says: skip to the next `;`. In the block of a style rule
                // it is a nested rule (`&:hover { ... }`).
                Some(_) if nest.is_some() => self.nested_rule(&mut nest),
                Some(_) => self.skip_statement(nested, false),
            }
        }
    }

    /// A rule in the block of a style rule: `&:hover { ... }`.
    fn nested_rule(&mut self, nest: &mut Option<&mut Nest<'a>>) {
        let Some(nest) = nest else { return };
        let start = self.next_start();
        if let Some(rule) = self.style_rule(true, nest.depth + 1, Some(&nest.parent)) {
            nest.push(Rule::Style(rule), start);
        }
    }

    /// `name: value`. We are at the name. Gives `No` and skips to the next `;` when it is broken. With `rules`, it can be a rule.
    fn declaration(&mut self, nested: bool, rules: bool) -> Read<'a> {
        let Some((Token::Ident(name), _, _)) = self.bump() else { return Read::No };
        self.skip_whitespace();
        if !matches!(self.peek(), Some(Token::Colon)) {
            if rules {
                return Read::Rule;
            }
            self.skip_statement(nested, false);
            return Read::No;
        }
        self.bump();
        let rules = rules && !name.starts_with("--");
        let Some((start, end, important)) = self.value(nested, rules) else { return Read::Rule };
        let name = if name.starts_with("--") { name } else { lowercase(name) };
        // The name of a custom property is case sensitive. The others are not.
        Read::Yes(Declaration { name, value: &self.input[start..end], important })
    }

    /// Read the value of a declaration: everything up to the next `;`, or the end of the block, or the end of the
    /// style sheet. Gives where it starts and ends, and if it ends with `!important`. With `rules`, a `{` gives `None`: it is the
    /// block of a rule (`a:hover { ... }`).
    fn value(&mut self, nested: bool, rules: bool) -> Option<(usize, usize, bool)> {
        let mut start = None;
        let mut end = 0;
        // `end` is where the last token that counts ends. White space does not count.
        let mut bang = None;
        // After a `!`: where the value ended before it. If `important` follows, the value ends there.
        let mut important = false;
        loop {
            match self.peek() {
                None | Some(Token::Semicolon) => break,
                Some(Token::CloseCurly) if nested => break,
                Some(Token::OpenCurly) if rules => return None,
                Some(Token::Whitespace) => {
                    self.bump();
                    continue;
                }
                Some(_) => {}
            }
            let Some((token, token_start, token_end)) = self.bump() else { break };
            start.get_or_insert(token_start);
            let before = end;
            end = token_end;
            if let Some(block) = block_start(&token) {
                // `(...)`, `[...]`, `{...}` or `name(...)`: one piece, whatever is inside.
                end = self.skip_block(block);
                bang = None;
                important = false;
                continue;
            }
            match token {
                Token::Delim('!') => {
                    bang = Some(before);
                    important = false;
                }
                Token::Ident(word) if bang.is_some() && !important && word.eq_ignore_ascii_case("important") => important = true,
                _ => {
                    bang = None;
                    important = false;
                }
            }
        }
        if important && let Some(before) = bang {
            end = before;
            // The `!important` is not part of the value.
        }
        Some((start.unwrap_or(end).min(end), end, important))
    }

    /// Skip tokens up to the next `;` (we do not read it), or up to the `}` of our block (we do not read it either),
    /// or up to the end. Blocks inside are skipped as a whole, so a `;` or `}` in them does not stop us.
    /// With `stop_after_block`, the end of a `{ }` block also ends the statement. This is for an at-rule.
    fn skip_statement(&mut self, nested: bool, stop_after_block: bool) {
        loop {
            match self.peek() {
                None | Some(Token::Semicolon) => return,
                Some(Token::CloseCurly) if nested => return,
                _ => {}
            }
            let Some((token, _, _)) = self.bump() else { return };
            if let Some(block) = block_start(&token) {
                self.skip_block(block);
                if stop_after_block && block == Block::Curly {
                    return;
                }
            }
        }
    }
}

/// The five spaces of CSS.
const SPACES: [char; 5] = [' ', '\t', '\n', '\r', '\x0C'];

/// The kind of block that this token opens. A function (`rgb(`) opens a parenthesis.
fn block_start(token: &Token<'_>) -> Option<Block> {
    match token {
        Token::OpenCurly => Some(Block::Curly),
        Token::OpenParen | Token::Function(_) => Some(Block::Paren),
        Token::OpenSquare => Some(Block::Square),
        _ => None,
    }
}

/// The kind of block that this token closes.
fn block_end(token: &Token<'_>) -> Option<Block> {
    match token {
        Token::CloseCurly => Some(Block::Curly),
        Token::CloseParen => Some(Block::Paren),
        Token::CloseSquare => Some(Block::Square),
        _ => None,
    }
}

/// A name in lowercase. A new `String` is made only when there is a capital letter.
fn lowercase(name: Cow<'_, str>) -> Cow<'_, str> {
    if name.bytes().any(|b| b.is_ascii_uppercase()) { Cow::Owned(name.to_ascii_lowercase()) } else { name }
}

#[cfg(test)]
// Only compiled for `cargo test`.
mod tests {
    use super::*;

    #[test]
    fn capped_declarations_stop_early() {
        let (list, more) = parse_declarations_capped("a:1;b:2;c:3", 3);
        assert_eq!((list.len(), more), (3, false));
        let (list, more) = parse_declarations_capped("a:1;b:2;c:3;d:4;e:5", 3);
        assert_eq!((list.len(), more), (3, true));
        let (list, more) = parse_declarations_capped("a:1;b:2", 0);
        assert_eq!((list.len(), more), (0, true));
        assert!(!parse_declarations_capped("", 0).1);
        assert!(!parse_declarations_capped(";;x;y", 0).1);
        // Same result as the unbounded parse when the cap is not reached.
        assert_eq!(parse_declarations_capped("a:1;b:rgb(1;2);--c:\"x;y\" !important", 9).0, parse_declarations("a:1;b:rgb(1;2);--c:\"x;y\" !important"));
    }

    #[test]
    fn components_split_at_the_top_level() {
        fn cut(t: &str, cap: usize) -> Option<Vec<&str>> {
            components(t, cap).map(|v| v.into_iter().map(|(a, b)| &t[a..b]).collect())
        }
        assert_eq!(cut("  1px  solid rgb(1, 2,3) ", 9), Some(vec!["1px", "solid", "rgb(1, 2,3)"]));
        assert_eq!(cut("2 / span 3, \"a b\"", 9), Some(vec!["2", "/", "span", "3", ",", "\"a b\""]));
        assert_eq!(cut("[a b] (c d) {e f} g", 9), Some(vec!["[a b]", "(c d)", "{e f}", "g"]));
        assert_eq!(cut("calc(1px + (2px * 3)) x", 9), Some(vec!["calc(1px + (2px * 3))", "x"]));
        assert_eq!(cut("a b c", 2), None);
        assert_eq!(cut("a b", 2), Some(vec!["a", "b"]));
        assert_eq!(cut("", 0), Some(vec![]));
        // An unclosed block ends at the end of the text.
        assert_eq!(cut("a rgb(1, 2", 9), Some(vec!["a", "rgb(1, 2"]));
    }

    /// The rules as one line of text, so that a test can compare it with a string.
    /// `p{color:red;margin:0!}` is a style rule. A `!` after a value means `!important`.
    fn show(rules: &[Rule<'_>]) -> String {
        rules
            .iter()
            .map(|rule| match rule {
                Rule::Style(r) => format!("{}{{{}}}", r.prelude, show_declarations(&r.declarations())),
                Rule::At(r) => {
                    let body = match &r.body {
                        AtBody::None => ";".to_string(),
                        AtBody::Rules(rules) => format!("{{{}}}", show(rules)),
                        AtBody::Declarations(d) => format!("{{{}}}", show_declarations(d)),
                        AtBody::Skipped => "{skipped}".to_string(),
                    };
                    format!("@{} {}{}", r.name, r.prelude, body)
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn show_declarations(declarations: &[Declaration<'_>]) -> String {
        declarations.iter().map(|d| format!("{}:{}{}", d.name, d.value, if d.important { "!" } else { "" })).collect::<Vec<_>>().join(";")
    }

    /// The style sheet as text. The lazy parser must give the same rules and declarations, so each test of the parser checks it too.
    fn sheet(input: &str) -> String {
        let eager = show(&parse_stylesheet(input));
        assert_eq!(show(&parse_stylesheet_lazy(input)), eager, "lazy parse of {input:?}");
        eager
    }

    #[test]
    fn reads_style_rules() {
        assert_eq!(sheet("p.big { margin: 10px 2em; color: red }"), "p.big{margin:10px 2em;color:red}");
        assert_eq!(sheet("a{} b{c:d}"), "a{} b{c:d}");
        assert_eq!(sheet("  /* c */ a , b > c {x:y}  "), "a , b > c{x:y}");
        // The prelude is the text as it is, with the spaces at the ends cut off. The selector parser reads it.
    }

    #[test]
    fn property_names_are_lowercase_but_custom_ones_keep_their_case() {
        assert_eq!(sheet("a{COLOR:Red;--Foo:Bar}"), "a{color:Red;--Foo:Bar}");
    }

    #[test]
    fn important() {
        assert_eq!(sheet("a{x:red!important}"), "a{x:red!}");
        assert_eq!(sheet("a{x:red ! important}"), "a{x:red!}");
        assert_eq!(sheet("a{x:red !IMPORTANT ;y:1}"), "a{x:red!;y:1}");
        assert_eq!(sheet("a{x:red !important z}"), "a{x:red !important z}");
        // `important` must be the last token.
        assert_eq!(sheet("a{x:!important}"), "a{x:!}");
        assert_eq!(sheet("a{x:red !important !important}"), "a{x:red !important!}");
        assert_eq!(sheet("a{x:red !imp}"), "a{x:red !imp}");
        assert_eq!(sheet("a{x:red!}"), "a{x:red!}");
        // That last `!` is a plain `!` in the value, and not a flag. The text only looks like the flag.
    }

    #[test]
    fn broken_declarations_are_skipped_and_the_others_are_kept() {
        assert_eq!(sheet("a{color:red;oops;margin:0}"), "a{color:red;margin:0}");
        assert_eq!(sheet("a{color:red;;;margin:0}"), "a{color:red;margin:0}");
        assert_eq!(sheet("a{:red;margin:0}"), "a{margin:0}");
        assert_eq!(sheet("a{1x:y;margin:0}"), "a{margin:0}");
        assert_eq!(sheet("a{color red;margin:0}"), "a{margin:0}");
        assert_eq!(sheet("a{color:red margin:0}"), "a{color:red margin:0}");
        // No `;` between them: this is one declaration with a long value. The value parser will reject it.
    }

    #[test]
    fn a_block_that_is_not_closed_keeps_its_content() {
        assert_eq!(sheet("a{color:red"), "a{color:red}");
        assert_eq!(sheet("a{color:red;"), "a{color:red}");
        assert_eq!(sheet("a{b:c} d{e:f"), "a{b:c} d{e:f}");
    }

    #[test]
    fn a_rule_with_no_block_is_dropped() {
        assert_eq!(sheet("a b"), "");
        assert_eq!(sheet("a{b:c} d e"), "a{b:c}");
        assert_eq!(sheet("{a:b}"), "");
        // No prelude: no rule.
    }

    #[test]
    fn strings_urls_and_blocks_hide_their_semicolons_and_braces() {
        assert_eq!(sheet("a{content:\";}\";x:y}"), "a{content:\";}\";x:y}");
        assert_eq!(sheet("a{background:url(a;b}c);x:y}"), "a{background:url(a;b}c);x:y}");
        assert_eq!(sheet("a{x:(1;2);y:z}"), "a{x:(1;2);y:z}");
        assert_eq!(sheet("a{x:[1;2];y:z}"), "a{x:[1;2];y:z}");
        assert_eq!(sheet("a{x:f(1;2);y:z}"), "a{x:f(1;2);y:z}");
        assert_eq!(sheet("a[title=\"{\"]{x:y}"), "a[title=\"{\"]{x:y}");
        assert_eq!(sheet("a[b={]{x:y}"), "");
        // The `{` inside the `[` opens a block. The `]` after it cannot close the `[` while that block is open.
        // Then the `}` closes the block, and the `[` is still open at the end of the style sheet. So there is no rule.
    }

    #[test]
    fn a_closing_token_of_the_wrong_kind_does_not_close_a_block() {
        assert_eq!(sheet("a{x:(1]2);y:z}"), "a{x:(1]2);y:z}");
        assert_eq!(sheet("a{x:(1}2);y:z}"), "a{x:(1}2);y:z}");
    }

    #[test]
    fn custom_properties_can_hold_blocks() {
        assert_eq!(sheet("a{--x: { a: b };--y:;z:1}"), "a{--x:{ a: b };--y:;z:1}");
    }

    #[test]
    fn broken_junk_inside_a_block_is_skipped_to_the_next_semicolon() {
        assert_eq!(sheet("a{ ] ; x:y}"), "a{x:y}");
        assert_eq!(sheet("a{ {x:y} ; z:1}"), "a{z:1}");
        // A `{ }` block with no name in front is junk. We skip it whole.
        assert_eq!(sheet("a{ b {c:d} e:f}"), "a{}");
        // `b {c:d} e:f` has no `;`: one broken statement. (CSS nesting will change this later.)
    }

    #[test]
    fn at_rules_without_a_block() {
        assert_eq!(sheet("@import \"a.css\"; a{b:c}"), "@import \"a.css\"; a{b:c}");
        assert_eq!(sheet("@charset \"utf-8\";"), "@charset \"utf-8\";");
        assert_eq!(sheet("@import url(a.css) screen"), "@import url(a.css) screen;");
        // The style sheet ended: the at-rule is complete. The standard says so.
        assert_eq!(sheet("@layer a, b;"), "@layer a, b;");
        assert_eq!(sheet("@IMPORT 'a';"), "@import 'a';");
    }

    #[test]
    fn at_rules_with_rules_inside() {
        assert_eq!(sheet("@media screen and (min-width:10px){a{b:c} d{e:f}} g{h:i}"), "@media screen and (min-width:10px){a{b:c} d{e:f}} g{h:i}");
        assert_eq!(sheet("@media print{@media screen{a{b:c}}}"), "@media print{@media screen{a{b:c}}}");
        assert_eq!(sheet("@keyframes x{from{a:b}50%{a:c}to{a:d}}"), "@keyframes x{from{a:b} 50%{a:c} to{a:d}}");
        assert_eq!(sheet("@-webkit-keyframes x{from{a:b}}"), "@-webkit-keyframes x{from{a:b}}");
        assert_eq!(sheet("@media screen{a{b:c}"), "@media screen{a{b:c}}");
        // The block is not closed. The rules in it are kept.
    }

    #[test]
    fn at_rules_with_declarations_inside() {
        assert_eq!(sheet("@font-face{font-family:x;src:url(a.woff)}"), "@font-face {font-family:x;src:url(a.woff)}");
        assert_eq!(sheet("@page :first{margin:1cm}"), "@page :first{margin:1cm}");
    }

    #[test]
    fn unknown_at_rules_are_skipped_with_their_block() {
        assert_eq!(sheet("@foo bar{a{b:c}} x{y:z}"), "@foo bar{skipped} x{y:z}");
        assert_eq!(sheet("@foo{ } x{y:z}"), "@foo {skipped} x{y:z}");
    }

    #[test]
    fn at_rules_do_not_read_past_the_end_of_their_block() {
        assert_eq!(sheet("@media screen{a{b:c} @import 'x' } d{e:f}"), "@media screen{a{b:c} @import 'x';} d{e:f}");
        assert_eq!(sheet("@media screen{a{b:c}"), "@media screen{a{b:c}}");
    }

    #[test]
    fn cdo_and_cdc_are_ignored_at_the_top() {
        assert_eq!(sheet("<!-- a{b:c} -->"), "a{b:c}");
        assert_eq!(sheet("<!-- --> <!--"), "");
    }

    #[test]
    fn a_stray_closing_brace_at_the_top_joins_the_next_prelude() {
        assert_eq!(sheet("a{b:c}} d{e:f}"), "a{b:c} } d{e:f}");
        // The first `}` closes `a`. The second one is a plain token at the top, so it is in the prelude of the next rule.
        // The selector parser will reject that prelude, and the rule is lost. This is what the standard says.
    }

    #[test]
    fn style_attribute() {
        let d = parse_declarations("color: red; margin: 0 auto !important; oops; }; padding: 1px");
        assert_eq!(show_declarations(&d), "color:red;margin:0 auto!;padding:1px");
        assert_eq!(show_declarations(&parse_declarations("")), "");
    }

    #[test]
    fn comments_in_values() {
        assert_eq!(sheet("a{x:/* c */red/* d */;y:1}"), "a{x:red;y:1}");
        // The value starts at the first token and ends at the last one, so the comments at the ends are not in it.
        assert_eq!(sheet("a{x:1/* c */2}"), "a{x:1/* c */2}");
        // A comment in the middle stays in the slice. The value parser skips comments.
    }

    #[test]
    fn deep_nesting_does_not_overflow_the_stack() {
        let sheet_text = "@media{".repeat(10_000) + "a{b:c}";
        let rules = parse_stylesheet(&sheet_text);
        assert_eq!(rules.len(), 1);
        let parens = format!("a{{x:{}1{}}}", "(".repeat(100_000), ")".repeat(100_000));
        assert_eq!(parse_stylesheet(&parens).len(), 1);
        // 100,000 `(` in a row: `skip_block` uses a list, and not a function that calls itself.
    }

    #[test]
    fn never_panics_or_loops_on_junk() {
        let pieces = [
            "a", "{", "}", "(", ")", "[", "]", ";", ":", ",", "!", "important", "@media", "@import", "@font-face", "url(", "url(x)", "\"", "'", "\\", "/*", "*/", "<!--", "-->", " ", "\n", "1px", "#fff", "rgb(", "--x", "é", "\0", "!important", "@", ".", "&",
        ];
        let mut seed: u32 = 12345;
        for _ in 0..6000 {
            let mut text = String::new();
            for _ in 0..(seed % 30) {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                // A simple random number generator. The same numbers every run, so a failure can be repeated.
                text.push_str(pieces[(seed >> 16) as usize % pieces.len()]);
            }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            // The slices must be valid, and the parser must end. `show` reads every slice.
            sheet(&text);
            show_declarations(&parse_declarations(&text));
        }
    }

    /// The lazy parser finds the end of a block by its bytes. On text that is full of the pieces that can fool it (strings, urls,
    /// comments, escapes, blocks of all kinds, a `}` that closes nothing), it must still give what the tokenizer gives.
    #[test]
    fn the_lazy_parser_equals_the_eager_one_on_junk() {
        let pieces = [
            "a", ".b", "#c", "{", "}", "(", ")", "[", "]", ";", ":", ",", "!important", "@media screen", "@import", "@font-face", "@keyframes x", "url(", "url(x)", "url( \"x\" )", "URL(", "-url(", "1url(", "@url(", "#url(", "u\\72 l(", "url(a;b}c)", "url(a(b)", "url(a\\)b)", "\"", "'", "\"}\"", "'{'", "\"\\\"}\"", "\\", "\\}", "\\\n", "\\41 ", "/*", "*/", "/* } */", "<!--", "-->", " ", "\n", "\r\n", "\x0C", "1px", "#fff", "rgb(", "--x", "é", "\0", "x:y", "color:red", "transition:1s", "animation-name:z", "TRANSITION-delay:1s", "a b", "~", ">", "+", "*", "&", "=", "|", "^", "$", ".",
        ];
        let mut seed: u32 = std::env::var("BARE_FUZZ_SEED").map_or(987_654_321, |s| s.parse().unwrap());
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as usize
        };
        let rounds = std::env::var("BARE_FUZZ_ROUNDS").map_or(200_000, |s| s.parse().unwrap());
        for _ in 0..rounds {
            let mut text = String::new();
            for _ in 0..(next() % 24) {
                text.push_str(pieces[next() % pieces.len()]);
                if next() % 3 == 0 {
                    text.push(' ');
                }
            }
            sheet(&text);
        }
    }

    /// The same for a style sheet that is in `BARE_CSS_DIR` (every `*.css` there): `cargo test --release -p bare-css --lib lazy_equals_eager_on_a_folder -- --ignored`.
    #[test]
    #[ignore]
    fn lazy_equals_eager_on_a_folder() {
        let dir = std::env::var("BARE_CSS_DIR").expect("BARE_CSS_DIR");
        let mut bytes = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "css") && let Ok(text) = std::fs::read_to_string(&path) {
                bytes += text.len();
                let (eager, lazy) = (show(&parse_stylesheet(&text)), show(&parse_stylesheet_lazy(&text)));
                assert!(eager == lazy, "{}", path.display());
            }
        }
        eprintln!("{bytes} bytes of style sheets read the same, lazy and eager");
    }
}

#[cfg(test)]
mod strict_cap_tests {
    use super::parse_declarations_capped;

    #[test]
    fn capped_parser_never_keeps_a_declaration_beyond_the_cap() {
        let (list, more) = parse_declarations_capped("a:1;b:2;c:3", 2);
        assert!(more);
        assert_eq!(list.len(), 2);
        let (list, more) = parse_declarations_capped("a:1", 0);
        assert!(more);
        assert!(list.is_empty());
    }
}
