//! Matching: does a selector match an element?
//!
//! The matcher works from the right to the left. It tests the last compound on the element first.
//! If that fails, it stops: most selectors in a big style sheet end at once here, and that is why this is fast.
//! If it works, it goes up the tree for the next compound:
//!
//! ```text
//! ul > li a        element: the `a`
//!   1. `a` matches the element.
//!   2. descendant: check each ancestor for `li`. The first ancestor that is an `li` goes on:
//!   3. child: the parent of that `li` must be an `ul`.
//! ```
//!
//! A descendant (`a b`) or later-sibling (`a ~ b`) step may have more than one place to go. If the first
//! choice fails further on, the matcher tries the next one. (JS: like a regex that backtracks.) A failure tells
//! how far back to go (`Walk`), so each ancestor search runs at most once and a match costs about the depth
//! times the compounds, not the depth to the power of the combinators. Nothing else is stored. The ancestor
//! filter of the cascade (topic 5) skips most of these walks.
//!
//! Only elements count. A text node or a comment is never a parent, a sibling, or an element for `:first-child`.
//! The parent of the `html` element is the document node, and that is not an element, so `* > html` does not match.
//!
//! Comments compare Rust with JavaScript, because you know JS.

use bare_html::dom::{Atom, Document, NodeData, NodeId};
use std::cell::Cell;

use crate::selector::{AttrTest, Case, Combinator, Complex, Compound, Host, Nth, Selector, Simple, User};

/// The work of `:has()` that a host asked to count: the elements that its searches visited, and the compounds that they tested. A host with a step
/// budget charges it after the match (`HasMeter`). `limit` is the steps that the host has left: a search stops when it passes it, so one call
/// never does much more work than the budget gives (its answer is then wrong, and the host fails with it). The cascade sets no limit.
#[derive(Clone, Copy)]
struct HasWork {
    /// The `:has()` calls that run now (nested ones too). A test of an argument counts only inside one.
    depth: u32,
    steps: u64,
    limit: u64,
}

thread_local! {
    static HAS_WORK: Cell<HasWork> = const { Cell::new(HasWork { depth: 0, steps: 0, limit: u64::MAX }) };
}

/// Counts the work of `:has()` from `start` to its drop, for a host with a step budget.
pub struct HasMeter(());

impl HasMeter {
    /// Start at 0. `limit`: the steps that the host has left.
    pub fn start(limit: u64) -> HasMeter {
        HAS_WORK.with(|w| w.set(HasWork { steps: 0, limit, ..w.get() }));
        HasMeter(())
    }

    /// The steps since `start`.
    pub fn work(&self) -> u64 {
        HAS_WORK.with(|w| w.get().steps)
    }
}

impl Drop for HasMeter {
    fn drop(&mut self) {
        HAS_WORK.with(|w| w.set(HasWork { steps: 0, limit: u64::MAX, ..w.get() }));
    }
}

/// Count `n` steps of `:has()`. `true` when that passes the limit of the host.
fn has_tick(n: u64) -> bool {
    HAS_WORK.with(|w| {
        let v = w.get();
        let steps = v.steps.saturating_add(n);
        w.set(HasWork { steps, ..v });
        steps > v.limit
    })
}

/// One test of a compound inside the argument of `:has()`.
#[inline]
fn has_step() {
    HAS_WORK.with(|w| {
        let v = w.get();
        if v.depth > 0 {
            w.set(HasWork { steps: v.steps.saturating_add(1), ..v });
        }
    });
}

/// Does `selector` match the element `el`? `el` must be an element of `doc`, and the selector must be
/// parsed for `doc`. For any other node, it gives `false`.
pub fn matches(doc: &Document, el: NodeId, selector: &Selector) -> bool {
    is_element(doc, el) && matches_from::<false>(doc, el, &selector.compounds)
    // Without this check, `*` would match a text node, because it has no simple selectors to fail.
}

/// Does the last compound of `selector` (the one on the right) match the element `el`? `matches` does this first, so when this is false
/// `matches` is false at once, and when it is true `matches` may search the ancestors or the siblings. For a host that charges the work.
pub fn subject_matches(doc: &Document, el: NodeId, selector: &Selector) -> bool {
    is_element(doc, el) && selector.compounds.first().is_none_or(|c| compound_matches(doc, el, &c.simples))
}

fn is_element(doc: &Document, id: NodeId) -> bool {
    matches!(doc.data(id), NodeData::Element { .. })
}

/// The parent, if it is an element.
fn parent_element(doc: &Document, id: NodeId) -> Option<NodeId> {
    doc.parent(id).filter(|&p| is_element(doc, p))
}

/// The element before this one in the same parent.
fn prev_element(doc: &Document, mut id: NodeId) -> Option<NodeId> {
    while let Some(prev) = doc.prev_sibling(id) {
        if is_element(doc, prev) {
            return Some(prev);
        }
        id = prev;
    }
    None
}

fn next_element(doc: &Document, mut id: NodeId) -> Option<NodeId> {
    while let Some(next) = doc.next_sibling(id) {
        if is_element(doc, next) {
            return Some(next);
        }
        id = next;
    }
    None
}

