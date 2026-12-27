//! Tests of the step charge of `:has()` in `querySelectorAll`, `querySelector`, `matches`, `closest` and `Browser::query_all` (the
//! agent locators). The charge is the work that the matcher did, not a bound of the worst case. A script with a big list must run.
//! A script with a truly quadratic `:has()` must still end by the step budget, and quickly.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_vex::value::Value;

fn browser_with(html: &str, steps: u64) -> Browser {
    Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: steps, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn show(b: &mut Browser, r: Result<Value, Error>) -> String {
    match r {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) => format!("throw:{}", b.it.display(v)),
        Err(Error::Limit(l)) => format!("limit:{l:?}"),
        Err(e) => format!("other:{e:?}"),
    }
}

fn js(b: &mut Browser, src: &str) -> String {
    let r = b.run_script(src);
    show(b, r)
}

/// A list of `rows` rows: `<div class=r><a href=x>t</a></div>`.
fn rows(n: usize) -> String {
    format!("<!doctype html><html><body>{}</body></html>", "<div class=r><a href=x>t</a></div>".repeat(n))
}

#[test]
fn has_child_counts_1000_and_5000_rows() {
    for n in [1000, 5000] {
        let mut b = browser_with(&rows(n), 100_000_000);
        assert_eq!(js(&mut b, "document.querySelectorAll('div:has(> a[href])').length"), n.to_string(), "{n} rows");
        assert_eq!(js(&mut b, "document.querySelectorAll('div:has(a)').length"), n.to_string(), "{n} rows, descendant");
        assert_eq!(js(&mut b, "document.querySelectorAll('div:has(> p)').length"), "0", "{n} rows, no match");
        assert_eq!(js(&mut b, "document.querySelector('div:has(> a[href])') === document.querySelector('.r')"), "true");
    }
}

#[test]
fn matches_and_closest_on_1000_and_5000_rows() {
    for n in [1000, 5000] {
        let mut b = browser_with(&rows(n), 100_000_000);
        let src = "var c = 0, l = document.getElementsByTagName('a'); for (var i = 0; i < l.length; i++) { \
             if (l[i].closest('div:has(> a)') === l[i].parentNode) c++; if (l[i].parentNode.matches('div:has(> a[href])')) c++; if (l[i].matches(':has(> a)')) c += 1000000; } c";
        assert_eq!(js(&mut b, src), (2 * n).to_string(), "{n} rows");
    }
}

#[test]
fn agent_locator_query_all_runs_on_5000_rows() {
    let mut b = browser_with(&rows(5000), 100_000_000);
    assert_eq!(b.query_all("div:has(> a[href])").expect("query").len(), 5000);
    assert_eq!(b.query_all("div:has(> p)").expect("query").len(), 0);
}

/// Six thousand flat siblings: `div:has(~ .none)` looks at all the siblings after each `div`. That is 18 M visits for one call.
#[test]
fn truly_quadratic_has_ends_by_the_budget_in_time() {
    let html = format!("<!doctype html><html><body>{}</body></html>", "<div></div>".repeat(6000));
    let t = std::time::Instant::now();
    let mut b = browser_with(&html, 5_000_000);
    let out = js(&mut b, "var n = 0; for (var k = 0; k < 50; k++) n += document.querySelectorAll('div:has(~ .none)').length; n");
    assert!(out.starts_with("limit:"), "{out}");
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    // The page goes on: the next task starts with a new budget.
    assert_eq!(js(&mut b, "1 + 1"), "2");
}

/// One call may do more work than the budget that is left: the matcher stops inside the call, at about the budget.
#[test]
fn one_call_is_bounded_by_the_steps_that_are_left() {
    let html = format!("<!doctype html><html><body>{}</body></html>", "<div></div>".repeat(30000));
    for (call, steps) in [
        ("document.querySelectorAll('div:has(~ .none)')", 3_000_000),
        ("document.querySelector('div + div:has(~ .none)')", 3_000_000),
        ("document.body.firstChild.matches('div:has(~ .none)')", 10_000),
    ] {
        let t = std::time::Instant::now();
        let mut b = browser_with(&html, steps);
        let out = js(&mut b, &format!("{call} ? 1 : 0"));
        assert!(out.starts_with("limit:"), "{call}: {out}");
        assert!(t.elapsed().as_secs() < 20, "{call}: {:?}", t.elapsed());
    }
}

