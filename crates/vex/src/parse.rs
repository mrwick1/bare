//! The JavaScript parser (ES2022 script) over [`crate::lex`]: [`parse_script`] gives a [`Program`] of the whole text.
//!
//! This file is the parser of `crates/js/src/parse.rs`, with a pre-parse mode added (plan step S2.2, design 6.9 items 4 and 9). The three modes:
//! - [`parse_script`] and [`parse_module`]: one tree of the whole text, as today (the tests and the oracle use it).
//! - [`parse_script_lazy`] and [`parse_module_lazy`]: a tree of the top level. Each function inside it is only checked. The body is read for
//!   syntax and early errors, and its nodes are dropped after each statement. One [`crate::facts::FnFacts`] entry says where the function
//!   ends and which outer names it uses. The tree has [`Body::Skipped`] for it.
//! - [`parse_function`]: a tree of one function that an earlier lazy parse found. The functions inside it are found in the facts by their
//!   start offset, and the lexer jumps over them. It reads no function body twice: [`crate::facts::Facts::preparsed`] does not grow.
//!
//! Captures: while a function is parsed in lazy mode, the names of identifier expressions go on a stack (`refs`). A scope resolves the
//! names that it declares when it closes (so a use before the declaration is bound too) and leaves the rest. What a function leaves is its
//! capture list; it stays on the stack for the function around it. The head of an arrow function is read as an expression before
//! the `=>` shows what it is, so an arrow takes the stack from the start of its head. Not modeled: the Annex B rule that makes a function
//! declared in a block a `var` of the function (an extra name may be listed as a capture, never a missing one).
//!
//! The list of the first parser follows.
//!
//! How it works, for readers who know JS only:
//! - Recursive descent for statements and bindings. Pratt (precedence climbing) for binary operators.
//! - The parser owns the lexical goals. It always lexes the next token with [`Goal::Div`]. Where an
//!   expression may start and the token is `/` or `/=`, it calls [`Lexer::rescan`] with
//!   [`Goal::RegExp`]. After the expression of a `${ ... }` it finds `}` and rescans it with
//!   [`Goal::TemplateTail`]. Nesting of templates is the recursion of the parser; the lexer keeps none.
//! - The parser holds one token, plus one peeked token when a decision needs it (`let`, `async`,
//!   `get`, `static`).
//! - Cover grammar: `(a, b) => x`, `[a, b] = c`, `{a = 1} = c` start as expressions. When `=>` or `=`
//!   follows, the expression is converted to a pattern ([`Parser::pattern_of`]). Where a `{a = 1}`
//!   was not converted, it is an error.
//! - Early errors are checked while parsing: scopes and redeclaration (a port of the rules that Acorn
//!   uses, ECMA-262 sections 8.1.x "Static Semantics: Early Errors"), strict mode, `return`/`break`/
//!   `continue`/labels, `super`, `new.target`, private names, class element rules.
//! - Limits are checked before anything grows. Recursion depth is counted, so deep input gives an error
//!   within the caller stack requirement below.
//!
//! The parser stops at the first error. It does not recover.
//!
//! Modules: [`parse_module`] reads the module goal. The module code becomes one synthetic function
//! ([`ModuleInfo::func`], `async` when the code has a top-level `await`). `import` and `export` declarations are not
//! statements: they fill [`ModuleInfo`]. An exported declaration stays a statement. `export default expr` is
//! [`StmtKind::ExportDefault`]. `import()` is script syntax too; `import.meta` is module only.
//!
//! Nothing is rejected as unsupported now ([`ErrorKind::Unsupported`] is kept for callers). The tested corpus and observed staging
//! syntax are covered; this is not a claim of complete ES2022 compatibility.
//! Not done here: the compile or the check of a regexp pattern (the lexer checks the flags; `crates/vex` has no regexp engine yet).
//!
//! Specification sections used for the subtle rules (ECMA-262, 2022):
//! - 12.9.4 / B.1.2: legacy octal numbers and string escapes are errors in strict code.
//! - 12.10: automatic semicolon insertion, and the restricted productions (`return`, `break`,
//!   `continue`, `throw`, postfix `++`/`--`, `async` before `function` or arrow parameters, `=>`).
//! - 13.2.5.1, 13.15.1: `{a = 1}` is valid only where it becomes a pattern. Duplicate `__proto__`
//!   in an object literal is an error unless it becomes a pattern.
//! - 13.6: `**` does not take an unary operator as its left operand. 13.13: `??` cannot mix with `&&`/`||`
//!   without parentheses.
//! - 13.3.9: no optional chain in the tag of a template or the target of an assignment.
//! - 14.3.1.1, 14.7.5.1: `let`/`const` redeclaration; `for (let ...)`; lookahead restrictions on
//!   `let [`, `async of`.
//! - 15.2.1 (functions), 15.3.1 (arrows), 15.4.1 (methods): duplicate parameters; `"use strict"` with
//!   non-simple parameters; getter and setter parameter counts.
//! - 15.7.1: class element rules (one `constructor`, `prototype`, private names).
//! - 16.1: directive prologue.

use crate::ast::*;
use crate::facts::{self, Facts, FnFacts, FnId};
use crate::lex::{self, Goal, Keyword as K, Kind, Lexer, Punct as P, TemplatePart, Token};
use std::borrow::Cow;
use crate::fx::FxMap as HashMap;

#[path = "data_scan.rs"]
pub(crate) mod data_scan;

/// One name of an import or export list: the name, its span, whether it is a string, the local name and its span.
type ImportItem = (Box<str>, Span, bool, Box<str>, Span);

/// Hard recursion ceiling, even when the caller raises `Limits::max_depth`.
pub const HARD_MAX_DEPTH: u32 = 2048;

/// Depth at which the parser first asks how much stack is left. A program that nests less never asks.
const SOFT_DEPTH: u32 = 64;

/// Levels of nesting that fit in the stack that is left. `None` when the stack size is unknown.
fn stack_levels() -> Option<u32> {
    // Nested classes use the largest frames. Leave room for work between depth checks and at the limit.
    const LEVEL_BYTES: usize = if cfg!(debug_assertions) { 20 << 10 } else { 1920 };
    const RESERVE_BYTES: usize = 64 << 10;
    let left = stacker::remaining_stack()?;
    Some((left.saturating_sub(RESERVE_BYTES) / LEVEL_BYTES).min(HARD_MAX_DEPTH as usize) as u32)
}

/// Parser limits. A program that exceeds one returns [`ErrorKind::Limit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most source bytes. The lexer refuses more than `lex::MAX_SOURCE_LEN` anyway.
    pub max_source: usize,
    /// Most nodes plus list entries in the whole tree. Checked before each one is added.
    pub max_nodes: u32,
    /// Most entries in one list (arguments, elements, statements in one block, ...).
    pub max_list: u32,
    /// Deepest nesting of expressions, statements and patterns. Clamped to `HARD_MAX_DEPTH` and, where known,
    /// to the depth that fits the remaining caller stack.
    pub max_depth: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_source: lex::MAX_SOURCE_LEN, max_nodes: 16 << 20, max_list: 1 << 20, max_depth: 2048 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Source,
    Nodes,
    List,
    Depth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The lexer failed.
    Lex(lex::ErrorKind),
    /// The token is not allowed here.
    Syntax,
    /// The text has valid shape but breaks an early error rule (redeclaration, strict mode, context).
    Early,
    /// Valid ES2022 syntax that this parser does not support yet.
    Unsupported,
    Limit(LimitKind),
}

/// The first error. `start..end` are byte offsets. `end == start` when there is no better span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub msg: &'static str,
    pub start: u32,
    pub end: u32,
}

impl Error {
    /// Line (from 1) and UTF-16 column (from 0) of the start.
    pub fn location(&self, src: &str) -> lex::Location {
        lex::location(src, self.start as usize)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {} (bytes {}..{})", self.kind, self.msg, self.start, self.end)
    }
}
impl std::error::Error for Error {}

type R<T> = Result<T, Error>;

fn lex_err(e: lex::Error) -> Error {
    use lex::ErrorKind as L;
    let msg = match e.kind {
        L::SourceTooLarge => "source too large",
        L::UnexpectedChar => "unexpected character",
        L::NonAscii => "non-ASCII character outside a string, comment or regexp is not supported",
        L::UnterminatedString => "unterminated string",
        L::UnterminatedComment => "unterminated comment",
        L::UnterminatedTemplate => "unterminated template",
        L::UnterminatedRegExp => "unterminated regular expression",
        L::InvalidEscape => "invalid escape sequence",
        L::InvalidNumber => "invalid number",
        L::InvalidRegExpFlag => "invalid regular expression flag",
        L::DuplicateRegExpFlag => "duplicate regular expression flag",
        L::InvalidPrivateName => "invalid private name",
        L::ExpectedTemplateContinuation => "expected template continuation",
        L::BadToken => "bad token",
    };
    Error { kind: ErrorKind::Lex(e.kind), msg, start: e.offset, end: e.offset }
}

/// How a parse treats the bodies of the functions inside it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Every body goes into the tree.
    Eager,
    /// A body is checked and dropped; its facts are written (first parse of a text).
    Lazy,
    /// A body is skipped by the facts of an earlier lazy parse (the full parse of one function).
    Function,
}

/// Parse `source` as a script (not a module), the whole text in one tree.
pub fn parse_script(source: &str, limits: Limits) -> Result<Program<'_>, Error> {
    parse_counted(source, limits, &mut 0, false)
}

/// Parse `source` as a module: strict code, `await` at the top level, `import` and `export` declarations.
pub fn parse_module(source: &str, limits: Limits) -> Result<Program<'_>, Error> {
    parse_counted(source, limits, &mut 0, true)
}

/// [`parse_module`], and the node count as in [`parse_script_used`].
pub fn parse_module_used(source: &str, limits: Limits) -> (Result<Program<'_>, Error>, u32) {
    let mut used = 0;
    let r = parse_counted(source, limits, &mut used, true);
    (r, used)
}

/// [`parse_script`], and the count of nodes plus list entries made before the end or the error.
pub fn parse_script_used(source: &str, limits: Limits) -> (Result<Program<'_>, Error>, u32) {
    let mut used = 0;
    let r = parse_counted(source, limits, &mut used, false);
    (r, used)
}

fn parse_counted<'a>(source: &'a str, limits: Limits, used: &mut u32, module: bool) -> Result<Program<'a>, Error> {
    let mut p = Parser::new(source, limits, module, Mode::Eager, Facts::new(), 0, false, 0, false).map_err(|(_, e)| e)?;
    let r = if module { p.parse_module_body() } else { p.parse_program() };
    *used = p.used;
    r?;
    Ok(p.p)
}

/// Parse `source` as a script with lazy functions: the tree of the top level, and the facts of every function in `facts` (an empty
/// `Facts`). The function bodies are checked, so every early error of the text is found now.
pub fn parse_script_lazy<'a>(source: &'a str, limits: Limits, facts: &mut Facts) -> Result<Program<'a>, Error> {
    parse_lazy(source, limits, facts, false, false, 0)
}

/// [`parse_script_lazy`] for a module.
pub fn parse_module_lazy<'a>(source: &'a str, limits: Limits, facts: &mut Facts) -> Result<Program<'a>, Error> {
    parse_lazy(source, limits, facts, true, false, 0)
}

pub(crate) fn parse_eval_lazy<'a>(source: &'a str, limits: Limits, facts: &mut Facts, strict: bool, new_target: bool) -> Result<Program<'a>, Error> {
    parse_lazy(source, limits, facts, false, strict, if new_target { facts::C_NEW_TARGET } else { 0 })
}

fn parse_lazy<'a>(source: &'a str, limits: Limits, facts: &mut Facts, module: bool, strict: bool, ctx: u8) -> Result<Program<'a>, Error> {
    *facts = Facts::new();
    facts.module = module;
    let mut p = match Parser::new(source, limits, module, Mode::Lazy, std::mem::take(facts), 0, strict, ctx, false) {
        Ok(p) => p,
        Err((f, e)) => {
            *facts = f;
            return Err(e);
        }
    };
    let r = if module { p.parse_module_body() } else { p.parse_program() };
    p.facts.finish();
    *facts = std::mem::take(&mut p.facts);
    r?;
    Ok(p.p)
}

/// The full parse of function `id` of an earlier lazy parse of the same `source`: the parameters and the body in one tree, from the
/// `(` of the parameters (the start of an arrow), with the context that the first parse had there. The function is the last function
/// of the tree. The functions inside it are not read again: the lexer jumps over each of them (`Body::Skipped`). The first parse
/// found every early error of the function, so a syntax error here is a bug; a limit can still stop it. The facts are not changed.
pub fn parse_function<'a>(source: &'a str, facts: &mut Facts, id: FnId, limits: Limits) -> Result<(Program<'a>, FuncId), Error> {
    let f = facts.get(id).clone();
    let mut p = match Parser::new(source, limits, facts.module, Mode::Function, std::mem::take(facts), f.parse_at, f.strict, f.ctx, f.no_in) {
        Ok(p) => p,
        Err((back, e)) => {
            *facts = back;
            return Err(e);
        }
    };
    p.full_at = f.start;
    let r = if f.kind == FuncKind::Arrow {
        p.parse_assign(f.no_in, false).map(|_| ())
    } else {
        p.parse_function_rest(f.start, f.name, f.kind, matches!(f.mode, FuncMode::Async | FuncMode::AsyncGen), matches!(f.mode, FuncMode::Generator | FuncMode::AsyncGen)).map(|_| ())
    };
    *facts = std::mem::take(&mut p.facts);
    r?;
    let fid = Id::from_index(p.p.funcs.len() - 1);
    Ok((p.p, fid))
}

// ---------------------------------------------------------------- scopes

const S_VAR: u8 = 1; // `var` stops here: a function or the script
const S_FUNC: u8 = 2; // a function: its function declarations act as `var`
const S_TOP: u8 = 4; // the script: its function declarations act as `var`
const S_CATCH: u8 = 8; // the scope of a `catch (e)` with a plain identifier

const N_VAR: u8 = 1;
const N_LEX: u8 = 2;
const N_FUNC: u8 = 4;
const N_CATCH: u8 = 8; // a lexical name that is the plain parameter of this catch
const N_PARAM: u8 = 16;

/// A scope keeps small name lists. Above `INDEX_AT` names it adds a hash index.
#[derive(Default)]
struct Scope<'a> {
    flags: u8,
    /// The length of `Parser::refs` where this scope starts: the names above it are used inside the scope.
    ref_base: usize,
    names: Vec<(Cow<'a, str>, u8)>,
    index: HashMap<Cow<'a, str>, u32>,
}
const INDEX_AT: usize = 24;