/// `compounds[0]` must match `el`, and the rest must match the elements it points to.
///
/// `ARG` is a const generic (JS has none: think of two copies of the function, made by the compiler). `true` is the copy for the arguments
/// of `:not()` and `:is()` (`complex_matches`). That copy calls itself back through `simple_matches`. The `false` copy stays out of that
/// loop, so the compiler still inlines the compound tests into it: one shared copy made every `:not()` about 6% slower.
fn matches_from<const ARG: bool>(doc: &Document, el: NodeId, compounds: &[Compound]) -> bool {
    walk::<ARG>(doc, el, compounds) == Walk::Matched
}

/// The result of one step of the matcher. A failure says where a search further right can go on (the rule of Servo's `selectors` crate,
/// from WebKit). Without it a chain of `n` descendant combinators tries each ancestor again for each choice on its right: depth to the
/// power `n`. With it each ancestor search runs once: when the search for the compound left of a descendant combinator reaches the root,
/// no other choice on the right can help, so the whole match fails.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Walk {
    Matched,
    /// The compound did not match: a later-sibling search tries its next sibling.
    TryLaterSibling,
    /// A sibling or a child search failed: a descendant search tries its next ancestor.
    TryAncestor,
    /// No other choice on the right can match.
    Failed,
}

fn walk<const ARG: bool>(doc: &Document, el: NodeId, compounds: &[Compound]) -> Walk {
    if ARG {
        has_step();
    }
    let Some((first, rest)) = compounds.split_first() else { return Walk::Matched };
    if !compound_matches(doc, el, &first.simples) {
        return Walk::TryLaterSibling;
    }
    if rest.is_empty() {
        return Walk::Matched;
    }
    match first.combinator {
        Combinator::Child => match parent_element(doc, el) {
            Some(p) => match walk::<ARG>(doc, p, rest) {
                r @ (Walk::Matched | Walk::Failed) => r,
                _ => Walk::TryAncestor,
            },
            None if host_above(doc, el, rest) => Walk::Matched,
            None => Walk::Failed,
        },
        Combinator::Next => match prev_element(doc, el) {
            Some(p) => walk::<ARG>(doc, p, rest),
            None => Walk::TryAncestor,
        },
        Combinator::Descendant => {
            let (mut top, mut up) = (el, parent_element(doc, el));
            while let Some(a) = up {
                match walk::<ARG>(doc, a, rest) {
                    r @ (Walk::Matched | Walk::Failed) => return r,
                    _ => {}
                }
                (top, up) = (a, parent_element(doc, a));
            }
            if host_above(doc, top, rest) { Walk::Matched } else { Walk::Failed }
        }
        Combinator::Later => {
            let mut before = prev_element(doc, el);
            while let Some(s) = before {
                match walk::<ARG>(doc, s, rest) {
                    Walk::TryLaterSibling => {}
                    r => return r,
                }
                before = prev_element(doc, s);
            }
            Walk::TryAncestor
        }
    }
}

/// `top` has no parent element. If its parent is a shadow root, the host is the next ancestor, and the compound `rest` on it must be `:host` (the
/// host is featureless: no other compound of a shadow tree rule can match it, and `:host` must be the leftmost compound).
#[cold]
#[inline(never)]
fn host_above(doc: &Document, top: NodeId, rest: &[Compound]) -> bool {
    if !doc.has_shadow_roots() {
        return false;
    }
    let Some(host) = doc.parent(top).and_then(|r| doc.shadow_host(r)) else { return false };
    let [last] = rest else { return false };
    last.simples.iter().any(|s| matches!(s, Simple::Host(_))) && compound_matches(doc, host, &last.simples)
}

fn compound_matches(doc: &Document, el: NodeId, simples: &[Simple]) -> bool {
    // Stops at the first false. The selector parser puts the tag first, and it is the cheapest test.
    for s in simples {
        if !simple_matches(doc, el, s) {
            return false;
        }
    }
    true
}

/// Does the element `el` match all the simple selectors of one compound? For the cascade of shadow trees. Out of line: a public `compound_matches` is
/// not inlined into the hot matcher.
#[inline(never)]
pub fn compound_match(doc: &Document, el: NodeId, simples: &[Simple]) -> bool {
    compound_matches(doc, el, simples)
}

/// The user action pseudo-classes. Out of line and cold: they are rare, and a hot call here slows every other simple selector.
#[cold]
#[inline(never)]
fn user_matches(doc: &Document, el: NodeId, u: User) -> bool {
    let user = doc.user();
    match u {
        User::Hover => doc.in_chain(el, user.hover),
        User::Active => doc.in_chain(el, user.active),
        User::Focus => user.focus == Some(el),
        User::FocusWithin => doc.in_chain(el, user.focus),
        User::FocusVisible => user.focus_visible && user.focus == Some(el),
    }
}