#[test]
fn nested_has_in_a_deep_chain_ends_by_the_budget() {
    // `:has(:has(.none))` on 400 nested divs: each level walks the levels below it, and each of those walks them again.
    let html = format!("<!doctype html><html><body>{}{}</body></html>", "<div>".repeat(400), "</div>".repeat(400));
    let t = std::time::Instant::now();
    let mut b = browser_with(&html, 2_000_000);
    let out = js(&mut b, "var n = 0; for (var k = 0; k < 100; k++) n += document.querySelectorAll('div:has(div:has(div:has(.none)))').length; n");
    assert!(out.starts_with("limit:"), "{out}");
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
}

/// A tree from a seed: 80 elements `div`, `b`, `i`, `p` with a class `x` here and there, and text nodes between them.
const TREE: &str = "
var seed = SEED;
function rnd(n) { seed = (seed * 48271) % 2147483647; return Math.floor(seed / 7) % n; }
var tags = ['div', 'b', 'i', 'p'], root = document.createElement('div'); root.id = 'root'; document.body.appendChild(root);
var made = [root];
for (var k = 0; k < 80; k++) {
  var e = document.createElement(tags[rnd(4)]); if (rnd(3) == 0) e.className = 'x'; e.setAttribute('data-k', k);
  var p = made[rnd(made.length)]; var at = p.childNodes.length ? p.childNodes[rnd(p.childNodes.length + 1)] || null : null;
  if (rnd(4) == 0) p.insertBefore(document.createTextNode(' t '), at);
  p.insertBefore(e, at); made.push(e);
}
function kids(e) { return Array.prototype.slice.call(e.children); }
function desc(e) { return Array.prototype.slice.call(e.querySelectorAll('*')); }
function after(e) { var r = []; for (var s = e.nextElementSibling; s; s = s.nextElementSibling) r.push(s); return r; }
function between(i, top) { var r = []; for (var a = i.parentElement; a && a !== top; a = a.parentElement) r.push(a); return r; }
var is = function(s) { return function(e) { return e.matches(s); }; };
var oracle = [
  ['div:has(> b)', function(e) { return e.matches('div') && kids(e).some(is('b')); }],
  ['div:has(b)', function(e) { return e.matches('div') && desc(e).some(is('b')); }],
  ['div:has(+ i)', function(e) { return e.matches('div') && !!e.nextElementSibling && e.nextElementSibling.matches('i'); }],
  ['div:has(~ i)', function(e) { return e.matches('div') && after(e).some(is('i')); }],
  ['*:has(> b, + i)', function(e) { return kids(e).some(is('b')) || (!!e.nextElementSibling && e.nextElementSibling.matches('i')); }],
  ['div:not(:has(> b))', function(e) { return e.matches('div') && !kids(e).some(is('b')); }],
  [':is(div, p):has(> b.x)', function(e) { return e.matches('div, p') && kids(e).some(is('b.x')); }],
  ['div:has(> div:has(> b))', function(e) { return e.matches('div') && kids(e).some(function(c) { return c.matches('div') && kids(c).some(is('b')); }); }],
  ['div:has(:not(b))', function(e) { return e.matches('div') && desc(e).some(function(c) { return !c.matches('b'); }); }],
  ['div:has(div:has(i))', function(e) { return e.matches('div') && desc(e).some(function(c) { return c.matches('div') && desc(c).some(is('i')); }); }],
  ['div:has(> b + i)', function(e) { return e.matches('div') && kids(e).some(function(c) { return c.matches('i') && !!c.previousElementSibling && c.previousElementSibling.matches('b'); }); }],
  ['div:has(b i)', function(e) { return e.matches('div') && desc(e).some(function(c) { return c.matches('i') && between(c, e).some(is('b')); }); }],
  ['div:has(> b > i)', function(e) { return e.matches('div') && kids(e).some(function(c) { return c.matches('b') && kids(c).some(is('i')); }); }],
  ['div:has(+ b ~ i)', function(e) { return e.matches('div') && !!e.nextElementSibling && e.nextElementSibling.matches('b') && after(e.nextElementSibling).some(is('i')); }],
  ['p:has(.x)', function(e) { return e.matches('p') && desc(e).some(is('.x')); }],
  ['.x:has(~ .x, > i)', function(e) { return e.matches('.x') && (after(e).some(is('.x')) || kids(e).some(is('i'))); }],
  [':not(div:has(> i)) > b', function(e) { return e.matches('b') && !!e.parentElement && !(e.parentElement.matches('div') && kids(e.parentElement).some(is('i'))); }],
  ['div:is(:has(> b), :has(> i))', function(e) { return e.matches('div') && (kids(e).some(is('b')) || kids(e).some(is('i'))); }],
];
var bad = [], total = 0;
for (var q = 0; q < oracle.length; q++) {
  var got = Array.prototype.map.call(document.querySelectorAll(oracle[q][0]), function(e) { return e.id || e.getAttribute('data-k'); }).join();
  var all = document.getElementsByTagName('*'), want = [];
  for (var j = 0; j < all.length; j++) if (oracle[q][1](all[j])) want.push(all[j].id || all[j].getAttribute('data-k'));
  total += want.length;
  if (got !== want.join()) bad.push(oracle[q][0] + ' got [' + got + '] want [' + want.join() + ']');
  // `matches` on each element must agree with the list.
  for (var j = 0; j < all.length; j++) if (all[j].matches(oracle[q][0]) !== oracle[q][1](all[j])) bad.push('matches ' + oracle[q][0] + ' at ' + j);
  // `closest` from each element: the nearest ancestor-or-self that the oracle takes.
  for (var j = 0; j < all.length; j += 7) { var w = null; for (var a = all[j]; a; a = a.parentElement) if (oracle[q][1](a)) { w = a; break; } if (all[j].closest(oracle[q][0]) !== w) bad.push('closest ' + oracle[q][0] + ' at ' + j); }
}
bad.length ? bad.join(' | ') : 'ok ' + total
";

