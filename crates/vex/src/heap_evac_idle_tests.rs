// Tests of the idle gate of evacuation (`Realm::evac_idle`): what counts as a script run.
use crate::script::load;
use bare_js_api::Engine;

#[test]
fn an_empty_microtask_checkpoint_is_no_script_run() {
    let mut vm = load("var n = 0;").unwrap_or_else(|e| panic!("{e}"));
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.realm.evac_min = Some(0);
    // The host runs a checkpoint after each task, also when no job waits: the idle time goes on.
    vm.realm.api.ran = None;
    vm.realm.drain_microtasks().unwrap();
    assert!(vm.realm.api.ran.is_none(), "an empty checkpoint reset the idle time");
    // A checkpoint that runs a job is a script run.
    vm.realm.run_text("Promise.resolve().then(function () { n++; });").unwrap();
    vm.realm.api.ran = None;
    assert_eq!(vm.realm.drain_microtasks().unwrap(), 1);
    assert!(vm.realm.api.ran.is_some(), "a job ran");
}
