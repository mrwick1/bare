//! Tests of the lookup of export names (`resolve_export`, `compile_module.rs`): the results of the edge cases, and the growth of the work.
use super::tests::{out, run};

/// A module with `n` exports `e0 .. e{n-1}` and the code that reads the first, a middle and the last through an import.
fn big(n: usize) -> String {
    (0..n).map(|i| format!("export const e{i} = {i};")).collect()
}

fn err(files: &[(&str, &str)]) -> String {
    run(files).err().expect("an error")
}

#[test]
fn a_big_module_resolves_every_name() {
    for n in [1usize, 7, 8, 9, 10, 100, 1000] {
        let src = big(n);
        let imp = format!("import {{e0, e{} as mid, e{} as last}} from './b.js'; import * as ns from './b.js'; out.push(e0, mid, last, Object.keys(ns).length, ns.e{});", n / 2, n - 1, n - 1);
        let o = out(&[("a.js", &imp), ("b.js", &src)]);
        assert_eq!(o, format!("[0,{},{},{},{}]", n / 2, n - 1, n, n - 1), "n = {n}");
    }
}

#[test]
fn a_missing_name_gives_the_first_bad_name() {
    for n in [3usize, 50] {
        let src = big(n);
        let a = format!("import {{e1, nope, nope2}} from './b.js';");
        let e = err(&[("a.js", &a), ("b.js", &src)]);
        assert_eq!(e, "SyntaxError: The requested module './b.js' does not provide an export named 'nope'", "n = {n}");
        let a = format!("import {{e{}, zz}} from './b.js';", n - 1);
        let e = err(&[("a.js", &a), ("b.js", &src)]);
        assert_eq!(e, "SyntaxError: The requested module './b.js' does not provide an export named 'zz'", "n = {n}");
    }
    let e = err(&[("a.js", "export {x, nope} from './b.js';"), ("b.js", "export let x = 1;")]);
    assert_eq!(e, "SyntaxError: The requested module './b.js' does not provide an export named 'nope'");
}

#[test]
fn ambiguous_star_exports_in_big_modules() {
    let (c, d) = (big(20), "export const e5 = 'd5'; export const only_d = 1;".to_string());
    let b = "export * from './c.js'; export * from './d.js'; export const own = 1;".to_string();
    let e = err(&[("a.js", "import {e5} from './b.js';"), ("b.js", &b), ("c.js", &c), ("d.js", &d)]);
    assert_eq!(e, "SyntaxError: The requested module './b.js' contains conflicting star exports for the name 'e5'");
    // A name that only one side has is not ambiguous, and an own export hides the star ones.
    let o = out(&[("a.js", "import {e4, only_d, own} from './b.js'; import * as ns from './b.js'; out.push(e4, only_d, own, 'e5' in ns, Object.keys(ns).length);"), ("b.js", &b), ("c.js", &c), ("d.js", &d)]);
    assert_eq!(o, "[4,1,1,false,21]");
    let b2 = "export * from './c.js'; export * from './d.js'; export const e5 = 'own';";
    let o = out(&[("a.js", "import {e5} from './b.js'; out.push(e5);"), ("b.js", b2), ("c.js", &c), ("d.js", &d)]);
    assert_eq!(o, "[own]");
}

#[test]
fn the_same_binding_through_two_stars_is_not_ambiguous() {
    let o = out(&[
        ("a.js", "import {x} from './b.js'; out.push(x);"),
        ("b.js", "export * from './c.js'; export * from './d.js';"),
        ("c.js", "export * from './e.js';"),
        ("d.js", "export * from './e.js';"),
        ("e.js", "export let x = 'ex';"),
    ]);
    assert_eq!(o, "[ex]");
}

#[test]
fn a_cycle_of_star_exports() {
    let o = out(&[
        ("a.js", "import {x, y, z} from './b.js'; import * as ns from './b.js'; out.push(x, y, z, Object.keys(ns).join('|'));"),
        ("b.js", "export * from './c.js'; export const z = 'z';"),
        ("c.js", "export * from './b.js'; export const x = 'x'; export const y = 'y';"),
    ]);
    assert_eq!(o, "[x,y,z,x|y|z]");
    let e = err(&[("a.js", "import {nope} from './b.js';"), ("b.js", "export * from './c.js';"), ("c.js", "export * from './b.js';")]);
    assert_eq!(e, "SyntaxError: The requested module './b.js' does not provide an export named 'nope'");
}

#[test]
fn one_binding_with_two_export_names() {
    let o = out(&[
        ("a.js", "import {b, c} from './m.js'; import * as ns from './m.js'; out.push(b, c); inc(); out.push(b, c, ns.b, ns.c, Object.keys(ns).join('|')); import {inc} from './m.js';"),
        ("m.js", "let a = 1; export function inc() { a++ } export { a as b, a as c };"),
    ]);
    assert_eq!(o, "[1,1,2,2,2,2,b|c|inc]");
}

