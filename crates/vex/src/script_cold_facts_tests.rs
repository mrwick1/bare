//! Tests of cold parse facts (`script.rs`, `Lazy::drop_cold`): a text in the file mapping drops its facts, and the next lazy compile
//! of one of its functions parses the text again. The results, `toString` and the stack lines are the same as with no drop.
use crate::interp_rt::Realm;
use crate::script;
use crate::source_map::MIN_MAPPED;
use bare_js_api::enter;
use std::time::Duration;

/// Mapped text needs a Unix that runs system calls. Elsewhere the text stays on the heap and keeps its facts.
const MAPS: bool = cfg!(all(unix, not(miri)));

/// Nested functions, arrows, classes, a direct `eval`, default parameters and functions that nobody calls before the drop. A comment
/// at the end makes the text large enough for the file mapping.
fn text() -> String {
    let mut s = String::from(
        r#"
function outer(a, b = a * 2) {
  function mid(c) { const add = (d) => (e = 1) => a + b + c + d + e; return add; }
  return mid;
}
class Base { constructor(x) { this.x = x; } get twice() { return this.x * 2; } static make(x) { return new Base(x); } }
class Kid extends Base { constructor(x) { super(x + 1); } more() { return super.twice + 1; } }
function ev(a) { var hidden = 5; return eval("hidden + a"); }
function counter() { let n = 0; return { inc: () => ++n, get: function () { return n; } }; }
function* gen(k) { yield k; yield k + 1; }
async function later(v) { return v * 3; }
function thrower() {
  return new Error("x");
}
function early() { return 1; }
"#,
    );
    s.push_str("/*");
    s.push_str(&"x".repeat(MIN_MAPPED));
    s.push_str("*/\n");
    s
}

/// The program that runs after the (maybe) drop. Each `drop` step drops the cold facts again.
const STEPS: [&str; 6] = [
    "var m = outer(1); var r1 = String(m(10)(100)());",
    "var r2 = String(m(20)(200)(3)) + ',' + String(outer(2, 0)(1)(1)(1));",
    "var k = new Kid(4); var r3 = [k.twice, k.more(), Base.make(7).x].join();",
    "var c = counter(); c.inc(); c.inc(); var r4 = [c.get(), ev(10), [...gen(5)].join('-'), [3, 4].map(x => x + 1).join()].join();",
    "var r5 = later.toString() + '|' + early.toString() + '|' + m.toString() + '|' + thrower.toString();",
    "var r6 = thrower().stack;",
];

fn global_text(r: &mut Realm, name: &str) -> String {
    enter(r, |s| {
        let g = s.global();
        let v = s.get_str(g, name).unwrap();
        s.as_str(v).map(|t| t.to_string_lossy()).unwrap_or_default()
    })
}

/// Run [`text`] and then [`STEPS`]; with `drop`, the facts are dropped before each step. Gives `r1` to `r6`, and the cold texts seen
/// before each step.
fn run(drop: bool) -> (Vec<String>, Vec<usize>) {
    let mut r = script::load("").unwrap().realm;
    r.run_text(&text()).unwrap();
    r.run_text("var r0 = String(early());").unwrap();
    let mut cold = Vec::new();
    for step in STEPS {
        if drop {
            r.lazy.as_mut().unwrap().drop_cold(Duration::ZERO);
        }
        cold.push(r.lazy.as_ref().unwrap().cold_units());
        r.run_text(step).unwrap();
    }
    ((1..=6).map(|i| global_text(&mut r, &format!("r{i}"))).collect(), cold)
}

#[test]
fn results_source_text_and_stack_are_the_same_after_a_drop() {
    let (plain, none) = run(false);
    let (dropped, cold) = run(true);
    assert!(none.iter().all(|&n| n == 0), "{none:?}");
    // Each step drops the facts of the big text again (it still has stubs). A small text stays on the heap and keeps its facts.
    assert!(cold.iter().all(|&n| n == MAPS as usize), "{cold:?}");
    assert_eq!(plain, dropped);
    assert_eq!(plain[0], "114");
    assert_eq!(plain[1], "226,5");
    assert_eq!(plain[2], "10,11,7");
    assert_eq!(plain[3], "2,15,5-6,4,5");
    assert!(plain[4].starts_with("async function later(v) { return v * 3; }|function early() { return 1; }|function mid(c)"), "{}", plain[4]);
    assert!(plain[5].starts_with("Error: x\n    at thrower (<anonymous>:13:10)"), "{}", plain[5]);
}

#[test]
fn a_text_with_no_stub_left_and_a_small_text_keep_their_facts() {
    let mut r = script::load("").unwrap().realm;
    let mut big = String::from("function only() { return 2; }\n/*");
    big.push_str(&"y".repeat(MIN_MAPPED));
    big.push_str("*/\n");
    r.run_text(&big).unwrap();
    r.run_text("function small() { return 3; }").unwrap();
    r.run_text("var a = String(only());").unwrap();
    r.lazy.as_mut().unwrap().drop_cold(Duration::ZERO);
    assert_eq!(r.lazy.as_ref().unwrap().cold_units(), 0);
    r.run_text("var b = String(small());").unwrap();
    assert_eq!((global_text(&mut r, "a"), global_text(&mut r, "b")), ("2".into(), "3".into()));
}

#[test]
fn a_hot_text_keeps_its_facts() {
    let mut r = script::load("").unwrap().realm;
    r.run_text(&text()).unwrap();
    r.lazy.as_mut().unwrap().drop_cold(Duration::from_secs(3600));
    assert_eq!(r.lazy.as_ref().unwrap().cold_units(), 0);
}

#[test]
fn a_syntax_error_in_an_inner_function_fails_the_load() {
    let mut r = script::load("").unwrap().realm;
    let mut bad = String::from("function outer() { function inner() { var x = ; } return inner; }\n/*");
    bad.push_str(&"z".repeat(MIN_MAPPED));
    bad.push_str("*/\n");
    let Err(crate::api::RunError::Throw(e)) = r.run_text(&bad) else { panic!("the load must throw") };
    let t = r.error_text(e);
    assert!(t.starts_with("SyntaxError"), "{t}");
}