impl<'a> Scope<'a> {
    fn reset(&mut self, flags: u8) {
        self.flags = flags;
        self.names.clear();
        self.index.clear();
    }
    fn find(&self, n: &str) -> Option<usize> {
        if self.names.len() > INDEX_AT {
            self.index.get(n).map(|&i| i as usize)
        } else {
            self.names.iter().position(|(k, _)| k == n)
        }
    }
    fn flags_of(&self, n: &str) -> u8 {
        self.find(n).map_or(0, |i| self.names[i].1)
    }
    fn add(&mut self, n: Cow<'a, str>, bits: u8) {
        if let Some(i) = self.find(&n) {
            self.names[i].1 |= bits;
            return;
        }
        self.names.push((n, bits));
        if self.names.len() == INDEX_AT + 1 {
            for (i, (k, _)) in self.names.iter().enumerate() {
                self.index.insert(k.clone(), i as u32);
            }
        } else if self.names.len() > INDEX_AT + 1 {
            let last = self.names.len() - 1;
            self.index.insert(self.names[last].0.clone(), last as u32);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bind {
    Var,
    Lex,
    Func,
    SimpleCatch,
}

struct Label<'a> {
    name: Option<Cow<'a, str>>,
    kind: u8, // 0 none, 1 loop, 2 switch
    stmt_start: u32,
}
const L_LOOP: u8 = 1;
const L_SWITCH: u8 = 2;

#[derive(Default)]
struct PrivScope<'a> {
    declared: HashMap<Cow<'a, str>, u8>,
    used: Vec<(Cow<'a, str>, Span)>,
}
const PV_PLAIN: u8 = 1; // a field or a method
const PV_GET: u8 = 2;
const PV_SET: u8 = 4;
const PV_STATIC: u8 = 8;

/// What the function that is being parsed knows that its body needs.
#[derive(Clone, Copy)]
struct BodyInfo {
    params: List<Pat>,
    name: Option<Span>,
    simple: bool,
    first_dup: Option<Span>,
}

/// Facts about the enclosing function that rules depend on.
#[derive(Clone, Copy, Default)]
struct Ctx {
    in_func: bool,    // `return` is allowed
    is_async: bool,   // `await` is an operator
    is_gen: bool,     // `yield` is an operator
    new_target: bool, // `new.target` is allowed
    super_prop: bool, // `super.x` is allowed
    super_call: bool, // `super()` is allowed
    field_init: bool, // inside a class field initializer: `arguments` is not allowed
    static_block: bool, // inside a class static block (not in a nested function): `await` is not an identifier
}

/// Pending cover-grammar facts (`{a = 1}` and duplicate `__proto__`): counts of what a pattern must still consume.
#[derive(Clone, Copy, Default)]
struct Cover {
    shorthand: u32,
    first_shorthand: u32,
    proto: u32,
    first_proto: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sc {
    /// A statement-list item: declarations are allowed.
    Top,
    /// The body of `if`.
    If,
    /// The body of a label that is not inside `if`.
    Label,
    /// The body of a loop, `with`, or a label in such a place.
    Other,
}

enum Op {
    B(BinaryOp),
    L(LogicalOp),
}

struct Parser<'a> {
    src: &'a str,
    lex: Lexer<'a>,
    tok: Token,
    peeked: Option<Token>,
    prev_end: u32,
    p: Program<'a>,
    limits: Limits,
    used: u32,
    scratch: Vec<u32>,
    depth: u32,
    /// `enter` asks for more stack at this depth; at most `limits.max_depth`.
    depth_soft: u32,
    strict: bool,
    ctx: Ctx,
    labels: Vec<Label<'a>>,
    label_base: usize,
    scopes: Vec<Scope<'a>>,
    nscopes: usize,
    privs: Vec<PrivScope<'a>>,
    /// Start of the assignment expression where an arrow function may start (Acorn: `potentialArrowAt`).
    arrow_at: u32,
    last_octal: Option<u32>,
    cover: Cover,
    /// The `no_in` flag of the assignment expression that is being parsed (an arrow body inherits it).
    no_in: bool,
    /// Start offsets of arrays and objects that have a comma after a final `...x` (invalid as a pattern).
    spread_commas: Vec<u32>,
    /// The ids of the expressions that were in parentheses, in increasing order: the tree has no node for `( )`, and a target, an arrow,
    /// a directive, a label, `**` and `??` need to know. An expression gets its id after the ids of its parts, so a parenthesis that closes
    /// later has the larger id.
    parens: Vec<u32>,
    /// True while the head of a `for await (` is parsed: `async of` is then not an arrow (Acorn: `potentialArrowInForAwait`).
    for_await_head: bool,
    /// Start + 1 of the first `await` expression since the last reset; 0 when none (Acorn: `awaitPos`).
    await_pos: u32,
    /// Start + 1 of the first `await` used as a name since the last reset; 0 when none. An async arrow cannot have one in its parameters.
    await_ident: u32,
    /// The module goal (see [`parse_module`]).
    module: bool,
    /// The exported names so far (a duplicate is an early error).
    export_names: std::collections::BTreeSet<Box<str>>,
    /// Local names of `export {a}`: each must be declared at the end of the module.
    local_exports: Vec<Span>,
    mode: Mode,
    /// In [`Mode::Function`]: the start of the function that is parsed in full; the other functions are skipped.
    full_at: u32,
    /// What the pre-parser writes ([`Facts`]). A full parse of a function reads it and does not change it.
    facts: Facts,
    /// The names used since the start of the scopes that are open, as spans (see the module comment). Only in lazy mode, and only in a function.
    refs: Vec<Span>,
    /// What the code since the start of the function used (`facts::THIS` and the other flags).
    flags: u16,
    /// How many `with` bodies the parser is in.
    with_depth: u32,
    /// How many bodies in check mode the parser is in (a body that the first parse drops).
    preparse: u32,
    /// How many functions the parser is in. A module is one function. The names of the top level of a script are not kept.
    fn_depth: u32,
    /// The function that starts now is a function expression with a name: its body binds the name.
    self_name: bool,
    /// Scratch for the capture lists.
    names: Vec<(Cow<'a, str>, Span)>,
}

/// Where the head of an arrow function starts. The head is read as an expression, so the names and the functions in it are in `refs` and
/// `facts.fns` already when the `=>` shows that they belong to the arrow.
#[derive(Clone, Copy)]
struct Head {
    sub: u32,
    refs: usize,
}

/// The state at the start of a function ([`Parser::fn_mark`]).
struct FnMark {
    /// Where the entries of the functions inside it start in `facts.fns`.
    sub: u32,
    /// Where the names that it uses start in `refs`. An arrow takes them from the start of its head.
    refs: usize,
    /// The flags of the code around it.
    flags: u16,
}

/// The length of every arena of the tree: a function body that is dropped goes back to these.
struct ArenaMark {
    exprs: usize,
    stmts: usize,
    pats: usize,
    funcs: usize,
    classes: usize,
    props: usize,
    pat_props: usize,
    templates: usize,
    quasis: usize,
    decls: usize,
    cases: usize,
    catches: usize,
    elems: usize,
    lists: usize,
    parens: usize,
    used: u32,
}

/// Add a node to an arena. The caller has already checked the node limit.
fn push_node<T>(arena: &mut Vec<T>, v: T) -> Id<T> {
    let id = Id::from_index(arena.len());
    arena.push(v);
    id
}

macro_rules! mk {
    ($s:ident, $arena:ident, $val:expr) => {{
        $s.grow()?;
        let v = $val;
        push_node(&mut $s.p.$arena, v)
    }};
}

fn is_reserved_word(n: &str) -> bool {
    matches!(
        n,
        "break" | "case" | "catch" | "class" | "const" | "continue" | "debugger" | "default" | "delete" | "do"
            | "else" | "enum" | "export" | "extends" | "false" | "finally" | "for" | "function" | "if" | "import"
            | "in" | "instanceof" | "new" | "null" | "return" | "super" | "switch" | "this" | "throw" | "true"
            | "try" | "typeof" | "var" | "void" | "while" | "with"
    )
}

fn func_mode(is_async: bool, is_gen: bool) -> FuncMode {
    match (is_async, is_gen) {
        (true, true) => FuncMode::AsyncGen,
        (true, _) => FuncMode::Async,
        (_, true) => FuncMode::Generator,
        _ => FuncMode::Plain,
    }
}

/// A token that can start an expression (Acorn: `startsExpr`). After `yield` it starts the argument.
fn starts_expr(k: Kind) -> bool {
    match k {
        Kind::Eof => false,
        Kind::Punct(p) => matches!(
            p,
            P::LBrace | P::LParen | P::LBracket | P::Plus | P::Minus | P::PlusPlus | P::MinusMinus | P::Bang
                | P::Tilde | P::Slash | P::SlashAssign
        ),
        Kind::Keyword(k) => matches!(
            k,
            K::This | K::Super | K::New | K::Function | K::Class | K::Typeof | K::Void | K::Delete | K::Null
                | K::True | K::False | K::Import
        ),
        _ => true,
    }
}

fn is_strict_reserved(n: &str) -> bool {
    matches!(n, "implements" | "interface" | "let" | "package" | "private" | "protected" | "public" | "static" | "yield")
}

fn assign_op(p: P) -> Option<AssignOp> {
    use AssignOp::{Compound as C, Logical as L};
    Some(match p {
        P::Assign => AssignOp::Assign,
        P::PlusAssign => C(BinaryOp::Add),
        P::MinusAssign => C(BinaryOp::Sub),
        P::StarAssign => C(BinaryOp::Mul),
        P::SlashAssign => C(BinaryOp::Div),
        P::PercentAssign => C(BinaryOp::Mod),
        P::StarStarAssign => C(BinaryOp::Exp),
        P::ShlAssign => C(BinaryOp::Shl),
        P::ShrAssign => C(BinaryOp::Shr),
        P::UShrAssign => C(BinaryOp::UShr),
        P::AmpAssign => C(BinaryOp::BitAnd),
        P::PipeAssign => C(BinaryOp::BitOr),
        P::CaretAssign => C(BinaryOp::BitXor),
        P::AmpAmpAssign => L(LogicalOp::And),
        P::PipePipeAssign => L(LogicalOp::Or),
        P::QQAssign => L(LogicalOp::Nullish),
        _ => return None,
    })
}

/// The binary operator at a token and its precedence (higher binds tighter).
fn bin_op(kind: Kind, no_in: bool) -> Option<(Op, u8)> {
    use BinaryOp as B;
    Some(match kind {
        Kind::Punct(p) => match p {
            P::QQ => (Op::L(LogicalOp::Nullish), 1),
            P::PipePipe => (Op::L(LogicalOp::Or), 1),
            P::AmpAmp => (Op::L(LogicalOp::And), 2),
            P::Pipe => (Op::B(B::BitOr), 3),
            P::Caret => (Op::B(B::BitXor), 4),
            P::Amp => (Op::B(B::BitAnd), 5),
            P::EqEq => (Op::B(B::Eq), 6),
            P::NotEq => (Op::B(B::Ne), 6),
            P::EqEqEq => (Op::B(B::StrictEq), 6),
            P::NotEqEq => (Op::B(B::StrictNe), 6),
            P::Lt => (Op::B(B::Lt), 7),
            P::Gt => (Op::B(B::Gt), 7),
            P::LtEq => (Op::B(B::Le), 7),
            P::GtEq => (Op::B(B::Ge), 7),
            P::Shl => (Op::B(B::Shl), 8),
            P::Shr => (Op::B(B::Shr), 8),
            P::UShr => (Op::B(B::UShr), 8),
            P::Plus => (Op::B(B::Add), 9),
            P::Minus => (Op::B(B::Sub), 9),
            P::Star => (Op::B(B::Mul), 10),
            P::Slash => (Op::B(B::Div), 10),
            P::Percent => (Op::B(B::Mod), 10),
            P::StarStar => (Op::B(B::Exp), 11),
            _ => return None,
        },
        Kind::Keyword(K::Instanceof) => (Op::B(B::Instanceof), 7),
        Kind::Keyword(K::In) if !no_in => (Op::B(B::In), 7),
        _ => return None,
    })
}

const PREC_REL: u8 = 7;

impl<'a> Parser<'a> {
    /// A parser over `source` that starts at byte `from`. On an error the facts come back with it.
    #[allow(clippy::too_many_arguments, clippy::result_large_err)]
    fn new(source: &'a str, mut limits: Limits, module: bool, mode: Mode, facts: Facts, from: u32, strict: bool, ctx: u8, no_in: bool) -> Result<Parser<'a>, (Facts, Error)> {
        limits.max_depth = limits.max_depth.min(HARD_MAX_DEPTH);
        if source.len() > limits.max_source {
            let at = limits.max_source.min(u32::MAX as usize) as u32;
            return Err((facts, Error { kind: ErrorKind::Limit(LimitKind::Source), msg: "source too large", start: at, end: at }));
        }
        let first = (|| {
            let mut lexer = if from == 0 { Lexer::new(source) } else { Lexer::starting_at(source, from) }.map_err(lex_err)?;
            lexer.set_html_comments(!module);
            let tok = lexer.next(Goal::Div).map_err(lex_err)?;
            Ok((lexer, tok))
        })();
        let (lex, tok) = match first {
            Ok(x) => x,
            Err(e) => return Err((facts, e)),
        };
        Ok(Parser {
            src: source,
            lex,
            tok,
            peeked: None,
            prev_end: from,
            p: Program::new(source),
            limits,
            used: 0,
            scratch: Vec::new(),
            depth: 0,
            depth_soft: SOFT_DEPTH.min(limits.max_depth),
            strict,
            ctx: Ctx {
                in_func: ctx & facts::C_IN_FUNC != 0,
                is_async: ctx & facts::C_ASYNC != 0,
                is_gen: ctx & facts::C_GEN != 0,
                new_target: ctx & facts::C_NEW_TARGET != 0,
                super_prop: ctx & facts::C_SUPER_PROP != 0,
                super_call: ctx & facts::C_SUPER_CALL != 0,
                field_init: ctx & facts::C_FIELD_INIT != 0,
                static_block: ctx & facts::C_STATIC_BLOCK != 0,
            },
            labels: Vec::new(),
            label_base: 0,
            scopes: Vec::new(),
            nscopes: 0,
            privs: Vec::new(),
            arrow_at: u32::MAX,
            last_octal: None,
            cover: Cover::default(),
            no_in,
            spread_commas: Vec::new(),
            parens: Vec::new(),
            for_await_head: false,
            await_pos: 0,
            await_ident: 0,
            module,
            export_names: Default::default(),
            local_exports: Vec::new(),
            mode,
            full_at: if mode == Mode::Function { from } else { u32::MAX },
            facts,
            refs: Vec::new(),
            flags: 0,
            with_depth: 0,
            preparse: 0,
            fn_depth: module as u32,
            self_name: false,
            names: Vec::new(),
        })
    }

    // ------------------------------------------------------------ tokens and errors

    fn err(&self, kind: ErrorKind, msg: &'static str, start: u32, end: u32) -> Error {
        Error { kind, msg, start, end }
    }
    fn syntax(&self, msg: &'static str, span: Span) -> Error {
        self.err(ErrorKind::Syntax, msg, span.start, span.end)
    }
    fn early(&self, msg: &'static str, span: Span) -> Error {
        self.err(ErrorKind::Early, msg, span.start, span.end)
    }
    fn tspan(&self) -> Span {
        Span { start: self.tok.start, end: self.tok.end }
    }
    fn unexpected(&self) -> Error {
        let msg = if self.tok.kind == Kind::Eof { "unexpected end of input" } else { "unexpected token" };
        self.syntax(msg, self.tspan())
    }

    fn advance(&mut self) -> R<()> {
        self.prev_end = self.tok.end;
        self.tok = match self.peeked.take() {
            Some(t) => t,
            None => self.lex.next(Goal::Div).map_err(lex_err)?,
        };
        Ok(())
    }

    /// The token after the current one (lexed with `Div`).
    fn peek(&mut self) -> R<Token> {
        if let Some(t) = self.peeked {
            return Ok(t);
        }
        let t = self.lex.next(Goal::Div).map_err(lex_err)?;
        self.peeked = Some(t);
        Ok(t)
    }

    /// Scan the current token again with another goal.
    fn rescan(&mut self, goal: Goal) -> R<()> {
        self.peeked = None;
        self.tok = self.lex.rescan(&self.tok, goal).map_err(lex_err)?;
        Ok(())
    }

    fn is(&self, p: P) -> bool {
        self.tok.kind == Kind::Punct(p)
    }
    fn is_kw(&self, k: K) -> bool {
        self.tok.kind == Kind::Keyword(k)
    }
    fn text(&self) -> &'a str {
        &self.src[self.tok.start as usize..self.tok.end as usize]
    }
    /// A context word such as `async`, `of`, `let`: an `Ident` without escapes.
    fn is_word(&self, w: &str) -> bool {
        self.tok.kind == Kind::Ident && !self.tok.escapes && self.text() == w
    }
    fn eat(&mut self, p: P) -> R<bool> {
        if self.is(p) {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn expect(&mut self, p: P) -> R<()> {
        if self.is(p) {
            self.advance()
        } else {
            Err(self.unexpected())
        }
    }
    fn semicolon(&mut self) -> R<()> {
        if self.eat(P::Semi)? || self.is(P::RBrace) || self.tok.kind == Kind::Eof || self.tok.newline_before {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    // ------------------------------------------------------------ limits, arenas, lists

    fn limit(&self, k: LimitKind, msg: &'static str) -> Error {
        self.err(ErrorKind::Limit(k), msg, self.tok.start, self.tok.end)
    }
    fn grow(&mut self) -> R<()> {
        if self.used >= self.limits.max_nodes {
            return Err(self.limit(LimitKind::Nodes, "too many syntax tree nodes"));
        }
        self.used += 1;
        Ok(())
    }
    fn enter(&mut self) -> R<()> {
        if self.depth >= self.depth_soft && !self.deepen() {
            return Err(self.limit(LimitKind::Depth, "nesting too deep"));
        }
        self.depth += 1;
        Ok(())
    }
    /// At the soft depth: raise it to what the remaining stack holds, but not past `max_depth`. False if there is no room.
    #[cold]
    fn deepen(&mut self) -> bool {
        let max = self.limits.max_depth;
        if self.depth_soft >= max {
            return false;
        }
        self.depth_soft = stack_levels().map_or(max, |n| self.depth.saturating_add(n).min(max));
        self.depth < self.depth_soft
    }

    fn lbegin(&self) -> usize {
        self.scratch.len()
    }
    fn lpush(&mut self, base: usize, raw: u32) -> R<()> {
        if self.scratch.len() - base >= self.limits.max_list as usize {
            return Err(self.limit(LimitKind::List, "list too long"));
        }
        self.grow()?;
        self.scratch.push(raw);
        Ok(())
    }
    fn lend<T>(&mut self, base: usize) -> List<T> {
        let start = self.p.lists.len() as u32;
        let len = (self.scratch.len() - base) as u32;
        self.p.lists.extend_from_slice(&self.scratch[base..]);
        self.scratch.truncate(base);
        List::new(start, len)
    }

    fn mk_expr(&mut self, kind: ExprKind, start: u32) -> R<ExprId> {
        let end = self.prev_end;
        self.mk_expr_at(kind, start, end)
    }
    fn mk_expr_at(&mut self, kind: ExprKind, start: u32, end: u32) -> R<ExprId> {
        Ok(mk!(self, exprs, Expr { kind, span: Span { start, end } }))
    }
    fn mk_stmt(&mut self, kind: StmtKind, start: u32) -> R<StmtId> {
        let end = self.prev_end;
        Ok(mk!(self, stmts, Stmt { kind, span: Span { start, end } }))
    }
    fn mk_pat(&mut self, kind: PatKind, start: u32, end: u32) -> R<PatId> {
        Ok(mk!(self, pats, Pat { kind, span: Span { start, end } }))
    }
    fn ex(&self, id: ExprId) -> Expr {
        self.p.exprs[id.index()]
    }
    fn pt(&self, id: PatId) -> Pat {
        self.p.pats[id.index()]
    }

    // ------------------------------------------------------------ names and scopes

    fn name_of(&self, span: Span) -> Cow<'a, str> {
        name_in(self.src, span)
    }

    fn push_scope(&mut self, flags: u8) {
        if self.nscopes == self.scopes.len() {
            self.scopes.push(Scope::default());
        }
        self.scopes[self.nscopes].reset(flags);
        self.scopes[self.nscopes].ref_base = self.refs.len();
        self.nscopes += 1;
    }
    /// Close the scope. The names that it declares are bound here: they leave `refs`.
    fn pop_scope(&mut self) {
        self.nscopes -= 1;
        let sc = &self.scopes[self.nscopes];
        if sc.names.is_empty() || self.refs.len() <= sc.ref_base {
            return;
        }
        let (src, base) = (self.src, sc.ref_base);
        let mut w = base;
        for r in base..self.refs.len() {
            let sp = self.refs[r];
            if sc.find(&name_in(src, sp)).is_none() {
                self.refs[w] = sp;
                w += 1;
            }
        }
        self.refs.truncate(w);
    }
    /// The name at `span` is used as a value: a later scope binds it or the function lists it as a capture.
    fn add_ref(&mut self, span: Span) {
        if self.mode == Mode::Lazy && self.fn_depth > 0 {
            self.refs.push(span);
        }
    }
    fn funcs_as_var(&self, i: usize) -> bool {
        self.scopes[i].flags & (S_FUNC | S_TOP) != 0
    }

    /// Port of Acorn's `declareName`. `at` is the name, for the error.
    fn declare(&mut self, name: Cow<'a, str>, bind: Bind, at: Span) -> R<()> {
        let top = self.nscopes - 1;
        let mut redeclared = false;
        match bind {
            Bind::Lex => {
                let s = &mut self.scopes[top];
                redeclared = s.flags_of(&name) & (N_LEX | N_FUNC | N_VAR) != 0;
                s.add(name, N_LEX);
            }
            Bind::SimpleCatch => self.scopes[top].add(name, N_LEX | N_CATCH),
            Bind::Func => {
                let as_var = self.funcs_as_var(top);
                let s = &mut self.scopes[top];
                let f = s.flags_of(&name);
                redeclared = if as_var { f & N_LEX != 0 } else { f & (N_LEX | N_VAR) != 0 };
                s.add(name, N_FUNC);
            }
            Bind::Var => {
                // A var can redeclare the implicit arguments binding. Keep the call's arguments for the lazy compiler.
                if self.fn_depth > 0 && name == "arguments" {
                    self.flags |= facts::ARGS;
                }
                for i in (0..=top).rev() {
                    let as_var = self.funcs_as_var(i);
                    let s = &mut self.scopes[i];
                    let f = s.flags_of(&name);
                    if (f & N_LEX != 0 && f & N_CATCH == 0) || (!as_var && f & N_FUNC != 0) {
                        redeclared = true;
                        break;
                    }
                    s.add(name.clone(), N_VAR);
                    if s.flags & S_VAR != 0 {
                        break;
                    }
                }
            }
        }
        if redeclared {
            return Err(self.early("identifier has already been declared", at));
        }
        Ok(())
    }

    /// Reserved words and context rules for a name used as a reference or a binding.
    fn check_word(&mut self, span: Span) -> R<()> {
        let text = self.p.text(span);
        if text == "await" {
            self.await_ident = span.start + 1;
        }
        let escaped = text.as_bytes().contains(&b'\\');
        if !(escaped || self.strict || self.ctx.is_async || self.ctx.is_gen || self.module) {
            return Ok(());
        }
        let name = self.name_of(span);
        if escaped && is_reserved_word(&name) {
            return Err(self.early("keyword must not contain escaped characters", span));
        }
        if self.strict && is_strict_reserved(&name) {
            return Err(self.early("reserved word in strict mode", span));
        }
        if (self.ctx.is_async || self.ctx.static_block || self.module) && name == "await" {
            return Err(self.early("'await' is not an identifier in an async function or a module", span));
        }
        if self.ctx.is_gen && name == "yield" {
            return Err(self.early("'yield' is not an identifier in a generator", span));
        }
        Ok(())
    }

    /// A name that is bound (declared, a parameter, an assignment target in a pattern).
    fn check_binding_name(&mut self, span: Span) -> R<()> {
        self.check_word(span)?;
        if self.strict {
            let n = self.name_of(span);
            if n == "eval" || n == "arguments" {
                return Err(self.early("cannot bind 'eval' or 'arguments' in strict mode", span));
            }
        }
        Ok(())
    }

    /// Call `f` with each bound name in a pattern.
    fn each_name(&mut self, pat: PatId, f: &mut dyn FnMut(&mut Self, Span) -> R<()>) -> R<()> {
        let p = self.pt(pat);
        match p.kind {
            PatKind::Ident => f(self, p.span),
            PatKind::Member(_) | PatKind::Hole => Ok(()),
            PatKind::Assign { target, .. } => self.each_name(target, f),
            PatKind::Rest(inner) => self.each_name(inner, f),
            PatKind::Array(l) => {
                for i in 0..l.len {
                    let id = Id::from_raw_pub(self.p.lists[(l.start + i) as usize]);
                    self.each_name(id, f)?;
                }
                Ok(())
            }
            PatKind::Object(l) => {
                for i in 0..l.len {
                    let pp = self.p.pat_props[Id::<PatProp>::from_raw_pub(self.p.lists[(l.start + i) as usize]).index()];
                    self.each_name(pp.value, f)?;
                }
                Ok(())
            }
        }
    }

    fn declare_pat(&mut self, pat: PatId, bind: Bind) -> R<()> {
        self.each_name(pat, &mut |s, span| {
            s.check_binding_name(span)?;
            let n = s.name_of(span);
            s.declare(n, bind, span)
        })
    }

    /// Declare parameters in the function scope. Returns the first duplicate, if duplicates are allowed here.
    fn declare_params(&mut self, params: List<Pat>, allow_dup: bool) -> R<Option<Span>> {
        let mut first_dup = None;
        for i in 0..params.len {
            let id = Id::from_raw_pub(self.p.lists[(params.start + i) as usize]);
            self.each_name(id, &mut |s, span| {
                s.check_binding_name(span)?;
                let n = s.name_of(span);
                let top = s.nscopes - 1;
                if s.scopes[top].flags_of(&n) & N_PARAM != 0 {
                    if !allow_dup {
                        return Err(s.early("duplicate parameter name not allowed here", span));
                    }
                    first_dup.get_or_insert(span);
                }
                s.scopes[top].add(n, N_VAR | N_PARAM);
                Ok(())
            })?;
        }
        Ok(first_dup)
    }

    // ------------------------------------------------------------ program and statement lists

    fn parse_program(&mut self) -> R<()> {
        self.push_scope(S_VAR | S_TOP);
        let base = self.lbegin();
        let mut prologue = true;
        let mut octal = None;
        while self.tok.kind != Kind::Eof {
            let start = self.tok.start;
            let st = self.parse_item(prologue)?;
            if prologue {
                match self.p.stmts[st.index()].kind {
                    StmtKind::Directive(e) => self.on_directive(e, start, &mut octal, None)?,
                    _ => prologue = false,
                }
            }
            self.lpush(base, st.raw())?;
        }
        self.p.body = self.lend(base);
        self.p.strict = self.strict;
        self.p.flags = self.flags;
        self.pop_scope();
        Ok(())
    }

    /// The module goal: strict code, one top scope where functions are lexical, and `await` as an operator.
    fn parse_module_body(&mut self) -> R<()> {
        self.strict = true;
        self.ctx.is_async = true;
        self.p.module = Some(Box::new(ModuleInfo {
            func: Id::from_raw_pub(1),
            requests: Vec::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            stars: Vec::new(),
            has_tla: false,
        }));
        self.push_scope(S_VAR);
        let base = self.lbegin();
        let mut prologue = true;
        let mut octal = None;
        while self.tok.kind != Kind::Eof {
            let start = self.tok.start;
            let kind = self.tok.kind;
            let st = match kind {
                Kind::Keyword(K::Export) => {
                    prologue = false;
                    self.parse_export_decl()?
                }
                Kind::Keyword(K::Import) if !matches!(self.peek()?.kind, Kind::Punct(P::LParen | P::Dot)) => {
                    prologue = false;
                    self.parse_import_decl()?;
                    None
                }
                _ => Some(self.parse_item(prologue)?),
            };
            let Some(st) = st else { continue };
            if prologue {
                match self.p.stmts[st.index()].kind {
                    StmtKind::Directive(e) => self.on_directive(e, start, &mut octal, None)?,
                    _ => prologue = false,
                }
            }
            self.lpush(base, st.raw())?;
        }
        let body = self.lend(base);
        self.p.body = body;
        self.p.strict = true;
        self.p.flags = self.flags;
        self.finish_exports()?;
        self.pop_scope();
        let has_tla = self.mi().has_tla;
        let span = Span { start: 0, end: self.src.len() as u32 };
        let mode = if has_tla { FuncMode::Async } else { FuncMode::Plain };
        let f = mk!(self, funcs, Func { name: None, params: List::new(0, 0), body: Body::Block(body), kind: FuncKind::Normal, mode, strict: true, simple_params: true, span });
        self.mi().func = f;
        Ok(())
    }

    fn mi(&mut self) -> &mut ModuleInfo {
        self.p.module.as_mut().expect("module parse")
    }

    /// An `await` outside every function of a module makes the module code async.
    fn note_top_level_await(&mut self) {
        if self.module && !self.ctx.in_func {
            self.mi().has_tla = true;
        }
    }

    /// The index of `spec` in the requests of the module (added at the first use).
    fn request(&mut self, spec: Box<str>) -> u32 {
        let m = self.mi();
        if let Some(i) = m.requests.iter().position(|r| *r == spec) {
            return i as u32;
        }
        m.requests.push(spec);
        m.requests.len() as u32 - 1
    }

    /// A string literal as text (an unpaired surrogate becomes U+FFFD).
    fn string_value(&mut self) -> R<(Box<str>, Span)> {
        if !matches!(self.tok.kind, Kind::String { .. }) {
            return Err(self.unexpected());
        }
        let span = self.tspan();
        let mut u = Vec::new();
        self.p.string(span, &mut u).map_err(lex_err)?;
        self.advance()?;
        Ok((String::from_utf16_lossy(&u).into_boxed_str(), span))
    }

    /// `from 'specifier'` and the optional attributes clause.
    // Grammar name (`from` clause); it reads tokens, so it needs `&mut self`.
    #[allow(clippy::wrong_self_convention)]
    fn from_clause(&mut self) -> R<Box<str>> {
        if !self.is_word("from") {
            return Err(self.unexpected());
        }
        self.advance()?;
        let (spec, _) = self.string_value()?;
        self.attributes()?;
        Ok(spec)
    }

    /// An optional import attributes clause: `with { type: 'json' }` or `assert { ... }`. It is checked and ignored.
    fn attributes(&mut self) -> R<()> {
        if !(self.is_kw(K::With) || (self.is_word("assert") && !self.tok.newline_before)) {
            return Ok(());
        }
        self.advance()?;
        self.expect(P::LBrace)?;
        let mut keys: Vec<Box<str>> = Vec::new();
        while !self.is(P::RBrace) {
            let key: Box<str> = match self.tok.kind {
                Kind::Ident | Kind::Keyword(_) => {
                    let n = self.name_of(self.tspan());
                    self.advance()?;
                    n.as_ref().into()
                }
                Kind::String { .. } => self.string_value()?.0,
                _ => return Err(self.unexpected()),
            };
            if keys.contains(&key) {
                return Err(self.early("duplicate import attribute", self.tspan()));
            }
            keys.push(key);
            self.expect(P::Colon)?;
            self.string_value()?;
            if !self.is(P::RBrace) {
                self.expect(P::Comma)?;
            }
        }
        self.advance()
    }

    /// An export name: an identifier name (keywords too) or a string. The bool is true for a string.
    fn module_export_name(&mut self) -> R<(Box<str>, Span, bool)> {
        match self.tok.kind {
            Kind::Ident | Kind::Keyword(_) => {
                let span = self.tspan();
                let n: Box<str> = self.name_of(span).as_ref().into();
                self.advance()?;
                Ok((n, span, false))
            }
            Kind::String { .. } => {
                let span = self.tspan();
                let mut u = Vec::new();
                self.p.string(span, &mut u).map_err(lex_err)?;
                if String::from_utf16(&u).is_err() {
                    return Err(self.syntax("a module export name must be well-formed Unicode", span));
                }
                self.advance()?;
                Ok((String::from_utf16_lossy(&u).into_boxed_str(), span, true))
            }
            _ => Err(self.unexpected()),
        }
    }

    /// The local name of an import: a plain identifier, declared as a lexical binding of the module.
    fn import_binding(&mut self) -> R<Span> {
        if self.tok.kind != Kind::Ident {
            return Err(self.unexpected());
        }
        let span = self.tspan();
        self.check_binding_name(span)?;
        let n = self.name_of(span);
        self.declare(n, Bind::Lex, span)?;
        self.advance()?;
        Ok(span)
    }

    fn parse_import_decl(&mut self) -> R<()> {
        self.advance()?; // `import`
        let mut entries: Vec<(ImportName, Span)> = Vec::new();
        if let Kind::String { .. } = self.tok.kind {
            let (spec, _) = self.string_value()?;
            self.attributes()?;
            self.semicolon()?;
            self.request(spec);
            return Ok(());
        }
        if self.tok.kind == Kind::Ident {
            let local = self.import_binding()?;
            entries.push((ImportName::Name("default".into()), local));
            if self.eat(P::Comma)? {
                if !(self.is(P::Star) || self.is(P::LBrace)) {
                    return Err(self.unexpected());
                }
            } else if !self.is_word("from") {
                return Err(self.unexpected());
            }
        }
        if self.eat(P::Star)? {
            if !self.is_word("as") {
                return Err(self.unexpected());
            }
            self.advance()?;
            let local = self.import_binding()?;
            entries.push((ImportName::Namespace, local));
        } else if self.eat(P::LBrace)? {
            while !self.is(P::RBrace) {
                let tok = self.tok;
                let (name, span, is_str) = self.module_export_name()?;
                let local = if self.is_word("as") {
                    self.advance()?;
                    self.import_binding()?
                } else {
                    // Without `as` the name is the binding: it must be a plain identifier.
                    if is_str || tok.kind != Kind::Ident {
                        return Err(self.syntax("an imported name needs 'as' here", span));
                    }
                    self.check_binding_name(span)?;
                    let n = self.name_of(span);
                    self.declare(n, Bind::Lex, span)?;
                    span
                };
                entries.push((ImportName::Name(name), local));
                if !self.is(P::RBrace) {
                    self.expect(P::Comma)?;
                }
            }
            self.advance()?;
        }
        let spec = self.from_clause()?;
        self.semicolon()?;
        let request = self.request(spec);
        for (name, local) in entries {
            self.mi().imports.push(ImportEntry { request, name, local });
        }
        Ok(())
    }

    fn add_export(&mut self, name: Box<str>, source: ExportSource, at: Span) -> R<()> {
        if !self.export_names.insert(name.clone()) {
            return Err(self.early("duplicate export name", at));
        }
        self.mi().exports.push(ExportEntry { name, source });
        Ok(())
    }

    fn parse_export_decl(&mut self) -> R<Option<StmtId>> {
        self.advance()?; // `export`
        let kind = self.tok.kind;
        match kind {
            Kind::Punct(P::Star) => {
                self.advance()?;
                let alias = if self.is_word("as") {
                    self.advance()?;
                    Some(self.module_export_name()?)
                } else {
                    None
                };
                let spec = self.from_clause()?;
                self.semicolon()?;
                let request = self.request(spec);
                match alias {
                    Some((n, span, _)) => self.add_export(n, ExportSource::Indirect { request, name: ImportName::Namespace }, span)?,
                    None => self.mi().stars.push(request),
                }
                Ok(None)
            }
            Kind::Punct(P::LBrace) => {
                self.advance()?;
                let mut items: Vec<ImportItem> = Vec::new();
                let mut kws = Vec::new();
                while !self.is(P::RBrace) {
                    let tok = self.tok;
                    let (local, lspan, is_str) = self.module_export_name()?;
                    kws.push(tok.kind != Kind::Ident);
                    let (name, nspan) = if self.is_word("as") {
                        self.advance()?;
                        let (n, sp, _) = self.module_export_name()?;
                        (n, sp)
                    } else {
                        (local.clone(), lspan)
                    };
                    items.push((local, lspan, is_str, name, nspan));
                    if !self.is(P::RBrace) {
                        self.expect(P::Comma)?;
                    }
                }
                self.advance()?;
                if self.is_word("from") {
                    let spec = self.from_clause()?;
                    self.semicolon()?;
                    let request = self.request(spec);
                    for (local, _, _, name, nspan) in items {
                        self.add_export(name, ExportSource::Indirect { request, name: ImportName::Name(local) }, nspan)?;
                    }
                } else {
                    self.semicolon()?;
                    for ((_, lspan, is_str, name, nspan), kw) in items.into_iter().zip(kws) {
                        // Without `from` the local name is a reference: a plain identifier.
                        if is_str || kw {
                            return Err(self.syntax("a local export must be an identifier", lspan));
                        }
                        self.check_word(lspan)?;
                        self.local_exports.push(lspan);
                        self.add_export(name, ExportSource::Local(lspan), nspan)?;
                    }
                }
                Ok(None)
            }
            Kind::Keyword(K::Default) => {
                self.advance()?;
                let at = self.tspan();
                let st = if self.is_kw(K::Function) {
                    self.parse_function_decl_in(self.tok.start, false, false, true)?
                } else if self.is_word("async") && {
                    let n = self.peek()?;
                    n.kind == Kind::Keyword(K::Function) && !n.newline_before
                } {
                    let fs = self.tok.start;
                    self.advance()?;
                    self.parse_function_decl_in(fs, true, false, true)?
                } else if self.is_kw(K::Class) {
                    let cs = self.tok.start;
                    if self.peek()?.kind == Kind::Ident {
                        let id = self.parse_class(cs, true)?;
                        self.mk_stmt(StmtKind::Class(id), cs)?
                    } else {
                        let id = self.parse_class(cs, false)?;
                        let e = self.mk_expr(ExprKind::Class(id), cs)?;
                        self.mk_stmt(StmtKind::ExportDefault(e, false), cs)?
                    }
                } else {
                    let es = self.tok.start;
                    let e = self.parse_assign(false, false)?;
                    self.semicolon()?;
                    let hoist = matches!(self.ex(e).kind, ExprKind::Function(_)) && !self.is_paren(e);
                    self.mk_stmt(StmtKind::ExportDefault(e, hoist), es)?
                };
                let source = match self.p.stmts[st.index()].kind {
                    StmtKind::Function(f) => ExportSource::Local(self.p.func(f).name.unwrap_or_default()),
                    StmtKind::Class(c) => ExportSource::Local(self.p.class(c).name.unwrap_or_default()),
                    _ => ExportSource::Default,
                };
                self.add_export("default".into(), source, at)?;
                Ok(Some(st))
            }
            Kind::Keyword(K::Var | K::Const | K::Function | K::Class) => self.export_declaration().map(Some),
            Kind::Ident if self.is_word("async") || (self.is_word("let") && self.let_is_decl(Sc::Top)?) => {
                if self.is_word("async") {
                    let n = self.peek()?;
                    if n.kind != Kind::Keyword(K::Function) || n.newline_before {
                        return Err(self.unexpected());
                    }
                }
                self.export_declaration().map(Some)
            }
            _ => Err(self.unexpected()),
        }
    }

    /// `export var|let|const|function|class|async function ...`: the declaration is a statement, and each name it binds is exported.
    fn export_declaration(&mut self) -> R<StmtId> {
        let st = self.parse_statement(Sc::Top, false)?;
        let mut names: Vec<Span> = Vec::new();
        match self.p.stmts[st.index()].kind {
            StmtKind::Var { decls, .. } => {
                for i in 0..decls.len {
                    let d = *self.p.decl(Id::from_raw_pub(self.p.lists[(decls.start + i) as usize]));
                    self.each_name(d.target, &mut |_, sp| {
                        names.push(sp);
                        Ok(())
                    })?;
                }
            }
            StmtKind::Function(f) => names.extend(self.p.func(f).name),
            StmtKind::Class(c) => names.extend(self.p.class(c).name),
            _ => {}
        }
        for sp in names {
            let n: Box<str> = self.name_of(sp).as_ref().into();
            self.add_export(n, ExportSource::Local(sp), sp)?;
        }
        Ok(st)
    }

    /// At the end of the module: a local export names a declared binding, and an exported import becomes a re-export.
    fn finish_exports(&mut self) -> R<()> {
        for i in 0..self.local_exports.len() {
            let sp = self.local_exports[i];
            let n = self.name_of(sp);
            if self.scopes[0].find(&n).is_none() {
                return Err(self.early("exported name is not declared in the module", sp));
            }
        }
        let m = self.p.module.as_mut().expect("module parse");
        let src = self.p.source;
        for e in &mut m.exports {
            if let ExportSource::Local(sp) = e.source {
                let local = name_in(src, sp);
                if let Some(imp) = m.imports.iter().find(|i| name_in(src, i.local) == local) {
                    e.source = ExportSource::Indirect { request: imp.request, name: imp.name.clone() };
                }
            }
        }
        Ok(())
    }

    /// `import.meta` or `import(specifier, options)`. The current token is `import`.
    fn parse_import_expr(&mut self, in_new: bool) -> R<ExprId> {
        let start = self.tok.start;
        self.advance()?;
        if self.is(P::Dot) {
            self.advance()?;
            if !self.is_word("meta") {
                return Err(self.unexpected());
            }
            if !self.module {
                return Err(self.early("import.meta is only allowed in a module", Span { start, end: self.tok.end }));
            }
            self.advance()?;
            return self.mk_expr(ExprKind::ImportMeta, start);
        }
        if !self.is(P::LParen) || in_new {
            return Err(self.unexpected());
        }
        self.advance()?;
        let arg = self.parse_assign(false, false)?;
        let mut opts = None;
        if self.eat(P::Comma)? && !self.is(P::RParen) {
            opts = Some(self.parse_assign(false, false)?);
            self.eat(P::Comma)?;
        }
        self.expect(P::RParen)?;
        self.mk_expr(ExprKind::ImportCall { arg, opts }, start)
    }

    /// A directive in a prologue. `"use strict"` makes the rest of the code strict.
    fn on_directive(&mut self, e: ExprId, stmt_start: u32, octal: &mut Option<u32>, info: Option<BodyInfo>) -> R<()> {
        if let Some(o) = self.last_octal.take()
            && o >= stmt_start
        {
            octal.get_or_insert(o);
        }
        let span = self.ex(e).span;
        let t = self.p.text(span);
        if t != "\"use strict\"" && t != "'use strict'" {
            return Ok(());
        }
        if let Some(i) = info
            && !i.simple
        {
            return Err(self.early("'use strict' directive in a function with non-simple parameters", span));
        }
        if self.strict {
            return Ok(());
        }
        if let Some(o) = *octal {
            return Err(self.early("octal escape sequences are not allowed in strict mode", Span { start: o, end: o + 1 }));
        }
        self.strict = true;
        if let Some(i) = info {
            // The function name and parameters were read as sloppy code. Check them again.
            if let Some(n) = i.name {
                self.check_binding_name(n)?;
            }
            for k in 0..i.params.len {
                let id = Id::from_raw_pub(self.p.lists[(i.params.start + k) as usize]);
                self.each_name(id, &mut |s, span| s.check_binding_name(span))?;
            }
            if let Some(d) = i.first_dup {
                return Err(self.early("duplicate parameter name not allowed in strict mode", d));
            }
        }
        Ok(())
    }

    /// One statement-list item. `prologue`: a string expression statement is a directive.
    fn parse_item(&mut self, prologue: bool) -> R<StmtId> {
        self.enter()?;
        let r = self.parse_statement(Sc::Top, prologue);
        self.depth -= 1;
        r
    }

    fn parse_stmt(&mut self, sc: Sc) -> R<StmtId> {
        self.enter()?;
        let r = self.parse_statement(sc, false);
        self.depth -= 1;
        r
    }

    fn parse_statement(&mut self, sc: Sc, prologue: bool) -> R<StmtId> {
        let start = self.tok.start;
        match self.tok.kind {
            Kind::Keyword(k) => match k {
                K::Var => self.parse_var_stmt(VarKind::Var),
                K::Const => {
                    if sc != Sc::Top {
                        return Err(self.unexpected());
                    }
                    self.parse_var_stmt(VarKind::Const)
                }
                K::Function => {
                    if sc != Sc::Top && (self.strict || !matches!(sc, Sc::If | Sc::Label)) {
                        return Err(self.syntax("function declaration is not allowed here", self.tspan()));
                    }
                    self.parse_function_decl(start, false, sc != Sc::Top)
                }
                K::Class => {
                    if sc != Sc::Top {
                        return Err(self.unexpected());
                    }
                    let id = self.parse_class(start, true)?;
                    self.mk_stmt(StmtKind::Class(id), start)
                }
                K::If => self.parse_if(),
                K::For => self.parse_for(),
                K::While => {
                    self.advance()?;
                    self.expect(P::LParen)?;
                    let test = self.parse_expression(false)?;
                    self.expect(P::RParen)?;
                    let body = self.parse_loop_body()?;
                    self.mk_stmt(StmtKind::While { test, body }, start)
                }
                K::Do => {
                    self.advance()?;
                    let body = self.parse_loop_body()?;
                    if !self.is_kw(K::While) {
                        return Err(self.unexpected());
                    }
                    self.advance()?;
                    self.expect(P::LParen)?;
                    let test = self.parse_expression(false)?;
                    self.expect(P::RParen)?;
                    self.eat(P::Semi)?;
                    self.mk_stmt(StmtKind::DoWhile { body, test }, start)
                }
                K::Return => {
                    if !self.ctx.in_func {
                        return Err(self.early("'return' outside of a function", self.tspan()));
                    }
                    self.advance()?;
                    let arg = if self.is(P::Semi) || self.is(P::RBrace) || self.tok.kind == Kind::Eof || self.tok.newline_before {
                        None
                    } else {
                        Some(self.parse_expression(false)?)
                    };
                    self.semicolon()?;
                    self.mk_stmt(StmtKind::Return(arg), start)
                }
                K::Break | K::Continue => self.parse_break_continue(k == K::Break),
                K::Throw => {
                    self.advance()?;
                    if self.tok.newline_before {
                        return Err(self.syntax("illegal newline after throw", self.tspan()));
                    }
                    let arg = self.parse_expression(false)?;
                    self.semicolon()?;
                    self.mk_stmt(StmtKind::Throw(arg), start)
                }
                K::Try => self.parse_try(),
                K::Switch => self.parse_switch(),
                K::With => {
                    if self.strict {
                        return Err(self.early("'with' in strict mode", self.tspan()));
                    }
                    self.advance()?;
                    self.expect(P::LParen)?;
                    let obj = self.parse_expression(false)?;
                    self.expect(P::RParen)?;
                    self.flags |= facts::WITH;
                    self.with_depth += 1;
                    let body = self.parse_stmt(Sc::Other);
                    self.with_depth -= 1;
                    self.mk_stmt(StmtKind::With { obj, body: body? }, start)
                }
                K::Debugger => {
                    self.advance()?;
                    self.semicolon()?;
                    self.mk_stmt(StmtKind::Debugger, start)
                }
                K::Import => {
                    let n = self.peek()?;
                    if matches!(n.kind, Kind::Punct(P::LParen) | Kind::Punct(P::Dot)) {
                        self.parse_expr_statement(start, prologue, sc)
                    } else {
                        Err(self.syntax("import declarations are only allowed at the top level of a module", self.tspan()))
                    }
                }
                K::Export => Err(self.syntax("export declarations are only allowed at the top level of a module", self.tspan())),
                _ => self.parse_expr_statement(start, prologue, sc),
            },
            Kind::Punct(P::LBrace) => {
                self.push_scope(0);
                let list = self.parse_block_list()?;
                self.pop_scope();
                self.mk_stmt(StmtKind::Block(list), start)
            }
            Kind::Punct(P::Semi) => {
                self.advance()?;
                self.mk_stmt(StmtKind::Empty, start)
            }
            Kind::Ident if !self.tok.escapes => {
                if self.text() == "let" && self.let_is_decl(sc)? {
                    if sc != Sc::Top {
                        return Err(self.syntax("lexical declaration cannot appear in a single-statement context", self.tspan()));
                    }
                    return self.parse_var_stmt(VarKind::Let);
                }
                if self.text() == "async" {
                    let n = self.peek()?;
                    if n.kind == Kind::Keyword(K::Function) && !n.newline_before {
                        if sc != Sc::Top {
                            return Err(self.unexpected());
                        }
                        self.advance()?;
                        return self.parse_function_decl(start, true, false);
                    }
                }
                self.parse_expr_statement(start, prologue, sc)
            }
            _ => self.parse_expr_statement(start, prologue, sc),
        }
    }

    /// Is the `let` at the current token the start of a declaration? (Acorn's `isLet`.)
    fn let_is_decl(&mut self, sc: Sc) -> R<bool> {
        let n = self.peek()?;
        Ok(match n.kind {
            Kind::Punct(P::LBracket) => true,
            _ if sc != Sc::Top => false,
            Kind::Punct(P::LBrace) | Kind::Ident => true,
            Kind::Keyword(K::In | K::Instanceof) => false,
            Kind::Keyword(_) => true,
            _ => false,
        })
    }

    fn parse_expr_statement(&mut self, start: u32, prologue: bool, sc: Sc) -> R<StmtId> {
        // `arguments:` in a field initializer is a label, not a use of `arguments`.
        if self.ctx.field_init && self.tok.kind == Kind::Ident && self.peek()?.kind == Kind::Punct(P::Colon) {
            let label = self.tspan();
            self.advance()?;
            return self.parse_labeled(start, label, sc);
        }
        let e = self.parse_expression(false)?;
        let ex = self.ex(e);
        if matches!(ex.kind, ExprKind::Ident) && self.is(P::Colon) && !self.is_paren(e) {
            return self.parse_labeled(start, ex.span, sc);
        }
        self.semicolon()?;
        if prologue && matches!(ex.kind, ExprKind::String) && !self.is_paren(e) {
            return self.mk_stmt(StmtKind::Directive(e), start);
        }
        self.mk_stmt(StmtKind::Expr(e), start)
    }

    fn parse_labeled(&mut self, start: u32, label: Span, sc: Sc) -> R<StmtId> {
        // The label was read as the name of a variable: it is not.
        if self.refs.last() == Some(&label) {
            self.refs.pop();
        }
        self.check_word(label)?;
        let name = self.name_of(label);
        if self.labels[self.label_base..].iter().any(|l| l.name.as_deref() == Some(&*name)) {
            return Err(self.early("label is already declared", label));
        }
        self.advance()?; // `:`
        let kind = match self.tok.kind {
            Kind::Keyword(K::For | K::While | K::Do) => L_LOOP,
            Kind::Keyword(K::Switch) => L_SWITCH,
            _ => 0,
        };
        // `a: b: while (...)`: the earlier labels on the same statement take the same kind.
        let here = self.tok.start;
        for l in self.labels[self.label_base..].iter_mut().rev() {
            if l.stmt_start == start {
                l.stmt_start = here;
                l.kind = kind;
            } else {
                break;
            }
        }
        self.labels.push(Label { name: Some(name), kind, stmt_start: here });
        // A label body allows a sloppy function declaration, but not inside `if` or a loop body.
        let r = self.parse_stmt(if matches!(sc, Sc::Top | Sc::Label) { Sc::Label } else { Sc::Other });
        self.labels.pop();
        let body = r?;
        self.mk_stmt(StmtKind::Labeled { label, body }, start)
    }

    fn parse_loop_body(&mut self) -> R<StmtId> {
        self.labels.push(Label { name: None, kind: L_LOOP, stmt_start: u32::MAX });
        let r = self.parse_stmt(Sc::Other);
        self.labels.pop();
        r
    }

    fn parse_break_continue(&mut self, is_break: bool) -> R<StmtId> {
        let start = self.tok.start;
        self.advance()?;
        let label = if self.tok.kind == Kind::Ident && !self.tok.newline_before {
            let s = self.tspan();
            self.advance()?;
            Some(s)
        } else {
            None
        };
        self.semicolon()?;
        let name = label.map(|s| self.name_of(s));
        let mut found = false;
        for l in self.labels[self.label_base..].iter().rev() {
            if name.is_none() || l.name.as_deref() == name.as_deref() {
                if l.kind != 0 && (is_break || l.kind == L_LOOP) {
                    found = true;
                    break;
                }
                if name.is_some() && is_break {
                    found = true;
                    break;
                }
            }
        }
        if !found {
            let span = Span { start, end: self.prev_end };
            return Err(self.early(if is_break { "'break' without a matching loop, switch or label" } else { "'continue' without a matching loop or label" }, span));
        }
        self.mk_stmt(if is_break { StmtKind::Break(label) } else { StmtKind::Continue(label) }, start)
    }

    fn parse_if(&mut self) -> R<StmtId> {
        let start = self.tok.start;
        self.advance()?;
        self.expect(P::LParen)?;
        let test = self.parse_expression(false)?;
        self.expect(P::RParen)?;
        let cons = self.parse_stmt(Sc::If)?;
        let alt = if self.is_kw(K::Else) {
            self.advance()?;
            Some(self.parse_stmt(Sc::If)?)
        } else {
            None
        };
        self.mk_stmt(StmtKind::If { test, cons, alt }, start)
    }

    /// `{ ... }` with the current token at `{`. The caller opens the scope.
    fn parse_block_list(&mut self) -> R<List<Stmt>> {
        self.expect(P::LBrace)?;
        let base = self.lbegin();
        while !self.is(P::RBrace) {
            if self.tok.kind == Kind::Eof {
                return Err(self.unexpected());
            }
            let st = self.parse_item(false)?;
            self.lpush(base, st.raw())?;
        }
        self.advance()?;
        Ok(self.lend(base))
    }

    fn parse_try(&mut self) -> R<StmtId> {
        let start = self.tok.start;
        self.advance()?;
        if !self.is(P::LBrace) {
            return Err(self.unexpected());
        }
        let bstart = self.tok.start;
        self.push_scope(0);
        let list = self.parse_block_list()?;
        self.pop_scope();
        let block = self.mk_stmt(StmtKind::Block(list), bstart)?;
        let mut handler = None;
        if self.is_kw(K::Catch) {
            let cstart = self.tok.start;
            self.advance()?;
            let (param, simple);
            if self.eat(P::LParen)? {
                let pat = self.parse_binding_atom()?;
                simple = matches!(self.pt(pat).kind, PatKind::Ident);
                self.push_scope(if simple { S_CATCH } else { 0 });
                self.declare_pat(pat, if simple { Bind::SimpleCatch } else { Bind::Lex })?;
                self.expect(P::RParen)?;
                param = Some(pat);
            } else {
                self.push_scope(0);
                param = None;
            }
            if !self.is(P::LBrace) {
                return Err(self.unexpected());
            }
            let b2 = self.tok.start;
            let list = self.parse_block_list()?; // the catch parameter and the block share one scope
            self.pop_scope();
            let body = self.mk_stmt(StmtKind::Block(list), b2)?;
            let id = mk!(self, catches, Catch { param, body, span: Span { start: cstart, end: self.prev_end } });
            handler = Some(id);
        }
        let mut finalizer = None;
        if self.is_kw(K::Finally) {
            self.advance()?;
            if !self.is(P::LBrace) {
                return Err(self.unexpected());
            }
            let fstart = self.tok.start;
            self.push_scope(0);
            let list = self.parse_block_list()?;
            self.pop_scope();
            finalizer = Some(self.mk_stmt(StmtKind::Block(list), fstart)?);
        }
        if handler.is_none() && finalizer.is_none() {
            return Err(self.syntax("missing catch or finally clause", self.tspan()));
        }
        self.mk_stmt(StmtKind::Try { block, handler, finalizer }, start)
    }

    fn parse_switch(&mut self) -> R<StmtId> {
        let start = self.tok.start;
        self.advance()?;
        self.expect(P::LParen)?;
        let disc = self.parse_expression(false)?;
        self.expect(P::RParen)?;
        self.expect(P::LBrace)?;
        self.push_scope(0);
        self.labels.push(Label { name: None, kind: L_SWITCH, stmt_start: u32::MAX });
        let cbase = self.lbegin();
        let mut seen_default = false;
        while !self.is(P::RBrace) {
            let cstart = self.tok.start;
            let test = if self.is_kw(K::Case) {
                self.advance()?;
                Some(self.parse_expression(false)?)
            } else if self.is_kw(K::Default) {
                if seen_default {
                    return Err(self.syntax("multiple default clauses", self.tspan()));
                }
                seen_default = true;
                self.advance()?;
                None
            } else {
                return Err(self.unexpected());
            };
            self.expect(P::Colon)?;
            let sbase = self.lbegin();
            while !(self.is(P::RBrace) || self.is_kw(K::Case) || self.is_kw(K::Default)) {
                if self.tok.kind == Kind::Eof {
                    return Err(self.unexpected());
                }
                let st = self.parse_item(false)?;
                self.lpush(sbase, st.raw())?;
            }
            let body = self.lend(sbase);
            let id: Id<Case> = mk!(self, cases, Case { test, body, span: Span { start: cstart, end: self.prev_end } });
            self.lpush(cbase, id.raw())?;
        }
        self.advance()?;
        let cases = self.lend(cbase);
        self.labels.pop();
        self.pop_scope();
        self.mk_stmt(StmtKind::Switch { disc, cases }, start)
    }

    // ------------------------------------------------------------ var, for

    fn parse_var_stmt(&mut self, kind: VarKind) -> R<StmtId> {
        let start = self.tok.start;
        self.advance()?;
        let (decls, _) = self.parse_var_decls(kind, false)?;
        self.semicolon()?;
        self.mk_stmt(StmtKind::Var { kind, decls }, start)
    }

    /// Declarators after `var`/`let`/`const`. In a `for` head a missing initializer is returned
    /// (it is an error only if the head turns out to be a plain `for`).
    fn parse_var_decls(&mut self, kind: VarKind, for_head: bool) -> R<(List<Declarator>, Option<Span>)> {
        let base = self.lbegin();
        let mut missing = None;
        loop {
            let dstart = self.tok.start;
            let target = self.parse_binding_atom()?;
            if kind != VarKind::Var {
                self.each_name(target, &mut |s, span| {
                    if s.name_of(span) == "let" {
                        return Err(s.early("'let' is not allowed as a lexically bound name", span));
                    }
                    Ok(())
                })?;
            }
            self.declare_pat(target, if kind == VarKind::Var { Bind::Var } else { Bind::Lex })?;
            let init = if self.eat(P::Assign)? { Some(self.parse_assign(for_head, false)?) } else { None };
            if init.is_none() && (kind == VarKind::Const || !matches!(self.pt(target).kind, PatKind::Ident)) {
                let span = self.pt(target).span;
                if for_head {
                    missing.get_or_insert(span);
                } else {
                    return Err(self.syntax("missing initializer in declaration", span));
                }
            }
            let id: Id<Declarator> = mk!(self, decls, Declarator { target, init, span: Span { start: dstart, end: self.prev_end } });
            self.lpush(base, id.raw())?;
            if !self.eat(P::Comma)? {
                break;
            }
        }
        Ok((self.lend(base), missing))
    }

    fn parse_for(&mut self) -> R<StmtId> {
        let start = self.tok.start;
        self.advance()?;
        let is_await = if self.is_word("await") {
            if !self.ctx.is_async {
                return Err(self.unexpected());
            }
            self.note_top_level_await();
            self.advance()?;
            true
        } else {
            false
        };
        self.expect(P::LParen)?;
        self.push_scope(0);
        let r = self.parse_for_rest(start, is_await);
        self.pop_scope();
        r
    }

    fn parse_for_rest(&mut self, start: u32, is_await: bool) -> R<StmtId> {
        // The head.
        if self.is(P::Semi) {
            if is_await {
                return Err(self.unexpected());
            }
            return self.parse_for_tail(start, ForInit::None);
        }
        let is_let = self.is_word("let") && self.let_is_decl(Sc::Top)?;
        let vkind = match self.tok.kind {
            Kind::Keyword(K::Var) => Some(VarKind::Var),
            Kind::Keyword(K::Const) => Some(VarKind::Const),
            Kind::Ident if is_let => Some(VarKind::Let),
            _ => None,
        };
        if let Some(kind) = vkind {
            let vstart = self.tok.start;
            self.advance()?;
            let (decls, missing) = self.parse_var_decls(kind, true)?;
            let var = self.mk_stmt(StmtKind::Var { kind, decls }, vstart)?;
            let of = self.is_word("of");
            if of || self.is_kw(K::In) {
                if decls.len != 1 {
                    return Err(self.syntax("only one declaration is allowed in a for-in or for-of head", Span { start: vstart, end: self.prev_end }));
                }
                let d = *self.p.decl(Id::from_raw_pub(self.p.lists[decls.start as usize]));
                if d.init.is_some() {
                    // Annex B.3.5: `for (var a = 1 in o)` in sloppy code.
                    let simple = matches!(self.pt(d.target).kind, PatKind::Ident);
                    if of || self.strict || kind != VarKind::Var || !simple {
                        return Err(self.syntax("for-in or for-of loop variable declaration may not have an initializer", d.span));
                    }
                }
                return self.parse_for_in_of(start, ForLeft::Var(var), of, is_await);
            }
            if is_await {
                return Err(self.unexpected());
            }
            if let Some(span) = missing {
                return Err(self.syntax("missing initializer in declaration", span));
            }
            return self.parse_for_tail(start, ForInit::Var(var));
        }
        // An expression.
        let estart = self.tok.start;
        let outer = std::mem::take(&mut self.cover);
        self.for_await_head = is_await;
        let first = self.parse_assign(true, true);
        self.for_await_head = false;
        let first = first?;
        let of = self.is_word("of");
        if of || self.is_kw(K::In) {
            let ex = self.ex(first);
            if of && !is_await && matches!(ex.kind, ExprKind::Ident) && self.p.text(ex.span) == "async" && !self.is_paren(first) {
                return Err(self.syntax("the left-hand side of a for-of loop may not be 'async'", ex.span));
            }
            if is_await && !of {
                return Err(self.unexpected());
            }
            if matches!(ex.kind, ExprKind::Assign { .. }) {
                return Err(self.syntax("invalid left-hand side in a for-in or for-of head", ex.span));
            }
            let pat = self.pattern_of(first, false)?;
            self.finish_cover()?;
            self.cover = outer;
            return self.parse_for_in_of(start, ForLeft::Pat(pat), of, is_await);
        }
        if is_await {
            return Err(self.unexpected());
        }
        self.finish_cover()?;
        self.cover = outer;
        let mut init = first;
        if self.is(P::Comma) {
            let base = self.lbegin();
            self.lpush(base, first.raw())?;
            while self.eat(P::Comma)? {
                let e = self.parse_assign(true, false)?;
                self.lpush(base, e.raw())?;
            }
            let list = self.lend(base);
            init = self.mk_expr(ExprKind::Seq(list), estart)?;
        }
        self.parse_for_tail(start, ForInit::Expr(init))
    }

    fn parse_for_tail(&mut self, start: u32, init: ForInit) -> R<StmtId> {
        self.expect(P::Semi)?;
        let test = if self.is(P::Semi) { None } else { Some(self.parse_expression(false)?) };
        self.expect(P::Semi)?;
        let update = if self.is(P::RParen) { None } else { Some(self.parse_expression(false)?) };
        self.expect(P::RParen)?;
        let body = self.parse_loop_body()?;
        self.mk_stmt(StmtKind::For { init, test, update, body }, start)
    }

    fn parse_for_in_of(&mut self, start: u32, left: ForLeft, of: bool, is_await: bool) -> R<StmtId> {
        self.advance()?; // `of` or `in`
        let right = if of { self.parse_assign(false, false)? } else { self.parse_expression(false)? };
        self.expect(P::RParen)?;
        let body = self.parse_loop_body()?;
        if of {
            self.mk_stmt(StmtKind::ForOf { left, right, body, is_await }, start)
        } else {
            self.mk_stmt(StmtKind::ForIn { left, right, body }, start)
        }
    }

    // ------------------------------------------------------------ binding patterns

    fn binding_ident(&mut self) -> R<PatId> {
        if self.tok.kind != Kind::Ident {
            return Err(self.unexpected());
        }
        let span = self.tspan();
        self.check_binding_name(span)?;
        self.advance()?;
        self.mk_pat(PatKind::Ident, span.start, span.end)
    }

    fn parse_binding_atom(&mut self) -> R<PatId> {
        self.enter()?;
        let r = self.binding_atom_inner();
        self.depth -= 1;
        r
    }

    fn binding_atom_inner(&mut self) -> R<PatId> {
        let start = self.tok.start;
        match self.tok.kind {
            Kind::Ident => self.binding_ident(),
            Kind::Punct(P::LBracket) => {
                self.advance()?;
                let base = self.lbegin();
                while !self.is(P::RBracket) {
                    if self.is(P::Comma) {
                        let s = self.tok.start;
                        let hole = self.mk_pat(PatKind::Hole, s, s)?;
                        self.lpush(base, hole.raw())?;
                        self.advance()?;
                        continue;
                    }
                    if self.is(P::Ellipsis) {
                        let rs = self.tok.start;
                        self.advance()?;
                        let inner = self.parse_binding_atom()?;
                        let rest = self.mk_pat(PatKind::Rest(inner), rs, self.prev_end)?;
                        self.lpush(base, rest.raw())?;
                        if !self.is(P::RBracket) {
                            return Err(self.syntax("rest element must be last", self.tspan()));
                        }
                        break;
                    }
                    let el = self.parse_binding_element()?;
                    self.lpush(base, el.raw())?;
                    if !self.is(P::RBracket) {
                        self.expect(P::Comma)?;
                    }
                }
                self.advance()?;
                let list = self.lend(base);
                self.mk_pat(PatKind::Array(list), start, self.prev_end)
            }
            Kind::Punct(P::LBrace) => {
                self.advance()?;
                let base = self.lbegin();
                while !self.is(P::RBrace) {
                    let pstart = self.tok.start;
                    if self.is(P::Ellipsis) {
                        self.advance()?;
                        let inner = self.binding_ident()?;
                        let rest = self.mk_pat(PatKind::Rest(inner), pstart, self.prev_end)?;
                        let pp: Id<PatProp> = mk!(self, pat_props, PatProp { key: Key::None, value: rest, span: Span { start: pstart, end: self.prev_end } });
                        self.lpush(base, pp.raw())?;
                        if !self.is(P::RBrace) {
                            return Err(self.syntax("rest element must be last", self.tspan()));
                        }
                        break;
                    }
                    let kt = self.tok;
                    let (key, plain) = self.parse_prop_key()?;
                    let value = if self.eat(P::Colon)? {
                        self.parse_binding_element()?
                    } else {
                        if !plain {
                            return Err(self.syntax("unexpected token in shorthand binding", Span { start: kt.start, end: kt.end }));
                        }
                        let span = Span { start: kt.start, end: kt.end };
                        self.check_binding_name(span)?;
                        let id = self.mk_pat(PatKind::Ident, span.start, span.end)?;
                        self.with_default(id)?
                    };
                    let pp = mk!(self, pat_props, PatProp { key, value, span: Span { start: pstart, end: self.prev_end } });
                    self.lpush(base, pp.raw())?;
                    if !self.is(P::RBrace) {
                        self.expect(P::Comma)?;
                    }
                }
                self.advance()?;
                let list = self.lend(base);
                self.mk_pat(PatKind::Object(list), start, self.prev_end)
            }
            _ => Err(self.unexpected()),
        }
    }

    fn parse_binding_element(&mut self) -> R<PatId> {
        let atom = self.parse_binding_atom()?;
        self.with_default(atom)
    }

    fn with_default(&mut self, target: PatId) -> R<PatId> {
        if !self.is(P::Assign) {
            return Ok(target);
        }
        self.advance()?;
        let default = self.parse_assign(false, false)?;
        let start = self.pt(target).span.start;
        self.mk_pat(PatKind::Assign { target, default }, start, self.prev_end)
    }

    // ------------------------------------------------------------ cover grammar: expression -> pattern

    /// Raise the first pending `{a = 1}` or duplicate `__proto__` that no pattern took.
    fn finish_cover(&mut self) -> R<()> {
        if self.cover.shorthand > 0 {
            let at = self.cover.first_shorthand;
            return Err(self.syntax("shorthand property assignment is valid only in a destructuring pattern", Span { start: at, end: at + 1 }));
        }
        if self.cover.proto > 0 {
            let at = self.cover.first_proto;
            return Err(self.early("duplicate __proto__ in an object literal", Span { start: at, end: at + 1 }));
        }
        Ok(())
    }

    fn check_assign_name(&self, span: Span) -> R<()> {
        if self.strict {
            let n = self.name_of(span);
            if n == "eval" || n == "arguments" {
                return Err(self.early("cannot assign to 'eval' or 'arguments' in strict mode", span));
            }
        }
        Ok(())
    }

    /// Is the expression an identifier or a member access (parentheses allowed)? For `x++`, `x += 1`.
    fn check_simple_target(&self, e: ExprId, msg: &'static str) -> R<()> {
        let ex = self.ex(e);
        match ex.kind {
            ExprKind::Ident => self.check_assign_name(ex.span),
            ExprKind::Member { optional: false, .. } | ExprKind::Index { optional: false, .. } | ExprKind::PrivateMember { optional: false, .. } => Ok(()),
            _ => Err(self.syntax(msg, ex.span)),
        }
    }

    /// Convert an expression to an assignment target (`binding = false`) or a binding (`binding = true`).
    fn pattern_of(&mut self, e: ExprId, binding: bool) -> R<PatId> {
        self.enter()?;
        let r = self.pattern_of_inner(e, binding);
        self.depth -= 1;
        r
    }

    fn pattern_of_inner(&mut self, e: ExprId, binding: bool) -> R<PatId> {
        let ex = self.ex(e);
        let (s, en) = (ex.span.start, ex.span.end);
        // In parentheses only a name or a member access is a target (`(a) = 1`, `[(a.b)] = x`), and not a binding: `({a}) = 1` is an error.
        if self.is_paren(e)
            && (binding || !matches!(ex.kind, ExprKind::Ident | ExprKind::Member { optional: false, .. } | ExprKind::Index { optional: false, .. } | ExprKind::PrivateMember { optional: false, .. }))
        {
            return Err(self.syntax("invalid parenthesized assignment pattern", ex.span));
        }
        match ex.kind {
            ExprKind::Ident => {
                if !binding {
                    self.check_assign_name(ex.span)?;
                }
                self.mk_pat(PatKind::Ident, s, en)
            }
            ExprKind::Member { optional: false, .. } | ExprKind::Index { optional: false, .. } | ExprKind::PrivateMember { optional: false, .. } if !binding => {
                self.mk_pat(PatKind::Member(e), s, en)
            }
            ExprKind::Array(list) => {
                let base = self.lbegin();
                let n = list.len;
                for i in 0..n {
                    let el = Id::from_raw_pub(self.p.lists[(list.start + i) as usize]);
                    let elx = self.ex(el);
                    let pat = match elx.kind {
                        ExprKind::Hole => self.mk_pat(PatKind::Hole, elx.span.start, elx.span.end)?,
                        ExprKind::Spread(arg) => {
                            if i + 1 != n || self.spread_commas.contains(&s) {
                                return Err(self.syntax("rest element must be last", elx.span));
                            }
                            if matches!(self.ex(arg).kind, ExprKind::Assign { .. }) {
                                return Err(self.syntax("rest element cannot have a default", elx.span));
                            }
                            let inner = self.pattern_of(arg, binding)?;
                            self.mk_pat(PatKind::Rest(inner), elx.span.start, elx.span.end)?
                        }
                        _ => self.pattern_of(el, binding)?,
                    };
                    self.lpush(base, pat.raw())?;
                }
                let l = self.lend(base);
                self.mk_pat(PatKind::Array(l), s, en)
            }
            ExprKind::Object(list) => {
                let base = self.lbegin();
                let n = list.len;
                let (mut shorthand, mut protos) = (0u32, 0u32);
                for i in 0..n {
                    let pr = *self.p.prop(Id::from_raw_pub(self.p.lists[(list.start + i) as usize]));
                    let pp: Id<PatProp> = match pr.kind {
                        PropKind::Init | PropKind::Shorthand => {
                            if pr.kind == PropKind::Shorthand && matches!(self.ex(pr.value).kind, ExprKind::Assign { .. }) {
                                shorthand += 1;
                            }
                            if pr.kind == PropKind::Init && self.is_proto_key(pr.key) {
                                protos += 1;
                            }
                            let value = self.pattern_of(pr.value, binding)?;
                            mk!(self, pat_props, PatProp { key: pr.key, value, span: pr.span })
                        }
                        PropKind::Spread => {
                            if i + 1 != n || self.spread_commas.contains(&s) {
                                return Err(self.syntax("rest element must be last", pr.span));
                            }
                            let arg = self.pattern_of(pr.value, binding)?;
                            if !matches!(self.pt(arg).kind, PatKind::Ident | PatKind::Member(_)) {
                                return Err(self.syntax("invalid rest element in an object pattern", pr.span));
                            }
                            let rest = self.mk_pat(PatKind::Rest(arg), pr.span.start, pr.span.end)?;
                            mk!(self, pat_props, PatProp { key: Key::None, value: rest, span: pr.span })
                        }
                        _ => return Err(self.syntax("an object pattern cannot contain a method, getter or setter", pr.span)),
                    };
                    self.lpush(base, pp.raw())?;
                }
                // This object takes its `{a = 1}` and duplicate `__proto__` out of the pending list.
                self.cover.shorthand = self.cover.shorthand.saturating_sub(shorthand);
                self.cover.proto = self.cover.proto.saturating_sub(protos.saturating_sub(1));
                let l = self.lend(base);
                self.mk_pat(PatKind::Object(l), s, en)
            }
            ExprKind::Assign { op: AssignOp::Assign, target, value } => {
                if binding {
                    self.check_binding_pat(target)?;
                }
                self.mk_pat(PatKind::Assign { target, default: value }, s, en)
            }
            _ => Err(self.syntax(if binding { "invalid destructuring or parameter target" } else { "invalid assignment target" }, ex.span)),
        }
    }

    /// A pattern built for assignment must not have member targets if it becomes a binding.
    fn check_binding_pat(&mut self, pat: PatId) -> R<()> {
        let p = self.pt(pat);
        match p.kind {
            PatKind::Member(_) => Err(self.syntax("invalid binding target", p.span)),
            PatKind::Assign { target, .. } => self.check_binding_pat(target),
            PatKind::Rest(i) => self.check_binding_pat(i),
            PatKind::Array(l) => {
                for i in 0..l.len {
                    self.check_binding_pat(Id::from_raw_pub(self.p.lists[(l.start + i) as usize]))?;
                }
                Ok(())
            }
            PatKind::Object(l) => {
                for i in 0..l.len {
                    let pp = self.p.pat_props[Id::<PatProp>::from_raw_pub(self.p.lists[(l.start + i) as usize]).index()];
                    self.check_binding_pat(pp.value)?;
                }
                Ok(())
            }
            PatKind::Ident | PatKind::Hole => Ok(()),
        }
    }

    fn is_proto_key(&self, key: Key) -> bool {
        match key {
            Key::Name(s) => self.name_of(s) == "__proto__",
            Key::Str(s) => {
                let t = self.src.get(s.start as usize..s.end as usize).unwrap_or("");
                if !t.as_bytes().contains(&b'\\') {
                    &t[1..t.len() - 1] == "__proto__"
                } else {
                    let mut v = Vec::new();
                    self.p.string(s, &mut v).is_ok() && String::from_utf16_lossy(&v) == "__proto__"
                }
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------ expressions

    fn parse_expression(&mut self, no_in: bool) -> R<ExprId> {
        let start = self.tok.start;
        let first = self.parse_assign(no_in, false)?;
        if !self.is(P::Comma) {
            return Ok(first);
        }
        let base = self.lbegin();
        self.lpush(base, first.raw())?;
        while self.eat(P::Comma)? {
            let e = self.parse_assign(no_in, false)?;
            self.lpush(base, e.raw())?;
        }
        let list = self.lend(base);
        self.mk_expr(ExprKind::Seq(list), start)
    }

    fn is_arrow(&self, e: ExprId) -> bool {
        matches!(self.ex(e).kind, ExprKind::Function(f) if self.p.func(f).kind == FuncKind::Arrow) && !self.is_paren(e)
    }

    /// Was the expression written in parentheses? The newest expressions are the common question: one comparison answers them.
    fn is_paren(&self, e: ExprId) -> bool {
        match self.parens.last() {
            Some(&last) if e.raw() <= last => self.parens.binary_search(&e.raw()).is_ok(),
            _ => false,
        }
    }

    /// AssignmentExpression. `pass`: this is an element of an array or object, or an item that may become
    /// arrow parameters; pending cover errors go to the caller, who owns them.
    fn parse_assign(&mut self, no_in: bool, pass: bool) -> R<ExprId> {
        self.enter()?;
        let outer = if pass { None } else { Some(std::mem::take(&mut self.cover)) };
        let saved_no_in = std::mem::replace(&mut self.no_in, no_in);
        let r = self.assign_inner(no_in, pass);
        self.no_in = saved_no_in;
        self.depth -= 1;
        let e = r?;
        if let Some(o) = outer {
            self.finish_cover()?;
            self.cover = o;
        }
        Ok(e)
    }

    fn assign_inner(&mut self, no_in: bool, _pass: bool) -> R<ExprId> {
        let start = self.tok.start;
        if self.ctx.is_gen && self.is_word("yield") {
            return self.parse_yield(no_in, start);
        }
        if matches!(self.tok.kind, Kind::Punct(P::LParen) | Kind::Ident) {
            self.arrow_at = start;
        }
        let left = self.parse_cond(no_in)?;
        if self.is_arrow(left) {
            return Ok(left);
        }
        let Kind::Punct(p) = self.tok.kind else { return Ok(left) };
        let Some(op) = assign_op(p) else { return Ok(left) };
        let target = if op == AssignOp::Assign {
            self.pattern_of(left, false)?
        } else {
            self.check_simple_target(left, "invalid assignment target")?;
            self.pattern_of(left, false)?
        };
        self.advance()?;
        let value = self.parse_assign(no_in, false)?;
        self.mk_expr(ExprKind::Assign { op, target, value }, start)
    }

    /// `yield`, `yield x` or `yield* x`. The current token is `yield`.
    fn parse_yield(&mut self, no_in: bool, start: u32) -> R<ExprId> {
        // A yield in parameters is an error, as an await is: they share `await_pos`.
        if self.await_pos == 0 {
            self.await_pos = start + 1;
        }
        self.advance()?;
        if self.tok.newline_before || !(self.is(P::Star) || starts_expr(self.tok.kind)) {
            return self.mk_expr(ExprKind::Yield { arg: None, delegate: false }, start);
        }
        let delegate = self.eat(P::Star)?;
        let arg = self.parse_assign(no_in, false)?;
        self.mk_expr(ExprKind::Yield { arg: Some(arg), delegate }, start)
    }

    fn parse_cond(&mut self, no_in: bool) -> R<ExprId> {
        let start = self.tok.start;
        let test = self.parse_binary(0, no_in)?;
        if self.is_arrow(test) || !self.is(P::Question) {
            return Ok(test);
        }
        self.advance()?;
        let cons = self.parse_assign(false, false)?;
        self.expect(P::Colon)?;
        let alt = self.parse_assign(no_in, false)?;
        self.mk_expr(ExprKind::Cond { test, cons, alt }, start)
    }

    fn parse_binary(&mut self, min: u8, no_in: bool) -> R<ExprId> {
        let start = self.tok.start;
        let mut left = if self.tok.kind == Kind::PrivateName {
            // `#x in obj`
            if no_in || min >= PREC_REL || (self.privs.is_empty() && self.mode != Mode::Function) {
                return Err(self.unexpected());
            }
            let name = self.tspan();
            self.use_private(name)?;
            self.advance()?;
            if !self.is_kw(K::In) {
                return Err(self.unexpected());
            }
            self.advance()?;
            let right = self.parse_binary(PREC_REL, no_in)?;
            self.mk_expr(ExprKind::PrivateIn { name, right }, start)?
        } else {
            self.parse_unary()?
        };
        if self.is_arrow(left) {
            return Ok(left);
        }
        while let Some((op, prec)) = bin_op(self.tok.kind, no_in) {
            if prec <= min {
                break;
            }
            let is_exp = matches!(op, Op::B(BinaryOp::Exp));
            if is_exp && matches!(self.ex(left).kind, ExprKind::Unary { .. } | ExprKind::Await(_)) && !self.is_paren(left) {
                return Err(self.syntax("unary operator before '**' needs parentheses", self.ex(left).span));
            }
            self.advance()?;
            let right = if is_exp {
                // Right associative: `a ** b ** c` is `a ** (b ** c)`. This recursion is counted.
                self.enter()?;
                let r = self.parse_binary(prec - 1, no_in);
                self.depth -= 1;
                r?
            } else {
                self.parse_binary(prec, no_in)?
            };
            let kind = match op {
                Op::B(op) => ExprKind::Binary { op, left, right },
                Op::L(op) => {
                    for side in [left, right] {
                        if let ExprKind::Logical { op: o, .. } = self.ex(side).kind
                            && (o == LogicalOp::Nullish) != (op == LogicalOp::Nullish)
                            && !self.is_paren(side)
                        {
                            return Err(self.syntax("'??' cannot be mixed with '&&' or '||' without parentheses", self.ex(side).span));
                        }
                    }
                    ExprKind::Logical { op, left, right }
                }
            };
            left = self.mk_expr(kind, start)?;
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> R<ExprId> {
        self.enter()?;
        let r = self.unary_inner();
        self.depth -= 1;
        r
    }

    fn unary_inner(&mut self) -> R<ExprId> {
        let start = self.tok.start;
        let op = match self.tok.kind {
            Kind::Punct(P::Bang) => Some(UnaryOp::Not),
            Kind::Punct(P::Tilde) => Some(UnaryOp::BitNot),
            Kind::Punct(P::Plus) => Some(UnaryOp::Plus),
            Kind::Punct(P::Minus) => Some(UnaryOp::Neg),
            Kind::Keyword(K::Typeof) => Some(UnaryOp::Typeof),
            Kind::Keyword(K::Void) => Some(UnaryOp::Void),
            Kind::Keyword(K::Delete) => Some(UnaryOp::Delete),
            _ => None,
        };
        if let Some(op) = op {
            self.advance()?;
            let arg = self.parse_unary()?;
            if op == UnaryOp::Delete {
                let mut a = arg;
                while let ExprKind::Chain(i) = self.ex(a).kind {
                    a = i;
                }
                let ax = self.ex(a);
                if self.strict && matches!(self.ex(arg).kind, ExprKind::Ident) {
                    return Err(self.early("deleting a variable in strict mode", ax.span));
                }
                if matches!(ax.kind, ExprKind::PrivateMember { .. }) {
                    return Err(self.early("private fields cannot be deleted", ax.span));
                }
            }
            return self.mk_expr(ExprKind::Unary { op, arg }, start);
        }
        if matches!(self.tok.kind, Kind::Punct(P::PlusPlus | P::MinusMinus)) {
            let op = if self.is(P::PlusPlus) { UpdateOp::Inc } else { UpdateOp::Dec };
            self.advance()?;
            let arg = self.parse_unary()?;
            self.check_simple_target(arg, "invalid operand of a prefix update")?;
            return self.mk_expr(ExprKind::Update { op, prefix: true, arg }, start);
        }
        if self.ctx.is_async && self.is_word("await") {
            if self.await_pos == 0 {
                self.await_pos = start + 1;
            }
            self.note_top_level_await();
            self.advance()?;
            let arg = self.parse_unary()?;
            return self.mk_expr(ExprKind::Await(arg), start);
        }
        let e = self.parse_lhs()?;
        if self.is_arrow(e) {
            return Ok(e);
        }
        if matches!(self.tok.kind, Kind::Punct(P::PlusPlus | P::MinusMinus)) && !self.tok.newline_before {
            let op = if self.is(P::PlusPlus) { UpdateOp::Inc } else { UpdateOp::Dec };
            self.check_simple_target(e, "invalid operand of a postfix update")?;
            self.advance()?;
            return self.mk_expr(ExprKind::Update { op, prefix: false, arg: e }, start);
        }
        Ok(e)
    }

    /// A primary expression and its calls, member accesses and templates.
    fn parse_lhs(&mut self) -> R<ExprId> {
        let start = self.tok.start;
        let base = self.parse_primary(false)?;
        if self.is_arrow(base) {
            return Ok(base);
        }
        self.parse_subscripts(base, start, false)
    }

    fn use_private(&mut self, name: Span) -> R<()> {
        if self.privs.is_empty() {
            // The full parse of one method does not see its class: the first parse checked the name.
            if self.mode == Mode::Function {
                return Ok(());
            }
            return Err(self.early("private name outside of a class", name));
        }
        self.grow()?;
        let n = self.name_of(name);
        if let Some(top) = self.privs.last_mut() {
            top.used.push((n, name));
        }
        Ok(())
    }

    fn parse_args(&mut self) -> R<List<Expr>> {
        self.expect(P::LParen)?;
        let base = self.lbegin();
        while !self.is(P::RParen) {
            let e = self.parse_arg(true)?;
            self.lpush(base, e.raw())?;
            if !self.is(P::RParen) {
                self.expect(P::Comma)?;
            }
        }
        self.advance()?;
        Ok(self.lend(base))
    }

    /// One call argument or `async (` item: `...x` or an assignment expression.
    fn parse_arg(&mut self, pass: bool) -> R<ExprId> {
        if self.is(P::Ellipsis) {
            let s = self.tok.start;
            self.advance()?;
            let arg = self.parse_assign(false, pass)?;
            return self.mk_expr(ExprKind::Spread(arg), s);
        }
        self.parse_assign(false, pass)
    }

    fn parse_subscripts(&mut self, mut base: ExprId, start: u32, no_call: bool) -> R<ExprId> {
        let mut chain = false;
        loop {
            match self.tok.kind {
                Kind::Punct(P::Dot) => {
                    self.advance()?;
                    base = self.member_name(base, start, false)?;
                }
                Kind::Punct(P::QDot) => {
                    if no_call {
                        return Err(self.syntax("optional chain in a new expression", self.tspan()));
                    }
                    if matches!(self.ex(base).kind, ExprKind::Super) {
                        return Err(self.syntax("'super' cannot start an optional chain", self.tspan()));
                    }
                    chain = true;
                    self.advance()?;
                    match self.tok.kind {
                        Kind::Punct(P::LParen) => {
                            let args = self.parse_args()?;
                            base = self.mk_expr(ExprKind::Call { callee: base, args, optional: true }, start)?;
                        }
                        Kind::Punct(P::LBracket) => {
                            self.advance()?;
                            let index = self.parse_expression(false)?;
                            self.expect(P::RBracket)?;
                            base = self.mk_expr(ExprKind::Index { obj: base, index, optional: true }, start)?;
                        }
                        Kind::Template { .. } => {
                            return Err(self.syntax("optional chain in the tag of a template", self.tspan()));
                        }
                        _ => base = self.member_name(base, start, true)?,
                    }
                }
                Kind::Punct(P::LBracket) => {
                    self.advance()?;
                    let index = self.parse_expression(false)?;
                    self.expect(P::RBracket)?;
                    base = self.mk_expr(ExprKind::Index { obj: base, index, optional: false }, start)?;
                }
                Kind::Punct(P::LParen) if !no_call => {
                    // A bare identifier retains its reference through parentheses.
                    let b = self.ex(base);
                    if matches!(b.kind, ExprKind::Ident) && (self.p.text(b.span) == "eval" || self.p.text(b.span).as_bytes().contains(&b'\\') && self.p.name(b.span) == "eval") {
                        self.flags |= facts::EVAL;
                    }
                    let args = self.parse_args()?;
                    base = self.mk_expr(ExprKind::Call { callee: base, args, optional: false }, start)?;
                }
                Kind::Template { .. } => {
                    if chain {
                        return Err(self.syntax("optional chain in the tag of a template", self.tspan()));
                    }
                    let quasi = self.parse_template(true)?;
                    base = self.mk_expr(ExprKind::Tagged { tag: base, quasi }, start)?;
                }
                _ => break,
            }
        }
        if chain {
            base = self.mk_expr(ExprKind::Chain(base), start)?;
        }
        Ok(base)
    }

    /// After `.` or `?.`: a name or a private name.
    fn member_name(&mut self, obj: ExprId, start: u32, optional: bool) -> R<ExprId> {
        let name = self.tspan();
        match self.tok.kind {
            Kind::Ident | Kind::Keyword(_) => {
                self.advance()?;
                self.mk_expr(ExprKind::Member { obj, name, optional }, start)
            }
            Kind::PrivateName => {
                if matches!(self.ex(obj).kind, ExprKind::Super) {
                    return Err(self.syntax("unexpected private field after 'super'", name));
                }
                self.use_private(name)?;
                self.advance()?;
                self.mk_expr(ExprKind::PrivateMember { obj, name, optional }, start)
            }
            _ => Err(self.unexpected()),
        }
    }

    fn parse_new(&mut self) -> R<ExprId> {
        let start = self.tok.start;
        self.advance()?; // `new`
        if self.is(P::Dot) {
            self.advance()?;
            if !self.is_word("target") {
                return Err(self.unexpected());
            }
            if !self.ctx.new_target {
                return Err(self.early("'new.target' outside of a function", Span { start, end: self.tok.end }));
            }
            self.advance()?;
            self.flags |= facts::NEW_TARGET;
            return self.mk_expr(ExprKind::NewTarget, start);
        }
        let cstart = self.tok.start;
        let base = if self.is_kw(K::New) {
            self.enter()?;
            let r = self.parse_new();
            self.depth -= 1;
            r?
        } else {
            self.parse_primary(true)?
        };
        if self.is_arrow(base) {
            return Err(self.unexpected());
        }
        let callee = self.parse_subscripts(base, cstart, true)?;
        let args = if self.is(P::LParen) { self.parse_args()? } else { List::new(0, 0) };
        self.mk_expr(ExprKind::New { callee, args }, start)
    }

    fn check_number(&mut self, base: lex::NumberBase) -> R<()> {
        if self.strict && matches!(base, lex::NumberBase::LegacyOctal | lex::NumberBase::NonOctalDecimal) {
            return Err(self.early("legacy octal or leading-zero decimal literal in strict mode", self.tspan()));
        }
        Ok(())
    }

    fn parse_primary(&mut self, in_new: bool) -> R<ExprId> {
        let t = self.tok;
        let start = t.start;
        match t.kind {
            Kind::Ident => self.parse_ident_primary(in_new),
            Kind::Keyword(k) => match k {
                K::This => {
                    self.flags |= facts::THIS;
                    self.advance()?;
                    self.mk_expr(ExprKind::This, start)
                }
                K::Null => {
                    self.advance()?;
                    self.mk_expr(ExprKind::Null, start)
                }
                K::True | K::False => {
                    self.advance()?;
                    self.mk_expr(ExprKind::Bool(k == K::True), start)
                }
                K::Function => {
                    self.advance()?;
                    self.parse_function_expr(start, false)
                }
                K::Class => {
                    let id = self.parse_class(start, false)?;
                    self.mk_expr(ExprKind::Class(id), start)
                }
                K::New => self.parse_new(),
                K::Super => self.parse_super(in_new),
                K::Import => self.parse_import_expr(in_new),
                _ => Err(self.unexpected()),
            },
            Kind::Number(base) => {
                self.check_number(base)?;
                self.advance()?;
                self.mk_expr(ExprKind::Number(base), start)
            }
            Kind::BigInt(_) => {
                self.advance()?;
                self.mk_expr(ExprKind::BigInt, start)
            }
            Kind::String { legacy_octal } => {
                if legacy_octal {
                    if self.strict {
                        return Err(self.early("octal escape sequence in strict mode", self.tspan()));
                    }
                    self.last_octal = Some(start);
                }
                self.advance()?;
                self.mk_expr(ExprKind::String, start)
            }
            Kind::Template { .. } => {
                let q = self.parse_template(false)?;
                self.mk_expr(ExprKind::Template(q), start)
            }
            Kind::Punct(P::Slash | P::SlashAssign) => {
                self.rescan(Goal::RegExp)?;
                self.check_regexp()?;
                self.advance()?;
                self.mk_expr(ExprKind::RegExp, start)
            }
            Kind::Punct(P::LParen) => self.parse_paren(),
            Kind::Punct(P::LBracket) => self.parse_array(),
            Kind::Punct(P::LBrace) => self.parse_object(),
            _ => Err(self.unexpected()),
        }
    }

    fn parse_super(&mut self, in_new: bool) -> R<ExprId> {
        let t = self.tok;
        self.advance()?;
        let ok = match self.tok.kind {
            Kind::Punct(P::LParen) => self.ctx.super_call && !in_new,
            Kind::Punct(P::Dot | P::LBracket) => self.ctx.super_prop,
            _ => false,
        };
        if !ok {
            return Err(self.syntax("'super' is not allowed here", Span { start: t.start, end: t.end }));
        }
        self.flags |= facts::SUPER;
        self.mk_expr(ExprKind::Super, t.start)
    }

    fn parse_ident_primary(&mut self, in_new: bool) -> R<ExprId> {
        let t = self.tok;
        let start = t.start;
        let head = self.head();
        let can_arrow = self.arrow_at == start && !in_new;
        if self.is_word("async") {
            let n = self.peek()?;
            if n.kind == Kind::Keyword(K::Function) && !n.newline_before {
                self.advance()?; // async
                self.advance()?; // function
                return self.parse_function_expr(start, true);
            }
            if can_arrow && !n.newline_before {
                if n.kind == Kind::Ident && !(self.for_await_head && self.p.text(Span { start: n.start, end: n.end }) == "of") {
                    // `async x => ...`
                    self.advance()?;
                    let param = self.tspan();
                    self.advance()?;
                    if !self.is(P::Arrow) || self.tok.newline_before {
                        return Err(self.unexpected());
                    }
                    self.check_binding_name(param)?; // checked again with the arrow's own rules in declare
                    let pat = self.mk_pat(PatKind::Ident, param.start, param.end)?;
                    let base = self.lbegin();
                    self.lpush(base, pat.raw())?;
                    let params = self.lend(base);
                    return self.parse_arrow(start, params, true, head);
                }
                if n.kind == Kind::Punct(P::LParen) {
                    self.advance()?; // async
                    return self.parse_async_call_or_arrow(start, t);
                }
            }
        }
        // A plain name.
        let span = self.tspan();
        self.check_word(span)?;
        if self.ctx.field_init && self.name_of(span) == "arguments" {
            return Err(self.early("'arguments' is not allowed in a class field initializer", span));
        }
        self.advance()?;
        if can_arrow && self.is(P::Arrow) && !self.tok.newline_before {
            let pat = self.mk_pat(PatKind::Ident, span.start, span.end)?;
            let base = self.lbegin();
            self.lpush(base, pat.raw())?;
            let params = self.lend(base);
            return self.parse_arrow(start, params, false, head);
        }
        self.add_ref(span);
        self.mk_expr(ExprKind::Ident, start)
    }

    /// The early errors of the pattern of the regular expression token. The pre-parse of the text has checked it already.
    #[inline(never)]
    fn check_regexp(&self) -> R<()> {
        if self.mode != Mode::Function
            && let Some((pattern, flags)) = lex::regexp_parts(self.p.source, &self.tok)
            && let Err(msg) = crate::regexp_check::check(pattern, flags)
        {
            return Err(self.syntax(msg, self.tspan()));
        }
        Ok(())
    }

    /// `async (...)`: a call of a function named `async`, or the parameters of an async arrow.
    fn parse_async_call_or_arrow(&mut self, start: u32, async_tok: Token) -> R<ExprId> {
        let head = self.head();
        let old_await = std::mem::take(&mut self.await_pos);
        let old_ident = std::mem::take(&mut self.await_ident);
        self.expect(P::LParen)?;
        let base = self.lbegin();
        let mut trailing_comma = false;
        while !self.is(P::RParen) {
            let e = self.parse_arg(true)?;
            self.lpush(base, e.raw())?;
            trailing_comma = false;
            if !self.is(P::RParen) {
                self.expect(P::Comma)?;
                trailing_comma = true;
            }
        }
        self.advance()?; // `)`
        let arrow = self.is(P::Arrow) && !self.tok.newline_before;
        if arrow && (self.await_pos != 0 || self.await_ident != 0) {
            return Err(self.early("an arrow function parameter contains an await expression", Span { start, end: self.prev_end }));
        }
        if arrow || self.await_ident == 0 {
            self.await_ident = old_ident;
        }
        if self.await_pos == 0 || arrow {
            self.await_pos = old_await;
        }
        if arrow {
            // ECMA-262 15.3: no comma after a final rest parameter.
            if trailing_comma && base < self.scratch.len() {
                let last = Id::<Expr>::from_raw_pub(self.scratch[self.scratch.len() - 1]);
                if matches!(self.ex(last).kind, ExprKind::Spread(_)) {
                    return Err(self.syntax("rest parameter must be last", self.ex(last).span));
                }
            }
            let params = self.items_to_params(base)?;
            return self.parse_arrow(start, params, true, head);
        }
        let args = self.lend(base);
        self.add_ref(Span { start: async_tok.start, end: async_tok.end });
        let callee = self.mk_expr_at(ExprKind::Ident, async_tok.start, async_tok.end)?;
        self.mk_expr(ExprKind::Call { callee, args, optional: false }, start)
    }

    /// Convert the expressions pushed since `base` on the scratch stack into parameter patterns.
    fn items_to_params(&mut self, base: usize) -> R<List<Pat>> {
        // The items are on the scratch stack above `base`. New patterns are pushed above them.
        let n = self.scratch.len() - base;
        let out = self.scratch.len();
        for i in 0..n {
            let id = Id::<Expr>::from_raw_pub(self.scratch[base + i]);
            let ex = self.ex(id);
            let pat = match ex.kind {
                ExprKind::Spread(arg) => {
                    if i + 1 != n {
                        return Err(self.syntax("rest parameter must be last", ex.span));
                    }
                    if matches!(self.ex(arg).kind, ExprKind::Assign { .. }) {
                        return Err(self.syntax("rest parameter cannot have a default", ex.span));
                    }
                    let inner = self.pattern_of(arg, true)?;
                    self.mk_pat(PatKind::Rest(inner), ex.span.start, ex.span.end)?
                }
                _ => self.pattern_of(id, true)?,
            };
            self.lpush(out, pat.raw())?;
        }
        // Drop the expression items; keep the patterns.
        let list: List<Pat> = {
            let start = self.p.lists.len() as u32;
            self.p.lists.extend_from_slice(&self.scratch[out..]);
            List::new(start, (self.scratch.len() - out) as u32)
        };
        self.scratch.truncate(base);
        Ok(list)
    }

    fn parse_paren(&mut self) -> R<ExprId> {
        let start = self.tok.start;
        let head = self.head();
        let can_arrow = self.arrow_at == start;
        let old_await = std::mem::take(&mut self.await_pos);
        self.advance()?; // `(`
        let first_at = self.tok.start;
        let base = self.lbegin();
        let mut rest: Option<PatId> = None;
        let mut trailing_comma = false;
        let mut first_comma_end = 0;
        while !self.is(P::RParen) {
            if self.is(P::Ellipsis) {
                let rs = self.tok.start;
                self.advance()?;
                let inner = self.parse_binding_atom()?;
                rest = Some(self.mk_pat(PatKind::Rest(inner), rs, self.prev_end)?);
                if !self.is(P::RParen) {
                    return Err(self.syntax("rest parameter must be last", self.tspan()));
                }
                break;
            }
            let e = self.parse_assign(false, true)?;
            self.lpush(base, e.raw())?;
            trailing_comma = false;
            if !self.is(P::RParen) {
                self.expect(P::Comma)?;
                trailing_comma = true;
                if first_comma_end == 0 {
                    first_comma_end = self.prev_end;
                }
            }
        }
        let close = self.tok;
        let last_end = self.prev_end;
        self.advance()?; // `)`
        let is_arrow = self.is(P::Arrow) && !self.tok.newline_before;
        if is_arrow {
            if !can_arrow {
                return Err(self.unexpected());
            }
            // ECMA-262 15.3.1: arrow parameters contain no AwaitExpression.
            if self.await_pos != 0 {
                return Err(self.early("an arrow function parameter contains an await expression", Span { start, end: close.end }));
            }
            self.await_pos = old_await;
            let params = match rest {
                None => self.items_to_params(base)?,
                Some(r) => {
                    // Items first, then the rest pattern.
                    let n = self.scratch.len() - base;
                    let l = self.items_to_params(base)?;
                    let _ = n;
                    let b2 = self.lbegin();
                    for i in 0..l.len {
                        let raw = self.p.lists[(l.start + i) as usize];
                        self.lpush(b2, raw)?;
                    }
                    self.lpush(b2, r.raw())?;
                    self.lend(b2)
                }
            };
            return self.parse_arrow(start, params, false, head);
        }
        if self.await_pos == 0 {
            self.await_pos = old_await;
        }
        if rest.is_some() || trailing_comma {
            return Err(self.syntax("unexpected token", Span { start: close.start, end: close.end }));
        }
        let n = self.scratch.len() - base;
        if n == 0 {
            return Err(self.syntax("unexpected token", Span { start: close.start, end: close.end }));
        }
        let inner = if n == 1 {
            let id = Id::from_raw_pub(self.scratch[base]);
            self.scratch.truncate(base);
            id
        } else {
            // The sequence starts at the first token and ends at the last one, as the items do: an item may be in parentheses itself.
            let list = self.lend(base);
            self.mk_expr_at(ExprKind::Seq(list), first_at, last_end)?
        };
        self.parens.push(inner.raw());
        Ok(inner)
    }

    /// Keep large constant literals as checked spans in the compiler's syntax tree.
    #[cold]
    fn parse_data_span(&mut self, start: u32) -> R<Option<ExprId>> {
        let source = &self.src[start as usize..];
        if self.peeked.is_some() || source.len() < data_scan::MIN_BYTES as usize {
            return Ok(None);
        }
        // Each child enters an assignment and a unary expression. A negative number
        // also enters its operand. Leave the full parser to decide any near-limit case.
        let depth = self.depth_soft.saturating_sub(self.depth + 1) / 2;
        let Some((len, nodes)) = data_scan::scan_span(source, depth as usize, self.limits.max_list) else {
            return Ok(None);
        };
        let Some(end) = start.checked_add(len) else { return Ok(None) };
        if nodes > self.limits.max_nodes - self.used {
            return Ok(None);
        }
        self.used += nodes - 1;
        self.lex.seek(end);
        self.tok.end = end;
        self.advance()?;
        self.mk_expr(ExprKind::Data, start).map(Some)
    }

    fn parse_array(&mut self) -> R<ExprId> {
        let start = self.tok.start;
        if self.src.len() >= data_scan::BULK_SOURCE_BYTES && self.mode == Mode::Lazy
            && let Some(e) = self.parse_data_span(start)?
        {
            return Ok(e);
        }
        self.advance()?;
        let base = self.lbegin();
        while !self.is(P::RBracket) {
            if self.is(P::Comma) {
                let s = self.tok.start;
                let hole = self.mk_expr_at(ExprKind::Hole, s, s)?;
                self.lpush(base, hole.raw())?;
                self.advance()?;
                continue;
            }
            let spread = self.is(P::Ellipsis);
            let e = self.parse_arg(true)?;
            self.lpush(base, e.raw())?;
            if !self.is(P::RBracket) {
                self.expect(P::Comma)?;
                if spread && self.is(P::RBracket) {
                    self.grow()?;
                    self.spread_commas.push(start);
                }
            }
        }
        self.advance()?;
        let list = self.lend(base);
        self.mk_expr(ExprKind::Array(list), start)
    }

    fn parse_object(&mut self) -> R<ExprId> {
        let start = self.tok.start;
        if self.src.len() >= data_scan::BULK_SOURCE_BYTES && self.mode == Mode::Lazy
            && let Some(e) = self.parse_data_span(start)?
        {
            return Ok(e);
        }
        self.advance()?;
        let base = self.lbegin();
        let mut protos = 0u32;
        while !self.is(P::RBrace) {
            let pstart = self.tok.start;
            let prop = if self.is(P::Ellipsis) {
                self.advance()?;
                let value = self.parse_assign(false, true)?;
                let span = Span { start: pstart, end: self.prev_end };
                mk!(self, props, Prop { kind: PropKind::Spread, key: Key::None, value, span })
            } else {
                self.parse_property(pstart, &mut protos)?
            };
            self.lpush(base, prop.raw())?;
            if !self.is(P::RBrace) {
                let spread = matches!(self.p.prop(prop).kind, PropKind::Spread);
                self.expect(P::Comma)?;
                if spread && self.is(P::RBrace) {
                    self.grow()?;
                    self.spread_commas.push(start);
                }
            }
        }
        self.advance()?;
        if protos > 1 {
            if self.cover.proto == 0 {
                self.cover.first_proto = start;
            }
            self.cover.proto += protos - 1;
        }
        let list = self.lend(base);
        self.mk_expr(ExprKind::Object(list), start)
    }

    /// Tokens that, after `async`, `get` or `set` in an object or class, mean the word is the key itself.
    fn ends_key_word(k: Kind) -> bool {
        matches!(k, Kind::Punct(P::Comma | P::Colon | P::LParen | P::RBrace | P::Assign | P::Semi) | Kind::Eof)
    }

    fn parse_property(&mut self, pstart: u32, protos: &mut u32) -> R<Id<Prop>> {
        let mut is_async = false;
        let mut accessor = None;
        if self.is_word("async") {
            let n = self.peek()?;
            if !n.newline_before && !Self::ends_key_word(n.kind) {
                is_async = true;
                self.advance()?;
            }
        }
        let is_gen = self.is(P::Star);
        if is_gen {
            self.advance()?;
        }
        if !is_async && !is_gen && (self.is_word("get") || self.is_word("set")) {
            let n = self.peek()?;
            if !Self::ends_key_word(n.kind) {
                accessor = Some(if self.text() == "get" { PropKind::Get } else { PropKind::Set });
                self.advance()?;
            }
        }
        let kt = self.tok;
        let (key, plain) = self.parse_prop_key()?;
        if is_async || is_gen || accessor.is_some() || self.is(P::LParen) {
            let (kind, fkind) = match accessor {
                Some(PropKind::Get) => (PropKind::Get, FuncKind::Getter),
                Some(_) => (PropKind::Set, FuncKind::Setter),
                None => (PropKind::Method, FuncKind::Method),
            };
            let fstart = self.tok.start;
            let f = self.parse_function_rest(fstart, None, fkind, is_async, is_gen)?;
            let fend = self.prev_end;
            let value = self.mk_expr_at(ExprKind::Function(f), fstart, fend)?;
            let span = Span { start: pstart, end: self.prev_end };
            return Ok(mk!(self, props, Prop { kind, key, value, span }));
        }
        if self.eat(P::Colon)? {
            let value = self.parse_assign(false, true)?;
            if self.is_proto_key(key) {
                *protos += 1;
            }
            let span = Span { start: pstart, end: self.prev_end };
            return Ok(mk!(self, props, Prop { kind: PropKind::Init, key, value, span }));
        }
        // Shorthand `{ a }` or `{ a = 1 }` (the latter only becomes valid in a pattern).
        if !plain {
            return Err(self.unexpected());
        }
        let span = Span { start: kt.start, end: kt.end };
        self.check_word(span)?;
        if self.ctx.field_init && self.name_of(span) == "arguments" {
            return Err(self.early("'arguments' is not allowed in a class field initializer", span));
        }
        self.add_ref(span);
        let ident = self.mk_expr_at(ExprKind::Ident, span.start, span.end)?;
        let value = if self.is(P::Assign) {
            self.check_assign_name(span)?;
            let target = self.mk_pat(PatKind::Ident, span.start, span.end)?;
            self.advance()?;
            let default = self.parse_assign(false, false)?;
            if self.cover.shorthand == 0 {
                self.cover.first_shorthand = kt.start;
            }
            self.cover.shorthand += 1;
            self.mk_expr(ExprKind::Assign { op: AssignOp::Assign, target, value: default }, kt.start)?
        } else {
            ident
        };
        let span = Span { start: pstart, end: self.prev_end };
        Ok(mk!(self, props, Prop { kind: PropKind::Shorthand, key, value, span }))
    }

    /// A property key. The bool is true for an identifier token that is not a keyword (a shorthand candidate).
    fn parse_prop_key(&mut self) -> R<(Key, bool)> {
        let t = self.tok;
        let span = Span { start: t.start, end: t.end };
        match t.kind {
            Kind::Ident => {
                self.advance()?;
                Ok((Key::Name(span), true))
            }
            Kind::Keyword(_) => {
                self.advance()?;
                Ok((Key::Name(span), false))
            }
            Kind::String { legacy_octal } => {
                if legacy_octal {
                    if self.strict {
                        return Err(self.early("octal escape sequence in strict mode", span));
                    }
                    self.last_octal = Some(t.start);
                }
                self.advance()?;
                Ok((Key::Str(span), false))
            }
            Kind::Number(base) => {
                self.check_number(base)?;
                self.advance()?;
                Ok((Key::Num(span), false))
            }
            Kind::BigInt(_) => {
                self.advance()?;
                Ok((Key::BigInt(span), false))
            }
            Kind::Punct(P::LBracket) => {
                self.advance()?;
                let e = self.parse_assign(false, false)?;
                self.expect(P::RBracket)?;
                Ok((Key::Computed(e), false))
            }
            _ => Err(self.unexpected()),
        }
    }

    fn parse_template(&mut self, tagged: bool) -> R<Id<Template>> {
        let base = self.lbegin();
        let mut n_exprs = 0u32;
        loop {
            let Kind::Template { part, bad_escape } = self.tok.kind else { return Err(self.unexpected()) };
            if bad_escape && !tagged {
                return Err(self.syntax("bad escape sequence in an untagged template", self.tspan()));
            }
            let span = self.tspan();
            let q: Id<Quasi> = mk!(self, quasis, Quasi { span, part, bad_escape });
            self.lpush(base, q.raw())?;
            self.advance()?;
            if matches!(part, TemplatePart::NoSubstitution | TemplatePart::Tail) {
                break;
            }
            let e = self.parse_expression(false)?;
            self.lpush(base, e.raw())?;
            n_exprs += 1;
            if !self.is(P::RBrace) {
                return Err(self.unexpected());
            }
            self.rescan(Goal::TemplateTail)?;
        }
        let list: List<u32> = self.lend(base);
        Ok(mk!(self, templates, Template { start: list.start, n_exprs }))
    }

    // ------------------------------------------------------------ functions

    fn parse_function_decl(&mut self, start: u32, is_async: bool, hanging: bool) -> R<StmtId> {
        self.parse_function_decl_in(start, is_async, hanging, false)
    }

    /// `anon`: the name may be missing (`export default function () {}`): the result is a [`StmtKind::ExportDefault`].
    fn parse_function_decl_in(&mut self, start: u32, is_async: bool, hanging: bool, anon: bool) -> R<StmtId> {
        self.advance()?; // `function`
        let is_gen = self.is(P::Star);
        if is_gen {
            if hanging {
                return Err(self.syntax("generator declaration is not allowed here", self.tspan()));
            }
            self.advance()?;
        }
        if anon && self.is(P::LParen) {
            let f = self.parse_function_rest(start, None, FuncKind::Normal, is_async, is_gen)?;
            let e = self.mk_expr(ExprKind::Function(f), start)?;
            return self.mk_stmt(StmtKind::ExportDefault(e, true), start);
        }
        if self.tok.kind != Kind::Ident {
            return Err(self.unexpected());
        }
        let name = self.tspan();
        self.check_binding_name(name)?;
        if !hanging {
            let bind = if self.strict || is_async || is_gen {
                if self.funcs_as_var(self.nscopes - 1) { Bind::Var } else { Bind::Lex }
            } else {
                Bind::Func
            };
            let n = self.name_of(name);
            self.declare(n, bind, name)?;
        }
        self.advance()?;
        let fstart = start;
        let f = self.parse_function_rest(fstart, Some(name), FuncKind::Normal, is_async, is_gen)?;
        self.mk_stmt(StmtKind::Function(f), start)
    }

    fn parse_function_expr(&mut self, start: u32, is_async: bool) -> R<ExprId> {
        let is_gen = self.is(P::Star);
        if is_gen {
            self.advance()?;
        }
        let mut name = None;
        if self.tok.kind == Kind::Ident {
            let s = self.tspan();
            let (saved, ident) = (self.ctx, self.await_ident);
            (self.ctx.is_async, self.ctx.is_gen, self.ctx.static_block) = (is_async, is_gen, false);
            let r = self.check_binding_name(s);
            (self.ctx, self.await_ident) = (saved, ident);
            r?;
            name = Some(s);
            self.advance()?;
        }
        self.self_name = name.is_some();
        let f = self.parse_function_rest(start, name, FuncKind::Normal, is_async, is_gen)?;
        self.mk_expr(ExprKind::Function(f), start)
    }

    fn is_simple_params(&self, params: List<Pat>) -> bool {
        (0..params.len).all(|i| {
            matches!(self.pt(Id::from_raw_pub(self.p.lists[(params.start + i) as usize])).kind, PatKind::Ident)
        })
    }

    /// Parameters and body. The current token is `(`.
    fn parse_function_rest(&mut self, start: u32, name: Option<Span>, kind: FuncKind, is_async: bool, is_gen: bool) -> R<FuncId> {
        let self_name = std::mem::take(&mut self.self_name);
        if self.mode == Mode::Function && start != self.full_at {
            // The full parse of the function around this one: its facts say where it ends.
            if let Some(id) = self.facts.find(start) {
                let e = &self.facts.fns[id as usize];
                let (end, strict, simple, mode) = (e.end, e.strict_out, e.simple, e.mode);
                self.skip_to(end)?;
                self.p.skipped += 1;
                let span = Span { start, end };
                return Ok(mk!(self, funcs, Func { name, params: List::new(0, 0), body: Body::Skipped(id), kind, mode, strict, simple_params: simple, span }));
            }
            return Err(self.err(ErrorKind::Unsupported, "a function that the pre-parse did not find", start, start));
        }
        let (saved_ctx, saved_strict, saved_lb, saved_arrow) = (self.ctx, self.strict, self.label_base, self.arrow_at);
        let (parse_at, ctx_bits, no_in) = (self.tok.start, self.ctx_bits(), self.no_in);
        let mark = self.fn_mark();
        self.ctx = Ctx {
            in_func: true,
            is_async,
            is_gen,
            new_target: true,
            super_prop: kind != FuncKind::Normal,
            super_call: kind == FuncKind::DerivedConstructor,
            field_init: false,
            static_block: false,
        };
        self.label_base = self.labels.len();
        self.push_scope(S_VAR | S_FUNC);
        self.scopes[self.nscopes - 1].ref_base = mark.refs;
        let (old_await, old_ident) = (std::mem::take(&mut self.await_pos), std::mem::take(&mut self.await_ident));
        let r = self.function_inner(name, kind);
        (self.await_pos, self.await_ident) = (old_await, old_ident);
        self.pop_scope();
        self.labels.truncate(self.label_base);
        let strict = self.strict;
        (self.ctx, self.strict, self.label_base, self.arrow_at) = (saved_ctx, saved_strict, saved_lb, saved_arrow);
        let (params, mut body, simple) = r?;
        let span = Span { start, end: self.prev_end };
        if self.mode == Mode::Lazy {
            let length = self.param_length(params);
            let id = self.close_fn(mark, FnFacts {
                start, parse_at, end: span.end, name, kind, mode: func_mode(is_async, is_gen), flags: 0, strict: saved_strict, strict_out: strict, simple,
                no_in, ctx: ctx_bits, length, sub: 0, caps: 0, ncaps: 0,
            }, if self_name { name } else { None }, kind == FuncKind::Arrow);
            body = Body::Skipped(id);
            self.p.skipped += 1;
        } else {
            self.fn_depth -= 1;
            self.flags = mark.flags;
        }
        Ok(mk!(self, funcs, Func { name, params, body, kind, mode: func_mode(is_async, is_gen), strict, simple_params: simple, span }))
    }

    /// A class field initializer or a static block ends. It is a function for the names (it is called later, with its own `this`) and
    /// stays in the tree of the function around it.
    fn close_inline(&mut self, m: FnMark, start: u32, end: u32, flag: u16) {
        if self.mode != Mode::Lazy {
            self.fn_depth -= 1;
            self.flags = m.flags;
            return;
        }
        let f = FnFacts {
            start, parse_at: start, end, name: None, kind: FuncKind::Method, mode: FuncMode::Plain, flags: 0, strict: true, strict_out: true,
            simple: true, no_in: false, ctx: 0, length: 0, sub: 0, caps: 0, ncaps: 0,
        };
        let id = self.close_fn(m, f, None, false);
        self.facts.fns[id as usize].flags |= flag | facts::INLINE;
    }

    /// The `C_*` bits of the context now.
    fn ctx_bits(&self) -> u8 {
        let c = self.ctx;
        [(c.in_func, facts::C_IN_FUNC), (c.is_async, facts::C_ASYNC), (c.is_gen, facts::C_GEN), (c.new_target, facts::C_NEW_TARGET),
            (c.super_prop, facts::C_SUPER_PROP), (c.super_call, facts::C_SUPER_CALL), (c.field_init, facts::C_FIELD_INIT),
            (c.static_block, facts::C_STATIC_BLOCK)]
        .iter()
        .fold(0, |a, &(on, bit)| if on { a | bit } else { a })
    }

    /// Jump the lexer to byte `end` (the byte after a function that the facts know) and read the token there.
    fn head(&self) -> Head {
        Head { sub: self.facts.fns.len() as u32, refs: self.refs.len() }
    }

    fn skip_to(&mut self, end: u32) -> R<()> {
        self.lex.seek(end);
        self.tok.end = end;
        self.peeked = None;
        self.advance()
    }

    /// The `length` of a function: the parameters before the first default or rest.
    fn param_length(&self, params: List<Pat>) -> u32 {
        (0..params.len)
            .take_while(|&i| !matches!(self.pt(Id::from_raw_pub(self.p.lists[(params.start + i) as usize])).kind, PatKind::Assign { .. } | PatKind::Rest(_)))
            .count() as u32
    }

    /// The state at the start of a function, to give back when it ends.
    fn fn_mark(&mut self) -> FnMark {
        let m = FnMark { sub: self.facts.fns.len() as u32, refs: self.refs.len(), flags: std::mem::take(&mut self.flags) };
        self.fn_depth += 1;
        m
    }

    /// The function ends (its scope is closed): write its facts in lazy mode and settle the flags and the names for the code around it.
    /// `self_name` is the name that a function expression binds in its own body. Returns the id of the entry.
    fn close_fn(&mut self, m: FnMark, mut f: FnFacts, self_name: Option<Span>, arrow: bool) -> FnId {
        self.fn_depth -= 1;
        let inner = std::mem::replace(&mut self.flags, m.flags);
        // The free names: dedupe by name (the first span of a name stays), and bind `arguments` in a function that is not an arrow.
        let mut flags = inner;
        let src = self.src;
        let mut names = std::mem::take(&mut self.names);
        names.clear();
        names.extend(self.refs[m.refs..].iter().map(|&sp| (name_in(src, sp), sp)));
        let own = self_name.map(|n| name_in(src, n));
        names.sort_by(|a, b| a.0.cmp(&b.0));
        names.dedup_by(|a, b| a.0 == b.0);
        names.retain(|(n, _)| {
            if own.as_ref().is_some_and(|o| o == n) {
                return false;
            }
            if n == "arguments" {
                flags |= facts::ARGS;
                return arrow;
            }
            true
        });
        self.refs.truncate(m.refs);
        let caps = self.facts.caps.len() as u32;
        for (_, sp) in &names {
            self.facts.caps.push(*sp);
            self.refs.push(*sp);
        }
        f.caps = caps;
        f.ncaps = names.len() as u32;
        self.names = names;
        if self.with_depth > 0 {
            flags |= facts::IN_WITH;
        }
        // What the code around the function learns. An arrow has the `this` of the function around it; any function tells its eval.
        if arrow {
            self.flags |= flags & (facts::THIS | facts::SUPER | facts::NEW_TARGET);
        }
        if flags & (facts::EVAL | facts::INNER_EVAL) != 0 {
            self.flags |= facts::INNER_EVAL;
        }
        f.flags = flags;
        f.sub = m.sub;
        self.facts.fns.push(f);
        (self.facts.fns.len() - 1) as FnId
    }

    fn function_inner(&mut self, name: Option<Span>, kind: FuncKind) -> R<(List<Pat>, Body, bool)> {
        let pstart = self.tok.start;
        self.expect(P::LParen)?;
        let base = self.lbegin();
        while !self.is(P::RParen) {
            if self.is(P::Ellipsis) {
                let rs = self.tok.start;
                self.advance()?;
                let inner = self.parse_binding_atom()?;
                let rest = self.mk_pat(PatKind::Rest(inner), rs, self.prev_end)?;
                self.lpush(base, rest.raw())?;
                if !self.is(P::RParen) {
                    return Err(self.syntax("rest parameter must be last", self.tspan()));
                }
                break;
            }
            let el = self.parse_binding_element()?;
            self.lpush(base, el.raw())?;
            if !self.is(P::RParen) {
                self.expect(P::Comma)?;
            }
        }
        let pend = self.tok;
        self.advance()?; // `)`
        // ECMA-262 15.8.1: async function parameters contain no AwaitExpression.
        if self.await_pos != 0 {
            return Err(self.early("a parameter contains an await expression", Span { start: pstart, end: pend.end }));
        }
        let params: List<Pat> = self.lend(base);
        let simple = self.is_simple_params(params);
        match kind {
            FuncKind::Getter if params.len != 0 => {
                return Err(self.syntax("a getter must not have parameters", Span { start: pstart, end: pend.end }));
            }
            FuncKind::Setter => {
                if params.len != 1 {
                    return Err(self.syntax("a setter must have exactly one parameter", Span { start: pstart, end: pend.end }));
                }
                let id = Id::from_raw_pub(self.p.lists[params.start as usize]);
                if matches!(self.pt(id).kind, PatKind::Rest(_)) {
                    return Err(self.syntax("a setter cannot have a rest parameter", Span { start: pstart, end: pend.end }));
                }
            }
            _ => {}
        }
        let allow_dup = !self.strict && simple && kind == FuncKind::Normal;
        let first_dup = self.declare_params(params, allow_dup)?;
        let info = BodyInfo { params, name, simple, first_dup };
        if self.mode == Mode::Lazy {
            // Check the body (every early error is found now) and keep no nodes of it: `parse_function_body` drops them after each statement.
            self.preparse += 1;
            let body = self.parse_function_body(info);
            self.preparse -= 1;
            body?;
            self.facts.preparsed += 1;
            return Ok((params, Body::Skipped(u32::MAX), simple));
        }
        let body = self.parse_function_body(info)?;
        Ok((params, Body::Block(body), simple))
    }

    fn arena_mark(&self) -> ArenaMark {
        let p = &self.p;
        ArenaMark {
            exprs: p.exprs.len(), stmts: p.stmts.len(), pats: p.pats.len(), funcs: p.funcs.len(), classes: p.classes.len(), props: p.props.len(),
            pat_props: p.pat_props.len(), templates: p.templates.len(), quasis: p.quasis.len(), decls: p.decls.len(), cases: p.cases.len(),
            catches: p.catches.len(), elems: p.elems.len(), lists: p.lists.len(), parens: self.parens.len(), used: self.used,
        }
    }

    /// Drop every node made since `m`. The arenas keep their room, so the next body reuses it.
    fn arena_truncate(&mut self, m: &ArenaMark) {
        self.parens.truncate(m.parens);
        self.used = m.used;
        let p = &mut self.p;
        p.exprs.truncate(m.exprs);
        p.stmts.truncate(m.stmts);
        p.pats.truncate(m.pats);
        p.funcs.truncate(m.funcs);
        p.classes.truncate(m.classes);
        p.props.truncate(m.props);
        p.pat_props.truncate(m.pat_props);
        p.templates.truncate(m.templates);
        p.quasis.truncate(m.quasis);
        p.decls.truncate(m.decls);
        p.cases.truncate(m.cases);
        p.catches.truncate(m.catches);
        p.elems.truncate(m.elems);
        p.lists.truncate(m.lists);
    }

    /// `{ ... }` of a function, with the directive prologue. May turn on strict mode (the caller restores it).
    fn parse_function_body(&mut self, info: BodyInfo) -> R<List<Stmt>> {
        if !self.is(P::LBrace) {
            return Err(self.unexpected());
        }
        self.advance()?;
        let base = self.lbegin();
        let mut prologue = true;
        let mut octal = None;
        while !self.is(P::RBrace) {
            if self.tok.kind == Kind::Eof {
                return Err(self.unexpected());
            }
            let start = self.tok.start;
            let check = (self.preparse > 0).then(|| self.arena_mark());
            let st = self.parse_item(prologue)?;
            if prologue {
                match self.p.stmts[st.index()].kind {
                    StmtKind::Directive(e) => self.on_directive(e, start, &mut octal, Some(info))?,
                    _ => prologue = false,
                }
            }
            match check {
                // A body that is only checked keeps nothing after its statement is read.
                Some(m) if !prologue => self.arena_truncate(&m),
                _ => self.lpush(base, st.raw())?,
            }
        }
        self.advance()?;
        Ok(self.lend(base))
    }

    /// An arrow function. The current token is `=>`. `params` were converted from the cover grammar.
    fn parse_arrow(&mut self, start: u32, params: List<Pat>, is_async: bool, head: Head) -> R<ExprId> {
        let no_in = self.no_in;
        let old_await = std::mem::take(&mut self.await_pos);
        self.advance()?; // `=>`
        let simple = self.is_simple_params(params);
        if self.mode == Mode::Function && start != self.full_at {
            // The full parse of the function around this arrow: the facts say where the body ends.
            let Some(id) = self.facts.find(start) else {
                return Err(self.err(ErrorKind::Unsupported, "a function that the pre-parse did not find", start, start));
            };
            let (end, strict) = (self.facts.fns[id as usize].end, self.facts.fns[id as usize].strict_out);
            self.skip_to(end)?;
            self.await_pos = old_await;
            self.p.skipped += 1;
            let span = Span { start, end };
            let f = mk!(self, funcs, Func { name: None, params, body: Body::Skipped(id), kind: FuncKind::Arrow, mode: func_mode(is_async, false), strict, simple_params: simple, span });
            return self.mk_expr(ExprKind::Function(f), start);
        }
        let (saved_ctx, saved_strict, saved_lb, saved_arrow) = (self.ctx, self.strict, self.label_base, self.arrow_at);
        let ctx_bits = self.ctx_bits();
        let mut mark = self.fn_mark();
        (mark.sub, mark.refs) = (head.sub, head.refs);
        // An arrow keeps `this`, `super`, `new.target` and the field-initializer rule of the code around it.
        self.ctx.in_func = true;
        self.ctx.static_block = false;
        self.ctx.is_async = is_async;
        self.ctx.is_gen = false;
        self.label_base = self.labels.len();
        self.push_scope(S_VAR | S_FUNC);
        self.scopes[self.nscopes - 1].ref_base = mark.refs;
        let lazy = self.mode == Mode::Lazy;
        let r = (|| -> R<Body> {
            let first_dup = self.declare_params(params, false)?;
            if self.is(P::LBrace) {
                let info = BodyInfo { params, name: None, simple, first_dup };
                if lazy {
                    self.preparse += 1;
                    let r = self.parse_function_body(info);
                    self.preparse -= 1;
                    r?;
                    return Ok(Body::Skipped(u32::MAX));
                }
                Ok(Body::Block(self.parse_function_body(info)?))
            } else if lazy {
                // The expression is checked and its nodes are dropped.
                let m = self.arena_mark();
                self.preparse += 1;
                let r = self.parse_assign(no_in, false);
                self.preparse -= 1;
                r?;
                self.arena_truncate(&m);
                Ok(Body::Skipped(u32::MAX))
            } else {
                Ok(Body::Expr(self.parse_assign(no_in, false)?))
            }
        })();
        self.pop_scope();
        self.labels.truncate(self.label_base);
        self.await_pos = old_await;
        let strict = self.strict;
        (self.ctx, self.strict, self.label_base, self.arrow_at) = (saved_ctx, saved_strict, saved_lb, saved_arrow);
        let mut body = r?;
        let span = Span { start, end: self.prev_end };
        if lazy {
            self.facts.preparsed += 1;
            let length = self.param_length(params);
            let id = self.close_fn(mark, FnFacts {
                start, parse_at: start, end: span.end, name: None, kind: FuncKind::Arrow, mode: func_mode(is_async, false), flags: 0, strict: saved_strict,
                strict_out: strict, simple, no_in, ctx: ctx_bits, length, sub: 0, caps: 0, ncaps: 0,
            }, None, true);
            body = Body::Skipped(id);
            self.p.skipped += 1;
        } else {
            self.fn_depth -= 1;
            self.flags = mark.flags;
        }
        let f = mk!(self, funcs, Func { name: None, params, body, kind: FuncKind::Arrow, mode: func_mode(is_async, false), strict, simple_params: simple, span });
        self.mk_expr(ExprKind::Function(f), start)
    }

    // ------------------------------------------------------------ classes

    fn parse_class(&mut self, start: u32, is_decl: bool) -> R<ClassId> {
        self.advance()?; // `class`
        self.enter()?;
        let saved_strict = self.strict;
        self.strict = true; // all parts of a class are strict code
        let r = self.class_inner(start, is_decl);
        self.depth -= 1;
        self.strict = saved_strict;
        r
    }

    fn class_inner(&mut self, start: u32, is_decl: bool) -> R<ClassId> {
        let ref_base = self.refs.len();
        let mut name = None;
        if self.tok.kind == Kind::Ident {
            let s = self.tspan();
            self.check_binding_name(s)?;
            if is_decl {
                let n = self.name_of(s);
                self.declare(n, Bind::Lex, s)?;
            }
            name = Some(s);
            self.advance()?;
        } else if is_decl {
            return Err(self.unexpected());
        }
        let mut superclass = None;
        if self.is_kw(K::Extends) {
            self.advance()?;
            let s = self.tok.start;
            let base = self.parse_primary(false)?;
            superclass = Some(if self.is_arrow(base) { base } else { self.parse_subscripts(base, s, false)? });
        }
        self.expect(P::LBrace)?;
        self.grow()?;
        self.privs.push(PrivScope::default());
        let base = self.lbegin();
        let mut ctor_seen = false;
        while !self.is(P::RBrace) {
            if self.tok.kind == Kind::Eof {
                return Err(self.unexpected());
            }
            if self.eat(P::Semi)? {
                continue;
            }
            let el = self.parse_class_elem(superclass.is_some(), &mut ctor_seen)?;
            self.lpush(base, el.raw())?;
        }
        self.advance()?; // `}`
        let elems = self.lend(base);
        // Names that no member of this class declares go to the class around it.
        let scope = self.privs.pop().unwrap_or_default();
        for (n, span) in scope.used {
            if scope.declared.contains_key(&n) {
                continue;
            }
            match self.privs.last_mut() {
                Some(outer) => outer.used.push((n, span)),
                None => return Err(self.early("private name is not declared in an enclosing class", span)),
            }
        }
        // The name of a class expression is bound inside the class. (A declaration binds it in the scope around, where the names are resolved.)
        if let (false, Some(n), true) = (is_decl, name, self.refs.len() > ref_base) {
            let (src, n) = (self.src, name_in(self.src, n));
            let mut w = ref_base;
            for r in ref_base..self.refs.len() {
                let sp = self.refs[r];
                if name_in(src, sp) != n {
                    self.refs[w] = sp;
                    w += 1;
                }
            }
            self.refs.truncate(w);
        }
        Ok(mk!(self, classes, Class { name, superclass, elems, span: Span { start, end: self.prev_end } }))
    }

    fn declare_private(&mut self, name: Span, bits: u8) -> R<()> {
        let n = self.name_of(name);
        if &*n == "constructor" {
            return Err(self.early("a private name cannot be '#constructor'", name));
        }
        self.grow()?;
        let Some(top) = self.privs.last_mut() else { return Ok(()) };
        match top.declared.get_mut(&n) {
            None => {
                top.declared.insert(n, bits);
            }
            Some(prev) => {
                let pair = (bits & PV_GET != 0 && *prev & !PV_STATIC == PV_SET || bits & PV_SET != 0 && *prev & !PV_STATIC == PV_GET)
                    && (bits & PV_STATIC) == (*prev & PV_STATIC);
                if !pair {
                    return Err(self.early("private name has already been declared", name));
                }
                *prev |= bits;
            }
        }
        Ok(())
    }

    /// The text of a non-computed key that is a name or a string, if it is one.
    fn key_text(&self, key: Key) -> Option<Cow<'a, str>> {
        match key {
            Key::Name(s) => Some(self.name_of(s)),
            Key::Str(s) => {
                let t = self.src.get(s.start as usize..s.end as usize).unwrap_or("");
                if !t.as_bytes().contains(&b'\\') {
                    Some(Cow::Borrowed(&t[1..t.len() - 1]))
                } else {
                    let mut v = Vec::new();
                    self.p.string(s, &mut v).ok()?;
                    Some(Cow::Owned(String::from_utf16_lossy(&v)))
                }
            }
            _ => None,
        }
    }

    /// `static { ... }` (the current token is `{`). The body is a method body with no parameters. `return`
    /// and `arguments` are errors; `this`, `super.x` and `new.target` work as in a method.
    fn parse_static_block(&mut self, start: u32) -> R<Id<ClassElem>> {
        let saved = (self.ctx, self.label_base, self.arrow_at);
        self.ctx = Ctx { in_func: false, is_async: false, is_gen: false, new_target: true, super_prop: true, super_call: false, field_init: true, static_block: true };
        self.label_base = self.labels.len();
        let mark = self.fn_mark();
        self.push_scope(S_VAR | S_FUNC);
        let old_await = std::mem::take(&mut self.await_pos);
        let params: List<Pat> = { let base = self.lbegin(); self.lend(base) };
        let body = self.parse_function_body(BodyInfo { params, name: None, simple: true, first_dup: None });
        self.await_pos = old_await;
        self.pop_scope();
        self.labels.truncate(self.label_base);
        (self.ctx, self.label_base, self.arrow_at) = saved;
        let body = body?;
        let span = Span { start, end: self.prev_end };
        self.close_inline(mark, start, span.end, facts::STATIC_BLOCK);
        let f = mk!(self, funcs, Func { name: None, params, body: Body::Block(body), kind: FuncKind::Method, mode: FuncMode::Env, strict: true, simple_params: true, span });
        Ok(mk!(self, elems, ClassElem { kind: ElemKind::StaticBlock(f), is_static: true, key: Key::None, span }))
    }

    fn parse_class_elem(&mut self, derived: bool, ctor_seen: &mut bool) -> R<Id<ClassElem>> {
        let start = self.tok.start;
        let mut is_static = false;
        if self.is_word("static") {
            let n = self.peek()?;
            if n.kind == Kind::Punct(P::LBrace) {
                self.advance()?; // `static`
                return self.parse_static_block(start);
            }
            if !Self::ends_key_word(n.kind) {
                is_static = true;
                self.advance()?;
            }
        }
        let mut is_async = false;
        if self.is_word("async") {
            let n = self.peek()?;
            if !n.newline_before && !Self::ends_key_word(n.kind) {
                is_async = true;
                self.advance()?;
            }
        }
        let is_gen = self.is(P::Star);
        if is_gen {
            self.advance()?;
        }
        let mut accessor = None;
        if !is_async && !is_gen && (self.is_word("get") || self.is_word("set")) {
            let n = self.peek()?;
            // `get` + newline + `*g(){}` is a field `get` and a generator (ASI).
            if !(Self::ends_key_word(n.kind) || n.kind == Kind::Punct(P::Star) && n.newline_before) {
                accessor = Some(if self.text() == "get" { PV_GET } else { PV_SET });
                self.advance()?;
            }
        }
        let kt = self.tspan();
        let key = if self.tok.kind == Kind::PrivateName {
            self.advance()?;
            Key::Private(kt)
        } else {
            self.parse_prop_key()?.0
        };
        let text = self.key_text(key);
        let is_ctor_name = text.as_deref() == Some("constructor");
        if is_static && text.as_deref() == Some("prototype") {
            return Err(self.early("a class cannot have a static member named 'prototype'", kt));
        }
        let static_bit = if is_static { PV_STATIC } else { 0 };
        if self.is(P::LParen) {
            // A method, getter or setter.
            let mut fkind = match accessor {
                Some(PV_GET) => FuncKind::Getter,
                Some(_) => FuncKind::Setter,
                None => FuncKind::Method,
            };
            if let Key::Private(s) = key {
                self.declare_private(s, accessor.unwrap_or(PV_PLAIN) | static_bit)?;
            }
            if is_ctor_name && !is_static {
                if accessor.is_some() || is_async || is_gen {
                    return Err(self.early("a class constructor cannot be a getter, setter, async or a generator", kt));
                }
                if *ctor_seen {
                    return Err(self.early("a class can have only one constructor", kt));
                }
                *ctor_seen = true;
                fkind = if derived { FuncKind::DerivedConstructor } else { FuncKind::Constructor };
            }
            let fstart = self.tok.start;
            let f = self.parse_function_rest(fstart, None, fkind, is_async, is_gen)?;
            let fm = &mut self.p.funcs[f.index()].mode;
            if *fm == FuncMode::Plain {
                *fm = FuncMode::Env;
            }
            let kind = match fkind {
                FuncKind::Getter => ElemKind::Getter(f),
                FuncKind::Setter => ElemKind::Setter(f),
                _ => ElemKind::Method(f),
            };
            let span = Span { start, end: self.prev_end };
            return Ok(mk!(self, elems, ClassElem { kind, is_static, key, span }));
        }
        // A field.
        if is_async || is_gen || accessor.is_some() {
            return Err(self.unexpected());
        }
        if is_ctor_name {
            return Err(self.early("a class field cannot be named 'constructor'", kt));
        }
        if let Key::Private(s) = key {
            self.declare_private(s, PV_PLAIN | static_bit)?;
        }
        let eq = self.tok.start;
        let init = if self.eat(P::Assign)? {
            let mark = self.fn_mark();
            let saved = (self.ctx, self.label_base, self.arrow_at);
            self.ctx = Ctx { in_func: false, is_async: false, is_gen: false, new_target: true, super_prop: true, super_call: false, field_init: true, static_block: false };
            self.label_base = self.labels.len();
            let r = self.parse_assign(false, false);
            (self.ctx, self.label_base, self.arrow_at) = saved;
            let e = r?;
            self.close_inline(mark, eq, self.prev_end, facts::FIELD_INIT);
            Some(e)
        } else {
            None
        };
        self.semicolon()?;
        let span = Span { start, end: self.prev_end };
        Ok(mk!(self, elems, ClassElem { kind: ElemKind::Field(init), is_static, key, span }))
    }
}

#[cfg(test)]
#[path = "parse_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "parse_lazy_tests.rs"]
mod lazy_tests;
