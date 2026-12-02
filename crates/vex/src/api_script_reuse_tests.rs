//! Tests of the reuse of a script code: the same text run again adds no code to the realm (`api_script.rs`).
use super::*;
use crate::script;
use bare_js_api::{Scope, task};

fn show(s: &mut Scope<'_, Realm>, v: Local<'_>) -> String {
    match s.to_string(v) {
        Ok(t) => s.as_str(t).map(|t| t.to_string_lossy()).unwrap_or_default(),
        Err(_) => "<error>".into(),
    }
}

fn realm() -> Realm {
    script::load("").unwrap().realm
}

fn shown<'s>(s: &mut Scope<'s, Realm>, r: Result<Local<'s>, Error<'s>>) -> String {
    match r {
        Ok(v) => show(s, v),
        Err(Error::Throw(v)) => format!("throw:{}", show(s, v)),
        Err(Error::Abort(a)) => format!("abort:{a:?}"),
    }
}

fn run(r: &mut Realm, src: &str) -> String {
    task(r, |s| {
        let v = s.run_script(src);
        shown(s, v)
    })
    .unwrap()
}

fn run_named(r: &mut Realm, src: &str, name: &str) -> String {
    task(r, |s| {
        let v = s.run_script_named(src, name);
        shown(s, v)
    })
    .unwrap()
}

/// Indirect eval of `src`: `(0, eval)(src)`.
fn eval(r: &mut Realm, src: &str) -> String {
    task(r, |s| {
        let ev = s.eval_function().unwrap();
        let (t, x) = (s.undefined(), s.string(src).unwrap());
        let v = s.call(ev, t, &[x]);
        shown(s, v)
    })
    .unwrap()
}

fn run_ci(r: &mut Realm, ci: usize) -> String {
    task(r, |s| {
        let res = s.engine().run_code(ci, false);
        let v = s.engine().a_ret(res);
        shown(s, v)
    })
    .unwrap()
}

#[test]
fn the_same_script_text_run_again_adds_no_code() {
    let mut r = realm();
    let src = "(globalThis.n = (globalThis.n || 0) + 1)";
    run(&mut r, src);
    let len = r.prog.len();
    for _ in 1..1000 {
        run(&mut r, src);
        assert_eq!(r.prog.len(), len);
    }
    assert_eq!(run(&mut r, "n"), "1000");
}

#[test]
fn the_same_indirect_eval_text_run_again_adds_no_code() {
    let mut r = realm();
    let src = "(globalThis.n = (globalThis.n || 0) + 1)";
    eval(&mut r, src);
    let len = r.prog.len();
    for _ in 1..1000 {
        eval(&mut r, src);
        assert_eq!(r.prog.len(), len);
    }
    assert_eq!(run(&mut r, "n"), "1000");
}

#[test]
fn a_script_with_an_inner_function_still_makes_a_new_function_each_run() {
    let mut r = realm();
    run(&mut r, "globalThis.f = () => 1");
    run(&mut r, "globalThis.g = f");
    run(&mut r, "globalThis.f = () => 1");
    assert_eq!(run(&mut r, "f === g"), "false");
    assert_eq!(run(&mut r, "f()"), "1");
}

#[test]
fn a_script_that_throws_twice_gives_the_same_stack() {
    let mut r = realm();
    let stack = |r: &mut Realm| {
        task(r, |s| match s.run_script_named("\n  throw new Error('x')", "https://a.test/t.js") {
            Err(Error::Throw(e)) => {
                let st = s.get_str(e, "stack").unwrap();
                show(s, st)
            }
            other => format!("{}", other.is_ok()),
        })
        .unwrap()
    };
    let first = stack(&mut r);
    assert_eq!(first, "Error: x\n    at https://a.test/t.js:2:9");
    assert_eq!(stack(&mut r), first);
}

#[test]
fn different_texts_and_names_stay_apart() {
    let mut r = realm();
    assert_eq!(run(&mut r, "1 + 1"), "2");
    assert_eq!(run(&mut r, "1 + 2"), "3");
    let src = "(function () { try { null.x } catch (e) { return e.stack } })()";
    let a = run_named(&mut r, src, "https://a.test/a.js");
    let b = run_named(&mut r, src, "https://b.test/b.js");
    let a2 = run_named(&mut r, src, "https://a.test/a.js");
    assert!(a.contains("https://a.test/a.js"), "{a}");
    assert!(b.contains("https://b.test/b.js") && !b.contains("a.test"), "{b}");
    assert!(a2.contains("https://a.test/a.js") && !a2.contains("b.test"), "{a2}");
}

#[test]
fn a_script_with_a_tagged_template_is_not_reused() {
    let mut r = realm();
    run(&mut r, "globalThis.t = s => s; globalThis.seen = []");
    run(&mut r, "seen.push(t`a`)");
    run(&mut r, "seen.push(t`a`)");
    assert_eq!(run(&mut r, "seen[0] !== seen[1]"), "true");
}

/// The hypothesis of the reuse: a top-level code run twice acts as the same text compiled twice.
#[test]
fn a_top_level_code_run_twice_acts_as_a_fresh_compile() {
    let texts = [
        "var a = (typeof a) + 1; a",
        "let z = 1; z",
        "const c = 1; c",
        "let y = 1; var y2 = y; y2",
        "this === globalThis",
        "'use strict'; this === globalThis",
        "1; if (true) {}",
        "globalThis.r0 === undefined ? (globalThis.r0 = /a/g, 1) : (globalThis.r0 === /a/g)",
        "globalThis.o0 ? globalThis.o0 === ({}) : (globalThis.o0 = {}, 1)",
        "globalThis.a0 ? globalThis.a0 === [1] : (globalThis.a0 = [1], 1)",
        "x9 = (typeof x9 === 'number' ? x9 : 0) + 1",
        "var q; q = q === undefined ? 1 : q + 1",
        "for (let i = 0; i < 2; i++) {} typeof i",
        "try { undefinedName } catch (e) { e.constructor.name }",
        "({a: 1, b: 2}).b + `x${1}`",
        "class K {}",
        "function h() {} typeof h",
        "delete globalThis.x9",
    ];
    let modes = [ScriptMode { value: true, ..ScriptMode::default() }, ScriptMode { value: true, eval: true, scoped: false }];
    for mode in modes {
        let (mut once, mut fresh) = (realm(), realm());
        for src in texts {
            let ci = once.script_code(src, mode).unwrap();
            let a = [run_ci(&mut once, ci), run_ci(&mut once, ci)];
            let b = [0, 1].map(|_| {
                let ci = fresh.script_code(src, mode).unwrap();
                run_ci(&mut fresh, ci)
            });
            assert_eq!(a, b, "{src} {mode:?}");
        }
    }
}