#[test]
fn a_string_export_name() {
    let o = out(&[
        ("a.js", "import {'a-b' as ab, 'x y' as xy} from './m.js'; import * as ns from './m.js'; out.push(ab, xy, ns['a-b'], Object.keys(ns).join('|'));"),
        ("m.js", "let x = 1; let y = 2; export { x as 'a-b', y as 'x y' };"),
    ]);
    assert_eq!(o, "[1,2,1,a-b|x y]");
    let e = err(&[("a.js", "import {'a-c' as q} from './m.js';"), ("m.js", "let x = 1; export { x as 'a-b' };")]);
    assert_eq!(e, "SyntaxError: The requested module './m.js' does not provide an export named 'a-c'");
}

#[test]
fn an_indirect_export_of_a_namespace() {
    let o = out(&[
        ("a.js", "import {N, M} from './b.js'; import * as ns from './b.js'; out.push(N.q, M.q, N === M, ns.N === N, Object.keys(ns).join('|'));"),
        ("b.js", "export * as N from './c.js'; import * as K from './c.js'; export { K as M };"),
        ("c.js", "export const q = 'cq';"),
    ]);
    assert_eq!(o, "[cq,cq,true,true,M|N]");
}

#[test]
fn default_is_not_exported_through_a_star() {
    let e = err(&[("a.js", "import d from './b.js';"), ("b.js", "export * from './c.js';"), ("c.js", "export default 1; export const x = 1;")]);
    assert_eq!(e, "SyntaxError: The requested module './b.js' does not provide an export named 'default'");
    let o = out(&[
        ("a.js", "import d, {x} from './b.js'; import * as ns from './b.js'; out.push(d, x, Object.keys(ns).join('|'));"),
        ("b.js", "export * from './c.js'; export default 'bd';"),
        ("c.js", "export default 'cd'; export const x = 1;"),
    ]);
    assert_eq!(o, "[bd,1,default|x]");
}

#[test]
fn an_exported_let_in_its_dead_zone() {
    let a = format!("import './b.js'; {}export let late = 1;", big(30));
    let e = err(&[("a.js", &a), ("b.js", "import * as ns from './a.js'; ns.late;")]);
    assert!(e.starts_with("ReferenceError"), "{e}");
    let e = err(&[("a.js", &a), ("b.js", "import {late} from './a.js'; late;")]);
    assert!(e.starts_with("ReferenceError"), "{e}");
    let a = format!("{}import {{x}} from './b.js'; export var late = 1; out.push(x);", big(30));
    let o = out(&[("a.js", &a), ("b.js", "import {late} from './a.js'; export const x = [typeof late];")]);
    assert_eq!(o, "[[undefined]]");
}

#[test]
fn the_namespace_keys_are_in_code_unit_order() {
    // `global_text` shows the private use character as an escape.
    let o = out(&[
        ("a.js", "import * as ns from './b.js'; out.push(Object.keys(ns).join('|'));"),
        ("b.js", "export const b = 1, B = 2, a10 = 3, a2 = 4, _u = 5; const u1 = 6, u2 = 7, u3 = 8; export { u1 as '\\u{10000}', u2 as '\\u{e000}', u3 as 'é' }; export default 9; export * from './c.js';"),
        ("c.js", "export const Z = 1, z = 2, a2 = 'hidden';"),
    ]);
    assert_eq!(o, "[B|Z|_u|a10|a2|b|default|z|é|\u{10000}|\\u{e000}]");
}

/// Each of `n` imported names is one search: the comparisons grow with `n log n`, not with `n * n`. Only a big module is searched.
#[test]
fn the_work_grows_with_the_number_of_names_not_its_square() {
    let probes = |n: usize| {
        let src = big(n);
        let names: String = (0..n).map(|i| format!("e{i},")).collect();
        let imp = format!("import {{{names}}} from './b.js'; out.push(e0 + e{});", n - 1);
        let mut vm = crate::script::load("globalThis.out = [];").unwrap();
        vm.run_main(0).unwrap();
        super::PROBES.with(|p| p.set(0));
        super::tests::run_in(&mut vm, &[("a.js", &imp), ("b.js", &src)], "a.js").unwrap();
        assert_eq!(vm.global_text("out"), format!("[{}]", n - 1));
        super::PROBES.with(|p| p.get())
    };
    let (a, b) = (probes(1000), probes(4000));
    // Two searches per name (the check and the bind), each of about log2(n) steps: 4 times the names is about 4.8 times the steps.
    assert!(a > 0 && b < a * 6, "1000 names {a} steps, 4000 names {b} steps");
}
