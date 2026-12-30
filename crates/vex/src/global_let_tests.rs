//! A global site keeps the address of a `let` or `const` of another script (`Realm::fill_global`). The other script is `host`: its functions
//! read and write names that the script declares.
use crate::script::load_with;

fn check(host: &str, source: &str, expected: &str) {
    // A name that a function of its script uses is declared before the first statement.
    let mut vm = load_with(host, &format!("{source}; (function () {{ return v }})")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    assert_eq!(vm.global_text("r"), expected);
}

const HOST: &str = "var r = ''; function rd() { return v } function wr(x) { v = x } function ty() { return typeof v } function safe(f, x) { try { return f(x) } catch (e) { return e.name } }";

#[test]
fn reads_and_writes_from_another_script_see_one_binding() {
    check(HOST, "let v = 0, s = 0; for (let i = 0; i < 50; i++) { v++; s += rd(); wr(v + 1); s += v } r = s + ',' + v + ',' + rd() + ty()", "5050,100,100number");
    check(HOST, "const v = { n: 1 }; r += [rd().n, rd().n, rd().n, safe(wr, 2), safe(wr, 2), safe(wr, 2), rd().n, ty()]", "1,1,1,TypeError,TypeError,TypeError,1,object");
    check(HOST, "class v { static n = 4 } r += [rd().n, rd().n, rd().n]; v = 5; r += rd()", "4,4,45");
}

#[test]
fn a_read_of_a_const_does_not_open_it_to_a_write_of_the_same_function() {
    let host = "var r = '', n = 0; function rw() { let a = v; try { v = 5; n++ } catch (e) { a += e.name } try { v += 1; n++ } catch (e) { a += 'x' } return a + v }";
    check(host, "const v = 1; for (var i = 0; i < 5; i++) r += rw() + ' '; r += n + v", &format!("{}1", "1TypeErrorx1 ".repeat(5)));
}

#[test]
fn the_dead_zone_makes_no_entry() {
    check(HOST, "for (var i = 0; i < 4; i++) r += safe(rd) + safe(wr, 1) + safe(ty) + ' '; let v = 7; r += [rd(), rd(), rd(), v]", &format!("{}7,7,7,7", "ReferenceErrorReferenceErrorReferenceError ".repeat(4)));
}

#[test]
fn a_global_property_and_its_changes_do_not_reach_the_binding() {
    check(&format!("{HOST} globalThis.v = 'old'; rd(); rd(); rd(); wr('old2'); wr('old2'); wr('old2');"),
        "let v = 1; r += [rd(), rd(), rd()]; wr(2); wr(3); r += [v, globalThis.v]; for (var i = 0; i < 100; i++) { globalThis['g' + i] = i; r += rd() == 3 ? '' : 'bad' } delete globalThis.v; r += rd(); globalThis.v = 9; r += rd()", "1,1,13,old233");
}

#[test]
fn a_binding_is_right_after_collections_that_move_cells() {
    let mut vm = load_with("var r = '', keep = []; function rd() { return v.n } function wr(x) { v = x } function turn(k) { for (var i = 0; i < 5; i++) { wr({ n: k + i }); r += rd() } }",
        "let v = { n: 0 }; (function () { for (var i = 0; i < COUNT; i++) { let c = { i: i }; if (i % 97 == 0) keep.push(function () { return c }) } })(); turn(1); function show() { return v.n }"
            .replace("COUNT", if cfg!(miri) { "500" } else { "20000" }).as_str()).expect("a script");
    vm.run_main(0).expect("the script runs");
    for _ in 0..3 {
        vm.realm.evac_min = Some(0);
        vm.realm.heap.pinning = true;
        vm.collect_idle();
        vm.realm.run_text("turn(2); r += show() + ' '").expect("it runs");
    }
    assert_eq!(vm.global_text("r"), format!("12345{}", "234566 ".repeat(3)));
}
