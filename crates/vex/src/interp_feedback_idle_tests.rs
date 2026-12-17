// Tests of the feedback drop at the idle collection (`Vm::drop_feedback`, `Realm::drop_feedback`): the vectors and the table go, the
// code that runs again rebuilds its vector, and a template object stays the same object.
use crate::script::{self, run};
use bare_js_api::enter;


fn text(r: &mut crate::interp_rt::Realm, name: &str) -> String {
    enter(r, |s| {
        let g = s.global();
        let v = s.get_str(g, name).unwrap();
        s.as_str(v).map(|t| t.to_string_lossy()).unwrap_or_default()
    })
}

fn made(r: &crate::interp_rt::Realm) -> usize {
    r.pool.iter().flat_map(|m| m.fbs.iter()).filter(|f| f.is_some()).count()
}

#[test]
fn a_vm_drops_its_feedback_and_runs_again() {
    let mut vm = run("function a(x) { return x + 1; } var r = String(a(a(1)));").unwrap();
    assert!(vm.fbs.iter().flatten().count() >= 2 && vm.fbs.capacity() > 0);
    assert!(vm.drop_feedback());
    assert_eq!((vm.fbs.len(), vm.fbs.capacity()), (0, 0), "the table is gone");
    vm.run_main(0).unwrap();
    assert_eq!(vm.global_text("r"), "3");
    assert!(vm.fbs.iter().flatten().count() >= 2, "the vectors are made again");
}

#[test]
fn the_host_machines_drop_their_feedback_and_rebuild_it() {
    let mut r = script::load("").unwrap().realm;
    r.run_text("var n = 0; function f(x) { return x + 1; } for (var i = 0; i < 20; i++) n = f(n); var o = { a: 1, b: 2 }; var s = String(n + o.a);").unwrap();
    assert!(made(&r) >= 2);
    assert!(r.drop_feedback());
    assert_eq!(made(&r), 0);
    assert!(r.pool.iter().all(|m| m.fbs.capacity() == 0), "the tables gave their memory back");
    r.run_text("n = f(n); var o2 = { a: 5 }; var s2 = String(n + o.b + o2.a);").unwrap();
    assert_eq!(text(&mut r, "s"), "21");
    assert_eq!(text(&mut r, "s2"), "28");
    assert!(made(&r) >= 2, "the code that ran again has its vector");
}

#[test]
fn a_template_object_stays_the_same_object() {
    let mut r = script::load("").unwrap().realm;
    r.run_text("function tag(s) { return s; } function g() { return tag`a${1}b`; } var first = g();").unwrap();
    assert!(r.drop_feedback());
    r.run_text("var same = String(g() === first);").unwrap();
    assert_eq!(text(&mut r, "same"), "true");
}

#[test]
fn a_collection_after_the_drop_keeps_the_values_that_the_code_needs() {
    let mut r = script::load("").unwrap().realm;
    r.run_text("var make = function () { return { k: 'name', v: [1, 2, 3] }; }; var m = make(); var t1 = m.k + m.v.length;").unwrap();
    assert!(r.drop_feedback());
    r.raw_collect(&[]);
    r.run_text("var t2 = make().k + make().v.length;").unwrap();
    assert_eq!((text(&mut r, "t1"), text(&mut r, "t2")), ("name3".into(), "name3".into()));
}
