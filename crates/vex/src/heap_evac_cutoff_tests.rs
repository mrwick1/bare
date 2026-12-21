// Tests of the fill cutoff of `Heap::evacuate`: a block under `EVAC_CUTOFF` percent full moves, a fuller block stays.
use crate::heap::Trigger;
use crate::interp::Vm;
use crate::script::load;

/// The kept cells: few under Miri, which interprets every step.
const N: usize = if cfg!(miri) { 120 } else { 3000 };

/// Fill new blocks with `{ n }` cells and keep `keep` of each `of`. The first loop fills the blocks that the realm's own cells share.
fn vm_filled(keep: usize, of: usize) -> Vm {
    let src = format!(
        "var J = [], kept = [];
         for (var p = 0; p < 2000; p++) J.push({{ n: p }});
         J = [];
         for (var i = 0; i < {N}; i++) for (var j = 0; j < {of}; j++) (j < {keep} ? kept : J).push({{ n: i }});
         var before = kept.reduce(function (s, o) {{ return s + o.n; }}, 0);
         J = null;"
    );
    let mut vm = load(&src).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    vm
}

/// A collection between tasks with evacuation forced (no least gain). It gives the stats and whether the middle kept cell moved.
fn evacuate(vm: &mut Vm) -> (crate::heap::EvacStats, bool) {
    let at = |vm: &mut Vm| {
        vm.realm.run_text("var probe = kept[kept.length >> 1];").unwrap();
        let p = vm.global("probe").as_pointer().expect("a cell").1.as_ptr().addr();
        vm.realm.run_text("probe = undefined;").unwrap();
        p
    };
    let a = at(vm);
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    let st = vm.realm.last_evac;
    let moved = at(vm) != a;
    vm.realm.run_text("var after = kept.reduce(function (s, o) { return s + o.n; }, 0) === before;").unwrap();
    assert_eq!(vm.global_text("after"), "true");
    (st, moved)
}

#[test]
fn a_block_two_thirds_full_moves() {
    let mut vm = vm_filled(2, 3);
    let (st, moved) = evacuate(&mut vm);
    assert!(st.moved_blocks > 0 && moved, "{st:?}");
}

#[test]
// Under Miri the few cells do not fill a whole block, so its fill is not four fifths.
#[cfg_attr(miri, ignore)]
fn a_block_four_fifths_full_stays() {
    let mut vm = vm_filled(4, 5);
    let (st, moved) = evacuate(&mut vm);
    assert!(!moved, "{st:?}");
}

#[test]
// Under Miri the few cells do not fill a whole block, so its fill is not two thirds.
#[cfg_attr(miri, ignore)]
fn a_lower_cutoff_keeps_a_block_two_thirds_full() {
    let mut vm = vm_filled(2, 3);
    vm.realm.heap.evac_cut = 50;
    let (st, moved) = evacuate(&mut vm);
    assert!(!moved, "{st:?}");
}

#[test]
fn the_cutoff_reads_a_percent_from_1_to_100() {
    use crate::heap::evac_cut;
    assert_eq!(evac_cut(None), 75);
    assert_eq!(evac_cut(Some("50")), 50);
    assert_eq!(evac_cut(Some("0")), 75);
    assert_eq!(evac_cut(Some("101")), 75);
    assert_eq!(evac_cut(Some("x")), 75);
}
