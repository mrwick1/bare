// The value-string cache across collections that move cells. Debug builds poison every emptied block, so a cell that the cache
// handed out after it moved would read poison and change the text.
use crate::interp::Vm;
use crate::script::run;

/// A moving collection between tasks: every block with a live cell under the cutoff moves.
fn moving_collect(vm: &mut Vm) {
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
}

#[test]
fn parsed_values_keep_their_text_across_moving_collections() {
    let long = "\u{e9}".repeat(5000);
    let mut vm = run(&format!("var kept = [], LONG = '{long}';")).unwrap();
    for round in 0..40 {
        vm.realm.run_text(&format!(r#"kept.push(JSON.parse('["same", "x{round}", "' + LONG + '", "same"]'));"#)).unwrap();
        if round % 3 == 0 {
            vm.realm.run_text("kept.splice(0, 1, null);").unwrap();
        }
        moving_collect(&mut vm);
    }
    vm.realm.run_text(
        "var ok = kept.every(function (a, i) { return a === null || (a[0] === 'same' && a[1] === 'x' + i && a[2] === LONG && a[3] === 'same'); });",
    ).unwrap();
    assert_eq!(vm.global_text("ok"), "true");
}

#[test]
fn the_switch_reads_0_as_off() {
    use crate::bi_string::value_strs_on;
    assert!(value_strs_on(None));
    assert!(value_strs_on(Some("1")));
    assert!(!value_strs_on(Some("0")));
}