/// `:root` and `:scope`. A script can make more documents (`DOMParser`), and each has its root element. Out of line, as it is
/// rare in `simple_matches`.
#[inline(never)]
fn root_matches(doc: &Document, el: NodeId, simple: &Simple) -> bool {
    let Some(up) = doc.parent(el) else { return matches!(simple, Simple::Scope(s) if s.as_ref().and_then(|s| s.get()) == Some(el)) };
    match simple {
        Simple::Scope(scope) => match scope.as_ref().and_then(|s| s.get()) {
            Some(n) if n != doc.root() => el == n || up == n && matches!(doc.data(n), NodeData::Document),
            _ => up == doc.root(),
        },
        _ => is_root(doc, el),
    }
}

/// Is `el` the root element of a document (`:root`)?
#[inline]
pub(crate) fn is_root(doc: &Document, el: NodeId) -> bool {
    doc.parent(el).is_some_and(|up| matches!(doc.data(up), NodeData::Document))
}

/// Inlined by hand: a call for each simple selector makes `querySelectorAll` 8% slower, and the compiler does not always see it.
#[inline(always)]
fn simple_matches(doc: &Document, el: NodeId, simple: &Simple) -> bool {
    let &NodeData::Element { name, attrs } = doc.data(el) else { return false };
    match simple {
        Simple::Tag(tag) => name == *tag,
        Simple::Id(id) => doc.attr(el, Atom::ID) == Some(id),
        Simple::Class(class) => doc.has_class_id(el, *class),
        Simple::Attr { name, test } => doc.attrs(attrs).iter().find(|a| a.name == *name).is_some_and(|a| test_value(test, doc.text(a.value))),
        Simple::FirstChild => prev_element(doc, el).is_none(),
        Simple::LastChild => next_element(doc, el).is_none(),
        Simple::OnlyChild => prev_element(doc, el).is_none() && next_element(doc, el).is_none(),
        Simple::Nth(nth) => nth_matches(doc, el, *nth),
        Simple::Root | Simple::Scope(_) => root_matches(doc, el, simple),
        Simple::Empty => doc.children(el).all(|c| match *doc.data(c) {
            NodeData::Element { .. } => false,
            NodeData::Text(span) => doc.text(span).is_empty(),
            _ => true,
            // A comment does not count.
        }),
        Simple::Link => matches!(doc.atom_str(name), "a" | "area") && doc.attrs(attrs).iter().any(|a| doc.atom_str(a.name) == "href"),
        Simple::Defined => doc.is_defined(el),
        Simple::State(s) => doc.states(el).iter().any(|t| t == s),
        Simple::Form(f) => crate::form::matches(doc, el, *f),
        Simple::User(u) => user_matches(doc, el, *u),
        Simple::Never | Simple::Gen(_) => false,
        // The cascade offers a rule with `:host` to the host of its own tree only, so here the host needs a shadow root.
        Simple::Host(h) => host_matches(doc, el, h),
        Simple::Is(args) => args.iter().any(|simples| compound_matches(doc, el, simples)),
        Simple::Not(args) => !args.iter().any(|simples| compound_matches(doc, el, simples)),
        Simple::Complex(c) => complex_matches(doc, el, c),
        Simple::Has(h) => has_matches(doc, el, h),
        Simple::Container(q) => q.matches(doc, el),
    }
}

/// `:has()`: an element below `el` (or after it, for `+` and `~`) matches an argument whose last compound is `el` itself (`Has::anchor`).
/// An argument of one compound reads only what its combinator names: `>` the children, `+` the next element, `~` the later siblings. Any other
/// argument walks the subtree of `el`. Both stop at the first hit. The work counts for a host that asked (`HasMeter`), and a search that passes
/// the limit of the host gives up with `false`.
#[cold]
#[inline(never)]
fn has_matches(doc: &Document, el: NodeId, h: &crate::selector::Has) -> bool {
    crate::has_answers::answer(h, el, || has_now(doc, el, h))
}

/// `has_matches` of the tree as it is, also when the cascade has an answer.
pub(crate) fn has_now(doc: &Document, el: NodeId, h: &crate::selector::Has) -> bool {
    let over = HAS_WORK.with(|w| {
        let v = w.get();
        w.set(HasWork { depth: v.depth + 1, ..v });
        v.steps > v.limit
    });
    let found = !over && {
        let old = h.anchor.replace(Some(el));
        let found = has_search(doc, el, h);
        h.anchor.set(old);
        found
    };
    HAS_WORK.with(|w| {
        let v = w.get();
        w.set(HasWork { depth: v.depth - 1, ..v });
    });
    found
}