#[test]
fn has_results_equal_the_plain_oracle_on_generated_trees() {
    let mut total = 0;
    for seed in [1, 7, 42, 1234, 99991] {
        // No budget: the old charge was a bound of the worst case, and nested `:has()` is over it on 80 elements.
        let mut b = browser_with("<!doctype html><html><body></body></html>", u64::MAX);
        let out = js(&mut b, &TREE.replace("SEED", &seed.to_string()));
        assert!(out.starts_with("ok "), "seed {seed}: {out}");
        total += out[3..].parse::<usize>().unwrap();
    }
    // The trees are not empty: the selectors found something.
    assert!(total > 200, "{total}");
}

/// `:has()` inside `:not()`, `:is()` with a combinator in the argument, and a `:has()` inside the argument of another.
#[test]
fn has_inside_complex_arguments_matches_like_before() {
    let html = "<!doctype html><html><body><section id=s><div id=a><b class=x></b></div><div id=b><i></i></div><div id=c></div><p id=d></p></section></body></html>";
    let mut b = browser_with(html, 100_000_000);
    let ids = "function ids(q) { return Array.prototype.map.call(document.querySelectorAll(q), function(e) { return e.id; }).join(); } ";
    for (q, want) in [
        ("section > :not(div:has(> b))", "b,c,d"),
        (":is(section div, p):has(> i)", "b"),
        ("div:not(section:has(> p) > div)", ""),
        ("div:has(> b):not(:has(> i))", "a"),
        ("section:has(div:has(> i)) > p", "d"),
        ("div:has(:is(b, i)) + div", "b,c"),
        ("div:has(> :not(b)) ~ p", "d"),
    ] {
        assert_eq!(js(&mut b, &format!("{ids} ids({q:?})")), want, "{q}");
    }
}
