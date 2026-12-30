// Tests of the reads that no site record can answer: the `length` of arrays and strings (`Realm::fast_len`), and the table of the
// realm for the sites with too many shapes (`Realm::mega`). Each case runs normally and under constant collection.
use super::*;
use crate::heap::Trigger;

fn text(src: &str, gc: bool) -> String {
    let mut vm = load(src).unwrap_or_else(|e| panic!("{e}\n--- source:\n{src}"));
    if gc {
        let k = if cfg!(miri) { 4 << 10 } else { 1 << 10 };
        vm.realm.heap.set_trigger(Trigger { min: k, slack: k });
    }
    if let Err(e) = vm.run_main(0) {
        panic!("uncaught {e:?}\n--- source:\n{src}");
    }
    vm.global_text("r")
}

fn check(src: &str, want: &str) {
    assert_eq!(text(src, false), want, "{src}");
    assert_eq!(text(src, true), want, "under collection: {src}");
}

/// Objects of ten shapes, and `rd`, whose site has seen them all (so its state is `MEGA`).
const MANY: &str = "class A { m() { return 1; } get g() { return this.k; } } class B extends A {} \
    var os = 'abcdefghij'.split('').map((k, i) => { var o = new B(); o[k] = 0; o.k = i; return o; }); \
    var r = ''; function rd(o) { return o.k; } function rm(o) { return o.m; } function rg(o) { return o.g; } \
    function all(f) { var t = 0; for (var n = 0; n < 4; n++) for (var o of os) { var v = f(o); t += typeof v === 'function' ? v() : v === undefined ? 1000 : v; } return t; } ";

#[test]
fn a_length_read_takes_the_slow_path_only_once() {
    for init in ["[1, 2, 3]", "'abc'"] {
        let before = crate::interp_rt::SLOW_GETS.with(|n| n.get());
        check(&format!("var a = {init}; function f() {{ var t = 0; for (var i = 0; i < 500; i++) t += a.length; return t; }} var r = f();"), "1500");
        let slow = crate::interp_rt::SLOW_GETS.with(|n| n.get()) - before;
        assert!(slow < 100, "{slow} slow reads of `length` for {init}");
    }
}

#[test]
fn a_length_site_reads_every_kind_of_receiver() {
    check(
        "function n(x) { return x.length; } var r = ''; \
         function args() { arguments.length = 7; return arguments; } \
         var ps = [[1, 2], 'four', {length: 9}, function (a, b, c) {}, new String('xy'), args(1), new Uint8Array(5), {}, 5, \
             new Proxy([1], {get: () => 'p'}), Object.create([1, 2, 3])]; \
         for (var k = 0; k < 3; k++) { r = ''; for (var p of ps) r += n(p) + ' '; } ps[0].length = 1; r += n(ps[0]); \
         try { n(null); } catch (e) { r += ' ' + e.constructor.name; }",
        "2 4 9 3 2 7 5 undefined undefined p 3 1 TypeError",
    );
}

#[test]
fn the_table_answers_own_and_prototype_reads() {
    check(&format!("{MANY} r = all(rd) + ' ' + all(rm) + ' ' + all(rg);"), "180 40 180");
}

#[test]
fn the_table_sees_a_change_of_an_object_or_a_prototype() {
    check(&format!("{MANY} all(rd); os[3].k = 100; r = '' + all(rd);"), "568");
    check(&format!("{MANY} all(rd); delete os[3].k; r = '' + all(rd);"), "4168");
    check(&format!("{MANY} all(rm); A.prototype.m = () => 2; r = '' + all(rm);"), "80");
    check(&format!("{MANY} all(rm); B.prototype.m = () => 3; r = '' + all(rm);"), "120");
    check(&format!("{MANY} all(rm); delete A.prototype.m; r = '' + all(rm);"), "40000");
    check(&format!("{MANY} all(rm); Object.setPrototypeOf(B.prototype, {{m: () => 4}}); r = '' + all(rm);"), "160");
    check(&format!("{MANY} all(rd); Object.defineProperty(os[3], 'k', {{get() {{ return 50; }}}}); r = '' + all(rd);"), "368");
    check(&format!("{MANY} function z(o) {{ return o.zz; }} all(z); Object.prototype.zz = 1; r = '' + all(z);"), "40");
}

#[test]
fn a_function_whose_own_properties_are_not_made_yet_reads_right() {
    check(
        &format!("{MANY} function nm(o) {{ return o.name; }} all(nm); r = ''; for (var i = 0; i < 3; i++) {{ function q() {{}} r += nm(q) + nm(class W {{}}) + nm(Math.max) + ' '; }}"),
        "qWmax qWmax qWmax ",
    );
}