fn has_search(doc: &Document, el: NodeId, h: &crate::selector::Has) -> bool {
    let test = |n: NodeId| is_element(doc, n) && h.args.iter().any(|a| matches_from::<true>(doc, n, a));
    // `compounds[0]` is the subject and the last one is the anchor, so `[x, anchor]` is one compound and `x.combinator` is the one in front of it.
    let (mut kids, mut next, mut later, mut deep) = (false, false, false, false);
    for a in &h.args {
        match a.as_slice() {
            [x, _] => match x.combinator {
                Combinator::Child => kids = true,
                Combinator::Next => next = true,
                Combinator::Later => later = true,
                Combinator::Descendant => deep = true,
            },
            _ => deep = true,
        }
    }
    if !deep {
        if kids {
            for c in doc.children(el) {
                if has_tick(1) {
                    return false;
                }
                if test(c) {
                    return true;
                }
            }
        }
        let sibling = if later { doc.next_sibling(el) } else if next { next_element(doc, el) } else { None };
        for s in std::iter::successors(sibling, |&n| if later { doc.next_sibling(n) } else { None }) {
            if has_tick(1) {
                return false;
            }
            if test(s) {
                return true;
            }
        }
        return false;
    }
    let mut stack: Vec<NodeId> = doc.children(el).collect();
    if h.sibling {
        stack.extend(std::iter::successors(doc.next_sibling(el), |&n| doc.next_sibling(n)));
    }
    if has_tick(stack.len() as u64) {
        return false;
    }
    while let Some(n) = stack.pop() {
        if test(n) {
            return true;
        }
        let at = stack.len();
        stack.extend(doc.children(n));
        if has_tick((stack.len() - at) as u64) {
            return false;
        }
    }
    false
}

/// `:not()` or `:is()` with complex arguments. Each argument tests `el` with its first compound, then walks up or back from it, as in `matches`.
/// Out of line and cold, like `host_matches`: the hot arms stay small.
#[cold]
#[inline(never)]
fn complex_matches(doc: &Document, el: NodeId, c: &Complex) -> bool {
    if c.nearest {
        return nearest_matches(doc, el, &c.args[0][1].simples);
    }
    c.args.iter().any(|compounds| matches_from::<true>(doc, el, compounds)) != c.not
}

/// `:lang()` and `:dir()`: the nearest `lang`, on `el` or above it, is one of the languages. `list` is `[lang]` and a `[lang|=en i]` for each one.
#[cold]
fn nearest_matches(doc: &Document, el: NodeId, list: &[Simple]) -> bool {
    let [Simple::Attr { name, .. }, tests @ ..] = list else { return false };
    let Some(value) = doc.nearest_with(el, *name).and_then(|n| doc.attr(n, *name)) else { return false };
    tests.iter().any(|t| match t {
        // The selector value is lowercase already. No lowercase copy of the attribute: a page can ask for 50 languages for each element.
        Simple::Attr { test: AttrTest::Dash(v, _), .. } => value.as_bytes().split_at_checked(v.len()).is_some_and(|(a, rest)| a.eq_ignore_ascii_case(v.as_bytes()) && matches!(rest.first(), None | Some(b'-'))),
        _ => false,
    })
}

#[cold]
#[inline(never)]
fn host_matches(doc: &Document, el: NodeId, h: &Host) -> bool {
    doc.shadow_root(el).is_some() && if h.context { host_context(doc, el, &h.args) } else { h.args.iter().all(|simples| compound_matches(doc, el, simples)) }
}

/// `:host-context()`: `el` or one of its ancestors (a shadow root goes on to its host) matches the compound.
#[cold]
fn host_context(doc: &Document, el: NodeId, args: &[Vec<Simple>]) -> bool {
    std::iter::successors(Some(el), |&n| doc.parent_or_host(n)).any(|n| is_element(doc, n) && args.iter().all(|simples| compound_matches(doc, n, simples)))
}

/// Is the place of `el` among its sibling elements `a*n + b` for some `n >= 0`?
/// The places come from the document: it counts them for all the elements of a parent in one pass.
fn nth_matches(doc: &Document, el: NodeId, nth: Nth) -> bool {
    let place = i64::from(doc.sibling_place(el, nth.of_type, nth.from_end));
    let (a, b) = (i64::from(nth.a), i64::from(nth.b));
    if a == 0 { place == b } else { (place - b) % a == 0 && (place - b) / a >= 0 }
}

/// The value of the attribute against the test.
pub(crate) fn test_value(test: &AttrTest, value: &str) -> bool {
    match test {
        AttrTest::Exists => true,
        AttrTest::Equals(v, case) => with_case(value, *case, |value| value == &**v),
        AttrTest::Word(v, case) => !v.is_empty() && !v.contains(|c: char| c.is_ascii_whitespace()) && with_case(value, *case, |value| value.split_ascii_whitespace().any(|w| w == &**v)),
        AttrTest::Dash(v, case) => with_case(value, *case, |value| value == &**v || value.strip_prefix(&**v).is_some_and(|rest| rest.starts_with('-'))),
        // An empty value in `^=`, `$=` and `*=` matches nothing. This is the rule of the standard, and it is not what `starts_with("")` does.
        AttrTest::Prefix(v, case) => !v.is_empty() && with_case(value, *case, |value| value.starts_with(&**v)),
        AttrTest::Suffix(v, case) => !v.is_empty() && with_case(value, *case, |value| value.ends_with(&**v)),
        AttrTest::Contains(v, case) => !v.is_empty() && with_case(value, *case, |value| value.contains(&**v)),
    }
}

