use super::*;
use crate::interp::Vm;
use crate::script::load;
use bare_js_api::Engine;

/// A realm that ran `sources` as classic scripts.
fn page(sources: &[&str]) -> Vm {
    let mut vm = load("").unwrap();
    for s in sources {
        let code = vm.realm.script_code(s, ScriptMode::default()).unwrap();
        vm.realm.run_code(code, false).unwrap();
    }
    vm
}

fn long(source: &str) -> String {
    format!("{source}\n/*{}*/", "-".repeat(MIN_SOURCE))
}

fn stubs(vm: &Vm) -> usize {
    (0..vm.realm.prog.len()).filter(|&i| vm.realm.prog[i].is_stub()).count()
}

const CORPUS: &str = r#"
    var out = [];
    function outer(a, b = 2, ...rest) { let k = a + b; return function named(x) { return typeof named + (x + k + rest.length); }; }
    out.push(outer(1)(3), outer(1, 1, 7, 8)(0), outer.length, outer.name, String(outer(1)));
    var expr = function () { return arguments.length; }, arrow = (p, q) => p * q;
    out.push(expr(1, 2, 3), expr.name, arrow(6, 7), arrow.name, String(arrow));
    class A { #p = 4; static s = 'st'; static { A.t = A.s + '!'; } f = () => this.#p; get g() { return this.#p * 2; } m() { return 'Am'; } }
    class B extends A { constructor() { super(); this.z = super.m(); } m() { return super.m() + 'B'; } static get [Symbol.species]() { return A; } }
    var b = new B; out.push(b.f(), b.g, b.m(), b.z, A.t, String(A).length, B.name, B[Symbol.species] === A);
    function* gen(n) { for (let i = 0; i < n; i++) { const got = yield i; if (got) out.push('got' + got); } return 'end'; }
    var it = gen(3); out.push(it.next().value, it.next('v').value, it.next().value, it.next().value);
    async function later(v) { await null; out.push('later' + v); return v; } later(5);
    async function* ag() { yield 1; yield 2; } (async () => { for await (const v of ag()) out.push('ag' + v); })();
    function ev(s) { var local = 11; return eval(s); } out.push(ev('local + 1'), ev('(() => local)()'));
    function tag(s, ...v) { return s.raw.join('|') + v.join(); } function t() { return tag`a${1}\n${2}雪`; } out.push(t(), t());
    var data = { '雪': ['\uD800', { deep: [1, 2.5, null, true] }], x: 'long'.repeat(3) }; out.push(data['雪'][0].charCodeAt(0), JSON.stringify(data.雪[1]));
    function sw(v) { switch (v) { case 'a': return 1; case 'b': return 2; default: try { throw new TypeError(v); } catch ({ message }) { return message; } finally { out.push('fin'); } } }
    out.push(sw('a'), sw('b'), sw('c'));
    function where() { return new Error('e').stack.split('\n')[1].trim(); } out.push(where());
    function never(a, b, c) { function inside() { return 'inside'; } return inside(); } out.push(never.length, never.name);
    function strict() { 'use strict'; return this === undefined; } out.push(strict(), (function () { return this === globalThis; })());
    label: for (var i = 0; i < 3; i++) for (;;) { if (i == 1) break label; continue label; }
    out.push(i, [..."ab"].map(c => c + c).join(), /(\d+)-(?<n>x)/.exec('12-x').groups.n, 12345678901234567890n + 1n);
"#;

#[test]
fn a_kept_page_runs_as_a_fresh_one() {
    clear();
    let source = long(CORPUS);
    let text = |vm: &mut Vm| {
        Engine::drain_microtasks(&mut vm.realm).unwrap();
        vm.global_text("out")
    };
    let mut a = page(&[&source]);
    let want = text(&mut a);
    assert!(want.contains("later5") && want.contains("ag2"), "{want}");
    a.realm.raw_keep_codes();
    let waiting = stubs(&a);
    drop(a);
    for round in 1..=4 {
        let mut b = page(&[&source]);
        assert_eq!(counts().hits, round);
        assert_eq!(text(&mut b), want);
        assert_eq!(stubs(&b), if round == 1 { waiting } else { waiting - 1 }, "nothing that the first page ran is compiled again");
        // A function that no page ran before compiles at its first call.
        b.realm.run_text("var last = never();").unwrap();
        assert_eq!(b.global_text("last"), "inside");
        assert_eq!(CACHE.with_borrow(|c| c.kept.len()), 0, "the page took the code out");
        b.realm.raw_keep_codes();
        drop(b);
    }
}

fn kept() -> Vec<String> {
    let mut all: Vec<String> = CACHE.with_borrow(|c| c.kept.values().map(|u| u.source.lines().next().unwrap().to_string()).collect());
    all.sort();
    all
}

#[test]
fn a_page_keeps_its_own_texts_and_drops_what_it_did_not_use() {
    clear();
    let [a, b, c] = ["var a = 1;", "var b = 2;", "var c = 3;"].map(long);
    page(&[&a, &b, "var short = 1;"]).realm.raw_keep_codes();
    assert_eq!(kept(), ["var a = 1;", "var b = 2;"]);
    let next = page(&[&b, &c]);
    assert_eq!(kept(), ["var a = 1;"], "the page holds `b` now");
    next.realm.raw_keep_codes();
    assert_eq!(kept(), ["var b = 2;", "var c = 3;"]);
    let used = page(&[&c]);
    page_loaded();
    assert_eq!(kept(), ["var b = 2;"], "the page can add `b` after its load");
    used.realm.raw_keep_codes();
    page(&[&a]);
    page_loaded();
    assert!(kept().is_empty(), "a page with other scripts");
    page(&[&a, &b]).realm.raw_keep_codes();
    let mut rest = page(&[&b]);
    rest.realm.raw_evac_open();
    assert!(kept().is_empty(), "a page at rest gives back what it did not use");
}

#[test]
fn a_frame_with_the_same_text_compiles_it_and_gives_the_same_result() {
    clear();
    let source = long("function f() { return f.name + 1; } var out = f();");
    page(&[&source]).realm.raw_keep_codes();
    let mut pair = [page(&[&source]), page(&[&source])];
    assert_eq!(counts().hits, 1);
    for vm in &mut pair {
        assert_eq!(vm.global_text("out"), "f1");
    }
}

#[test]
fn the_kept_units_stay_under_the_cap() {
    clear();
    let big: Vec<String> = (0..5).map(|i| format!("var big{i} = 1;\n/*{}*/", "x".repeat(MAX_BYTES / 4))).collect();
    let small = long("var small = 1;");
    let mut all: Vec<&str> = big.iter().map(String::as_str).collect();
    all.push(&small);
    page(&all).realm.raw_keep_codes();
    assert_eq!(kept(), ["var big0 = 1;", "var big1 = 1;", "var big2 = 1;", "var small = 1;"]);
    assert!(CACHE.with_borrow(|c| c.kept.values().map(PortableUnit::bytes).sum::<usize>()) <= MAX_BYTES);
}

#[test]
fn a_kept_module_has_its_imports_and_its_compiled_functions() {
    clear();
    let dep = long("export let n = 1; export function up(by) { n += by; return n; } export default class D { v() { return 'D' + n; } }");
    let root = long("import D, { n, up as more } from './dep'; import * as ns from './dep'; more(4); globalThis.out = [n, new D().v(), Object.keys(ns).join(), import.meta.url !== undefined || 1].join('|');");
    for round in 0..3 {
        let mut vm = load("").unwrap();
        let r = &mut vm.realm;
        let [d, m] = [(&dep, "dep"), (&root, "root")].map(|(text, url)| Engine::module_parse(r, text, url).unwrap());
        let n = Engine::module_requests(r, m).len();
        Engine::module_set_requested(r, m, &vec![d; n]);
        Engine::module_link(r, m).unwrap();
        Engine::module_evaluate(r, m).unwrap();
        assert_eq!(vm.global_text("out"), "5|D5|default,n,up|true");
        assert_eq!(counts().hits, round * 2);
        vm.realm.raw_keep_codes();
    }
}

#[test]
fn a_function_that_first_runs_on_the_second_page_sees_its_scopes() {
    clear();
    let source = long(
        r#"var api = (function () {
            let top = 'top', n = 0;
            const later = function self(a, b, c = 3) { return n++ < 1 ? self(a, b) : [typeof self, top, a, b, c, mid()()].join(); };
            function mid() { let inner = 'inner'; return () => inner + top; }
            class K { constructor(v) { this.v = v; } get w() { return this.v + top; } static make() { return new K('k').w; } }
            async function wait(x) { await 0; globalThis.waited = top + x; }
            function* steps() { yield top; yield* [1, 2]; }
            return { later, K, wait, steps, arrow: (p) => p + top };
        })();"#,
    );
    let calls = "var out = [api.later.length, api.later.name, String(api.later).length, api.later(1, 2), api.K.make(), api.K.name, String(api.K).length,
        [...api.steps()].join(), api.arrow('p'), api.arrow.length, String(api.arrow), api.wait('w') instanceof Promise].join('|');";
    let run = |vm: &mut Vm| {
        vm.realm.run_text(calls).unwrap();
        Engine::drain_microtasks(&mut vm.realm).unwrap();
        vm.global_text("out") + &vm.global_text("waited")
    };
    let want = run(&mut page(&[&source]));
    assert!(want.contains("function,top,1,2,3,innertop") && want.ends_with("topw"), "{want}");
    clear();
    page(&[&source]).realm.raw_keep_codes();
    let mut next = page(&[&source]);
    assert_eq!((counts().hits, run(&mut next)), (1, want));
}
