//! The top-level `let`, `const` and `class` names of a script are one binding for all scripts of the realm, also while the script runs.
use crate::script::load_with;

const HOST: &str = "var r = ''; function rd() { return v } function wr(x) { v = x } function ty() { return typeof v } function safe(f, x) { try { return f(x) } catch (e) { return e.name } }";

fn check(source: &str, expected: &str) {
    let mut vm = load_with(HOST, source).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn a_function_of_an_earlier_script_sees_the_binding_while_the_script_runs() {
    check("const v = { a: 1 }; r += rd().a + ty() + safe(wr, 2) + v.a", "1objectTypeError1");
    check("let v = 0; r += rd(); wr(5); r += v; v++; r += rd(); for (let i = 0; i < 3; i++) { v += i; wr(v * 2) } r += ',' + v", "056,56");
    check("class v { static n = 4 } r += rd().n; v = 5; r += rd()", "45");
    check("let [v, w = 3] = [1]; r += rd() + w", "4");
    check("let v; r += rd() + ty()", "undefinedundefined");
}

#[test]
fn the_binding_is_in_its_dead_zone_before_the_declaration() {
    check("r += [safe(rd), safe(wr, 1), safe(ty)]; let v = 7; r += rd()", "ReferenceError,ReferenceError,ReferenceError7");
    check("try { v } catch (e) { r += e.name } const v = 1; r += rd()", "ReferenceError1");
    check("{ let v = 9; r += v + safe(rd) } let v = 7; { let v = 8; r += v + rd() }", "9ReferenceError15");
}

#[test]
fn a_binding_lives_after_a_throw() {
    let mut vm = load_with(HOST, "let v = 1; wr(2); let w = 5; throw 1").expect("a script");
    assert!(vm.run_main(0).is_err());
    vm.realm.run_text("r += rd() + ',' + w").expect("it runs");
    assert_eq!(vm.global_text("r"), "2,5");
}

#[test]
fn a_name_that_exists_already_stops_the_script_before_it_declares_any() {
    let mut vm = load_with(HOST, "let v = 1").expect("a script");
    vm.run_main(0).expect("the script runs");
    assert!(vm.realm.run_text("let u = 1, v = 2; r = 'ran'").is_err());
    vm.realm.run_text("r += typeof u + rd()").expect("it runs");
    assert_eq!(vm.global_text("r"), "undefined1");
}