/// Run `check` on the value. With `Insensitive`, it runs on a lowercase copy (the selector value is lowercase already).
fn with_case(value: &str, case: Case, check: impl Fn(&str) -> bool) -> bool {
    match case {
        Case::Sensitive => check(value),
        Case::Insensitive => check(&value.to_ascii_lowercase()),
        // This allocates, but only for the `i` flag, and that is rare.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector::parse_selector_list;
    use bare_html::tree::parse;

    /// The elements of the page that match `selector`, as their `id` attributes. Every element in the test
    /// pages has an `id` (or `x` for the ones we do not ask about), so the answer is easy to read.
    fn find(html: &str, selector: &str) -> Vec<String> {
        let mut doc = parse(html);
        let list = parse_selector_list(selector, &mut doc).unwrap_or_else(|| panic!("{selector} did not parse"));
        let mut found = Vec::new();
        let mut stack = vec![doc.root()];
        // Walk the tree in document order. A stack, so no call recursion.
        while let Some(id) = stack.pop() {
            let kids: Vec<_> = doc.children(id).collect();
            stack.extend(kids.into_iter().rev());
            if is_element(&doc, id) && list.iter().any(|s| matches(&doc, id, s)) {
                found.push(doc.attr(id, Atom::ID).unwrap_or("?").to_string());
            }
        }
        found
    }

    const PAGE: &str = r#"<html id=html><body id=body>
        <div id=d1 class="box big"><p id=p1 class=intro>one</p><p id=p2>two</p><span id=s1></span></div>
        <div id=d2 class=box><ul id=u1><li id=l1><a id=a1 href="http://x.org/">x</a></li><li id=l2 class=on>two</li><li id=l3><!-- c --></li></ul></div>
        <p id=p3 lang=en-US data-k="A b">three</p>
    </body></html>"#;

    #[test]
    fn tag_class_id() {
        assert_eq!(find(PAGE, "p"), ["p1", "p2", "p3"]);
        assert_eq!(find(PAGE, "P"), ["p1", "p2", "p3"]);
        assert_eq!(find(PAGE, ".box"), ["d1", "d2"]);
        assert_eq!(find(PAGE, ".big.box"), ["d1"]);
        assert_eq!(find(PAGE, "div.box.big"), ["d1"]);
        assert_eq!(find(PAGE, "#p2"), ["p2"]);
        assert_eq!(find(PAGE, "p#p2.intro"), Vec::<String>::new());
        assert_eq!(find(PAGE, "#nothing"), Vec::<String>::new());
    }

    #[test]
    fn universal() {
        assert_eq!(find(PAGE, "*").len(), 14);
        // `html`, `head` (the tree builder adds it), `body`, and the 11 elements of the page.
        assert_eq!(find(PAGE, "div > *"), ["p1", "p2", "s1", "u1"]);
    }

    #[test]
    fn lists() {
        assert_eq!(find(PAGE, "#p1, #l2, .big"), ["d1", "p1", "l2"]);
    }

    #[test]
    fn descendant_and_child() {
        assert_eq!(find(PAGE, "div p"), ["p1", "p2"]);
        assert_eq!(find(PAGE, "body p"), ["p1", "p2", "p3"]);
        assert_eq!(find(PAGE, "div > p"), ["p1", "p2"]);
        assert_eq!(find(PAGE, "div li"), ["l1", "l2", "l3"]);
        assert_eq!(find(PAGE, "div > li"), Vec::<String>::new());
        assert_eq!(find(PAGE, "ul > li > a"), ["a1"]);
        assert_eq!(find(PAGE, "div ul > li a"), ["a1"]);
        assert_eq!(find(PAGE, "#d2 a"), ["a1"]);
        assert_eq!(find(PAGE, "#d1 a"), Vec::<String>::new());
    }

    #[test]
    fn descendant_tries_the_next_ancestor() {
        // `div div p`: the nearest `div` of the `p` has no `div` above it. The matcher must go on to the next ancestor.
        let html = "<div id=o><div id=m><section><div id=i><p id=x>x</p></div></section></div></div>";
        assert_eq!(find(html, "div div p"), ["x"]);
        assert_eq!(find(html, "#o div > p"), ["x"]);
        assert_eq!(find(html, "#m > div p"), Vec::<String>::new());
        assert_eq!(find(html, "#m section > div > p"), ["x"]);
    }

    #[test]
    fn sibling_combinators() {
        assert_eq!(find(PAGE, "p + p"), ["p2"]);
        assert_eq!(find(PAGE, "p + span"), ["s1"]);
        assert_eq!(find(PAGE, "p ~ span"), ["s1"]);
        assert_eq!(find(PAGE, "p.intro ~ *"), ["p2", "s1"]);
        assert_eq!(find(PAGE, "span + p"), Vec::<String>::new());
        assert_eq!(find(PAGE, "div + div"), ["d2"]);
        assert_eq!(find(PAGE, "div + p"), ["p3"]);
        assert_eq!(find(PAGE, "li.on + li"), ["l3"]);
        assert_eq!(find(PAGE, "li ~ li"), ["l2", "l3"]);
    }

    #[test]
    fn later_sibling_tries_the_next_sibling() {
        // `b ~ c`, with `a` before `b`: `a.x ~ i ~ c`. The nearest `i` before `c` must be tried, then the one before.
        let html = "<a id=a1 class=x></a><i id=i1></i><i id=i2></i><c id=c1></c>";
        assert_eq!(find(html, ".x ~ i ~ c"), ["c1"]);
        assert_eq!(find(html, "i + i ~ c"), ["c1"]);
        assert_eq!(find(html, "c ~ i"), Vec::<String>::new());
    }

    #[test]
    fn text_and_comments_are_not_siblings() {
        let html = "<p id=a></p> text <!-- c --><p id=b></p>";
        assert_eq!(find(html, "p + p"), ["b"]);
        assert_eq!(find(html, "p:first-child"), ["a"]);
    }

    #[test]
    fn attributes() {
        assert_eq!(find(PAGE, "[href]"), ["a1"]);
        assert_eq!(find(PAGE, "a[href]"), ["a1"]);
        assert_eq!(find(PAGE, "[href=\"http://x.org/\"]"), ["a1"]);
        assert_eq!(find(PAGE, "[href=x]"), Vec::<String>::new());
        assert_eq!(find(PAGE, "[class~=big]"), ["d1"]);
        assert_eq!(find(PAGE, "[class~=bi]"), Vec::<String>::new());
        assert_eq!(find(PAGE, "[lang|=en]"), ["p3"]);
        assert_eq!(find(PAGE, "[lang|=e]"), Vec::<String>::new());
        assert_eq!(find(PAGE, "[lang|=en-US]"), ["p3"]);
        assert_eq!(find(PAGE, "[href^=http]"), ["a1"]);
        assert_eq!(find(PAGE, "[href$=\".org/\"]"), ["a1"]);
        assert_eq!(find(PAGE, "[href*=x\\.o]"), ["a1"]);
        assert_eq!(find(PAGE, "[id^=l]"), ["l1", "l2", "l3"]);
        assert_eq!(find(PAGE, "[id=p1]"), ["p1"]);
    }

    #[test]
    fn attribute_case_and_empty_values() {
        assert_eq!(find(PAGE, "[data-k=\"A b\"]"), ["p3"]);
        assert_eq!(find(PAGE, "[data-k=\"a b\"]"), Vec::<String>::new());
        assert_eq!(find(PAGE, "[data-k=\"a b\" i]"), ["p3"]);
        assert_eq!(find(PAGE, "[data-k^=\"A B\" i]"), ["p3"]);
        assert_eq!(find(PAGE, "[DATA-K]"), ["p3"]);
        for empty in ["[lang^='']", "[lang$='']", "[lang*='']", "[lang~='']", "[lang~='a b']"] {
            assert_eq!(find(PAGE, empty), Vec::<String>::new(), "{empty}");
        }
        assert_eq!(find("<p id=e lang=''></p>", "[lang='']"), ["e"]);
    }

    #[test]
    fn class_splits_on_white_space() {
        let html = "<p id=a class=' x\ty\nz '></p><p id=b class='xy'></p>";
        assert_eq!(find(html, ".y"), ["a"]);
        assert_eq!(find(html, ".z"), ["a"]);
        assert_eq!(find(html, ".x"), ["a"]);
    }

    #[test]
    fn a_class_is_an_exact_name() {
        // The case counts, a repeat is one class, and a name that is a prefix of another is another class.
        let html = "<p id=a class='x x Y'></p><p id=b class='y'></p><p id=c class='xx'></p><p id=d class=''></p><p id=e></p>";
        assert_eq!(find(html, ".x"), ["a"]);
        assert_eq!(find(html, ".Y"), ["a"]);
        assert_eq!(find(html, ".y"), ["b"]);
        assert_eq!(find(html, ".x.Y"), ["a"]);
        assert_eq!(find(html, ".xx"), ["c"]);
        assert_eq!(find(html, "p:not(.x)"), ["b", "c", "d", "e"]);
    }

    /// A selector that is parsed after another one has made the class lists of the elements still sees the classes that it uses.
    #[test]
    fn a_class_that_a_later_selector_uses_matches() {
        let html = "<p id=a class='x y'></p><p id=b class='y'></p><p id=c class='z'></p><p id=d></p>";
        let mut doc = parse(html);
        let ids = |doc: &Document, list: &[crate::selector::Selector]| -> Vec<String> {
            let mut found = Vec::new();
            for id in doc.children(doc.root()).flat_map(|h| doc.children(h)).flat_map(|b| doc.children(b)).collect::<Vec<_>>() {
                if is_element(doc, id) && list.iter().any(|s| matches(doc, id, s)) {
                    found.push(doc.attr(id, Atom::ID).unwrap_or("?").to_string());
                }
            }
            found
        };
        let first = parse_selector_list(".x", &mut doc).unwrap();
        assert_eq!(ids(&doc, &first), ["a"]);
        // `.y` and `.z` were on the elements before any selector used them.
        let second = parse_selector_list(".y, .z", &mut doc).unwrap();
        assert_eq!(ids(&doc, &second), ["a", "b", "c"]);
        assert_eq!(ids(&doc, &first), ["a"]);
        doc.set_attr(doc.children(doc.root()).flat_map(|h| doc.children(h)).flat_map(|b| doc.children(b)).nth(3).unwrap(), "class", "w x");
        let third = parse_selector_list(".w", &mut doc).unwrap();
        assert_eq!(ids(&doc, &third), ["d"]);
    }

    #[test]
    fn structural_pseudo_classes() {
        assert_eq!(find(PAGE, "li:first-child"), ["l1"]);
        assert_eq!(find(PAGE, "li:last-child"), ["l3"]);
        assert_eq!(find(PAGE, "ul:only-child"), ["u1"]);
        assert_eq!(find(PAGE, "p:first-child"), ["p1"]);
        assert_eq!(find(PAGE, "span:last-child"), ["s1"]);
        assert_eq!(find(PAGE, "span:only-child"), Vec::<String>::new());
        assert_eq!(find(PAGE, ":root"), ["html"]);
        assert_eq!(find(PAGE, "* > :root"), Vec::<String>::new());
        assert_eq!(find(PAGE, "li:empty"), ["l3"]);
        assert_eq!(find(PAGE, "span:empty"), ["s1"]);
        assert_eq!(find(PAGE, "p:empty"), Vec::<String>::new());
        assert_eq!(find(PAGE, ":link"), ["a1"]);
        assert_eq!(find(PAGE, "a:hover"), Vec::<String>::new());
        assert_eq!(find(PAGE, "a:visited, a:focus"), Vec::<String>::new());
    }

    #[test]
    fn nth_child_and_type() {
        assert_eq!(find(PAGE, "li:nth-child(2)"), ["l2"]);
        assert_eq!(find(PAGE, "li:nth-child(odd)"), ["l1", "l3"]);
        assert_eq!(find(PAGE, "li:nth-child(even)"), ["l2"]);
        assert_eq!(find(PAGE, "li:nth-child(n+2)"), ["l2", "l3"]);
        assert_eq!(find(PAGE, "li:nth-child(-n+2)"), ["l1", "l2"]);
        assert_eq!(find(PAGE, "li:nth-child(3n)"), ["l3"]);
        assert_eq!(find(PAGE, "li:nth-child(0)"), Vec::<String>::new());
        assert_eq!(find(PAGE, "li:nth-last-child(1)"), ["l3"]);
        assert_eq!(find(PAGE, "li:nth-last-child(2n)"), ["l2"]);
        // In `d1`: p, p, span. The span is the 3rd child, and the first of its type.
        assert_eq!(find(PAGE, "#d1 > :nth-child(3)"), ["s1"]);
        assert_eq!(find(PAGE, "#d1 > p:nth-of-type(2)"), ["p2"]);
        assert_eq!(find(PAGE, "#d1 > :nth-of-type(1)"), ["p1", "s1"]);
        assert_eq!(find(PAGE, "#d1 > p:nth-last-of-type(1)"), ["p2"]);
        assert_eq!(find(PAGE, "p:first-of-type"), ["p1", "p3"]);
        assert_eq!(find(PAGE, "p:last-of-type"), ["p2", "p3"]);
        assert_eq!(find(PAGE, "div:nth-child(2n+1)"), ["d1"]);
    }

    #[test]
    fn not() {
        assert_eq!(find(PAGE, "p:not(.intro)"), ["p2", "p3"]);
        assert_eq!(find(PAGE, "li:not(.on):not(:first-child)"), ["l3"]);
        assert_eq!(find(PAGE, "li:not(.on, :last-child)"), ["l1"]);
        assert_eq!(find(PAGE, "div:not([class~=big])"), ["d2"]);
        assert_eq!(find(PAGE, "li:not(:not(.on))"), ["l2"]);
        assert_eq!(find(PAGE, "p:not(*)"), Vec::<String>::new());
        assert_eq!(find(PAGE, "li:not(a)"), ["l1", "l2", "l3"]);
    }

    #[test]
    fn complex_arguments() {
        // The argument matches the element, then walks up or back from it.
        assert_eq!(find(PAGE, "a:not(.box a)"), Vec::<String>::new());
        assert_eq!(find(PAGE, "a:not(#d1 a)"), ["a1"]);
        assert_eq!(find(PAGE, "p:not(div > p)"), ["p3"]);
        assert_eq!(find(PAGE, "p:not(.intro + p, .box > .intro)"), ["p3"]);
        assert_eq!(find(PAGE, "li:not(#u1 > .on)"), ["l1", "l3"]);
        assert_eq!(find(PAGE, "li:not(.on ~ li)"), ["l1", "l2"]);
        assert_eq!(find(PAGE, "li:not(.big li)"), ["l1", "l2", "l3"]);
        assert_eq!(find(PAGE, "li:is(.on ~ li, :first-child)"), ["l1", "l3"]);
        assert_eq!(find(PAGE, "li:where(#d2 > ul > li)"), ["l1", "l2", "l3"]);
        assert_eq!(find(PAGE, "*:is(.box .intro)"), ["p1"]);
        // The argument does not reach past the element: `#d1 p` is not `p` inside `#d1` inside the subject.
        assert_eq!(find(PAGE, "div:is(#d1 p)"), Vec::<String>::new());
        assert_eq!(find(PAGE, ":not(:is(.box *) *)").iter().filter(|i| i.starts_with('l')).count(), 0);
        let wiki = r##"<div id=c><p id=x><a id=w1 href="/a" title=A>a</a><a id=w2 class=extiw href="/b" title=B>b</a>
            <a id=w3 href="/c">c</a><a id=w4 href="#n" title=N>n</a></p><span class=mw-cite-backlink><a id=w5 href="/d" title=D>d</a></span></div>"##;
        assert_eq!(find(wiki, r##"#c a[href][title]:not(.extiw, .mw-cite-backlink a, [href^="#"])"##), ["w1"]);
    }

    #[test]
    fn is_and_where() {
        assert_eq!(find(PAGE, "li:is(.on, :last-child)"), ["l2", "l3"]);
        assert_eq!(find(PAGE, "li:where(.on, :last-child)"), ["l2", "l3"]);
        assert_eq!(find(PAGE, ":is(p, li).on"), ["l2"]);
        assert_eq!(find(PAGE, "li:is(:not(.on))"), ["l1", "l3"]);
        assert_eq!(find(PAGE, "li:is(:hover)"), Vec::<String>::new());
    }

    #[test]
    fn nodes_that_are_not_elements_never_match() {
        let mut doc = parse("<p id=a>text</p>");
        let list = parse_selector_list("*, :not(p), :empty", &mut doc).unwrap();
        assert_eq!(list.len(), 3);
        let p = doc.children(doc.children(doc.children(doc.root()).next().unwrap()).last().unwrap()).next().unwrap();
        // The document, then `html`, then its last child `body`, then the first child of `body`: the `p`.
        let t = doc.children(p).next().unwrap();
        assert!(matches!(doc.data(t), NodeData::Text(_)));
        assert!(!list.iter().any(|s| matches(&doc, t, s)));
        assert!(!list.iter().any(|s| matches(&doc, doc.root(), s)));
    }

    #[test]
    fn deep_trees_do_not_overflow() {
        // 20,000 nested divs, made by hand (the tree builder is slow for a tree this deep, and this test is not about it).
        // The descendant walk is a loop, and the selector has a few compounds, so the stack is small.
        let mut doc = Document::new();
        let mut el = doc.root();
        for _ in 0..20_000 {
            el = doc.insert_element(el, None, "div", &[] as &[(&str, &str)]);
        }
        let p = doc.insert_element(el, None, "p", &[] as &[(&str, &str)]);
        let list = parse_selector_list("div div div p, section p", &mut doc).unwrap();
        assert!(matches(&doc, p, &list[0]));
        assert!(!matches(&doc, p, &list[1]));
    }

    /// The user action pseudo-classes read `Document::user`: `:hover` and `:active` match the element and its ancestors, `:focus`
    /// only the focused element, `:focus-within` it and its ancestors, `:focus-visible` it while it shows a ring.
    #[test]
    fn user_action_state() {
        let mut doc = parse(PAGE);
        let by_id = |doc: &Document, id: &str| {
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                if is_element(doc, n) && doc.attr(n, Atom::ID) == Some(id) {
                    return n;
                }
                stack.extend(doc.children(n));
            }
            panic!("{id}")
        };
        let ids = |doc: &mut Document, sel: &str| {
            let list = parse_selector_list(sel, doc).unwrap();
            let mut out: Vec<String> = Vec::new();
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                let kids: Vec<_> = doc.children(n).collect();
                stack.extend(kids.into_iter().rev());
                if is_element(doc, n) && list.iter().any(|s| matches(doc, n, s)) {
                    out.push(doc.attr(n, Atom::ID).unwrap_or("?").to_string());
                }
            }
            out
        };
        let a1 = by_id(&doc, "a1");
        assert!(doc.set_hover(Some(a1)));
        assert!(!doc.set_hover(Some(a1)), "the same element is no change");
        assert_eq!(ids(&mut doc, "a:hover"), ["a1"]);
        assert_eq!(ids(&mut doc, "li:hover, div:hover"), ["d2", "l1"]);
        assert_eq!(ids(&mut doc, ":not(:hover)").len(), 8, "14 elements (with `head`), 6 on the way to `a1`");
        doc.set_active(Some(by_id(&doc, "l2")));
        assert_eq!(ids(&mut doc, "li:active"), ["l2"]);
        assert_eq!(ids(&mut doc, ":active:hover"), ["html", "body", "d2", "u1"]);
        doc.set_focus(Some(a1), false);
        assert_eq!(ids(&mut doc, ":focus"), ["a1"]);
        assert_eq!(ids(&mut doc, "ul:focus-within"), ["u1"]);
        assert_eq!(ids(&mut doc, ":focus-visible"), Vec::<String>::new());
        doc.set_focus(Some(a1), true);
        assert_eq!(ids(&mut doc, "a:focus-visible"), ["a1"]);
        assert_eq!(doc.user().revision, [1, 1, 2]);
        doc.set_hover(None);
        doc.set_active(None);
        doc.set_focus(None, true);
        assert_eq!(ids(&mut doc, ":hover, :active, :focus, :focus-within"), Vec::<String>::new());
    }
}
