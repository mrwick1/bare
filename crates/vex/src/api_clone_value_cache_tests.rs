// Clone reads through the value-string cache across moving collections, with one-byte, two-byte, surrogate and 8,192-unit text.
use super::*;
use bare_js_api::clone::{CloneHost, CloneLimits, CloneOpts, Refused};
use bare_js_api::{Engine, Error, Local, Scope, task};
use std::any::Any;

const LIMITS: CloneLimits = CloneLimits { bytes: 1 << 20, depth: 16, nodes: 64, names: ["bytes", "depth", "nodes"] };

struct Fixture;

impl CloneHost<Realm> for Fixture {
    fn is_host_object(&self, _: &crate::value::Value) -> bool { false }
    fn can_transfer(&self, _: &crate::value::Value) -> bool { false }
    fn transfer_out(&mut self, _: &crate::value::Value) -> Box<dyn Any + Send> { unreachable!() }
    fn transfer_in<'s>(&mut self, _: &mut Scope<'s, Realm>, _: Vec<Box<dyn Any + Send>>) -> Result<Vec<Local<'s>>, Error<'s>> { unreachable!() }
    fn data_clone_error<'s>(&mut self, s: &mut Scope<'s, Realm>, why: Refused) -> Error<'s> {
        s.type_error(&format!("DataCloneError: {why:?}"))
    }
}

const VALUE: &str = r#"["same", "\u00e9t\u00e9", "\ud83d\ude00 x", "\ud800", "y".repeat(8192), "z".repeat(8193)]"#;

#[test]
fn cloned_values_keep_their_text_across_moving_collections() {
    let mut vm = crate::script::run("var kept = [];").unwrap();
    for round in 0..20 {
        task(&mut vm.realm, |s| {
            let v = s.run_script(VALUE).unwrap();
            let opts = CloneOpts { limits: LIMITS, transfer: &[] };
            let mut record = s.engine().clone_out(v, &opts, &mut Fixture).unwrap();
            for _ in 0..3 {
                let cp = s.engine().clone_in(&mut record, &mut Fixture).unwrap().value;
                let g = s.global();
                s.set_str(g, "cp", cp).unwrap();
                s.run_script("kept.push(cp);").unwrap();
            }
        }).unwrap();
        // Drop some copies, so their blocks get sparse and the next collection moves the rest.
        if round % 3 == 0 {
            vm.realm.run_text("kept.fill(null, kept.length - 3);").unwrap();
        }
        vm.realm.evac_min = Some(0);
        vm.realm.heap.pinning = true;
        vm.collect_idle();
    }
    vm.realm.run_text(&format!(
        "var want = JSON.stringify({VALUE}), ok = kept.length === 60 && kept.every(function (a) {{ return a === null || JSON.stringify(a) === want; }});"
    )).unwrap();
    assert_eq!(vm.global_text("ok"), "true");
}
