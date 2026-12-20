use super::*;
use crate::script;
use bare_js_api::Engine;

fn check(src: &str, expected: &str) {
    let mut vm = script::run(src).unwrap();
    assert_eq!(vm.global_text("result"), expected);
}

#[test]
fn a_lazy_closure_keeps_shadowed_slots_after_return() {
    check(
        "function make(x) {
            let z=1, a=2, y=3, b=4, c=5, d=6, e=7, f=8, π=9;
            { let x=10; return () => x+z+a+y+b+c+d+e+f+π; }
        }
        var read = make(100); var result = read();",
        "55",
    );
}

#[test]
fn captured_lexicals_keep_tdz_and_const_checks() {
    check(
        "function test() {
            let read = () => x;
            let error;
            try { read(); } catch (e) { error = e.name; }
            const x = 42;
            try { (() => { x = 1; })(); } catch (e) { return error + ':' + e.name + ':' + read(); }
        }
        var result = test();",
        "ReferenceError:TypeError:42",
    );
}

#[test]
fn eval_and_with_follow_the_outer_chain() {
    check("function make(x) { return () => eval('x + 1'); } var result = make(41)();", "42");
    check(
        "function make(x, o) { with (o) { return () => x; } }
        var o = { x: 7 }, read = make(9, o), first = read(); delete o.x;
        var result = first + ':' + read();",
        "7:9",
    );
}

#[test]
fn module_closures_read_live_aliased_bindings() {
    let mut vm = script::load("").unwrap();
    let r = &mut vm.realm;
    let dep = r.module_parse("let x = 1; export {x as value}; export function inc() { x++; }", "dep").unwrap();
    let main = r.module_parse(
        "import {value as y, inc} from 'dep'; const read = () => y; inc(); globalThis.result = read();", "main",
    ).unwrap();
    r.module_set_requested(dep, &[]);
    r.module_set_requested(main, &[dep]);
    r.module_link(main).unwrap();
    r.module_evaluate(main).unwrap();
    assert_eq!(vm.global_text("result"), "2");
}

#[test]
fn sorting_keeps_the_marker_and_the_last_binding() {
    let names = ["%scope:with", "#a", "π", "b", "z", "d", "e", "f", "a", "π"];
    let vars = names.into_iter().enumerate().map(|(i, name)| LevelVar {
        name: name.into(), slot: i as u32, tdz: false, konst: false, callee: false, env: None,
    }).collect();
    let level = Level::new(None, vars);
    assert_eq!(level.marker, Some(0));
    assert_eq!(level.find("π").unwrap().slot, 9);
    assert_eq!(level.find("#a").unwrap().slot, 1);
    assert!(level.find("").is_none());
    assert!(level.find("missing").is_none());
    assert!(level.find("日本").is_none());
}
