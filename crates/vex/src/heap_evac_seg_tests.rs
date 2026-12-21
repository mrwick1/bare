// Tests of the segregated idle evacuation (`Heap::watch_begin`, `Heap::evacuate` with `Heap::evac_seg`): the cells on pages that a
// hotness window saw touched go to hot blocks, the others to cold blocks. The window protects pages and handles the fault, so these
// tests do not run under Miri (it has no fault handler: `watch_begin` is false there).
use super::*;
use crate::interp::Vm;
use crate::script::load;

const N: usize = 3000;

fn sized(src: &str) -> String {
    src.replace("NN", &N.to_string())
}

const SETUP: &str = r#"
var J = [];
function junk(i) { J.push({ n: i }, { i: i }, { key: i }, { a: i, b: 2 }, [i, i, i], 'x' + i + 'y', { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 }); }
for (var p = 0; p < 2000; p++) junk(p);
var list = [];
for (var i = 0; i < NN; i++) { list.push({ n: i }); junk(i); }
function sum(from, to) { var s = 0; for (var i = from; i < to; i++) s += list[i].n; return s; }
J = null;
"#;

fn vm_with(src: &str) -> Vm {
    let mut vm = load(&sized(&format!("{SETUP}\n{src}"))).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    // The tests read the cold blocks of the evacuation: the idle collection does not spill them.
    vm.realm.cold_seg = false;
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    vm
}

fn run(vm: &mut Vm, src: &str) {
    let src = &sized(src);
    vm.realm.run_text(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn addr(vm: &mut Vm, e: &str) -> usize {
    run(vm, &format!("var probe = {e};"));
    let p = vm.global("probe").as_pointer().expect("a cell").1;
    run(vm, "probe = undefined;");
    p.as_ptr().addr()
}

/// The idle collection that moves cells, with every cell below the least gain allowed to move.
fn evacuate(vm: &mut Vm) -> EvacStats {
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    vm.realm.last_evac
}

fn block_of(a: usize) -> usize {
    a & !(BLOCK - 1)
}

#[test]
#[cfg_attr(miri, ignore)]
fn cells_that_the_window_did_not_see_go_to_cold_blocks() {
    let mut vm = vm_with("");
    vm.realm.heap.evac_seg = true;
    assert!(vm.realm.heap.watch_begin(), "this target has a fault handler");
    let faults = bare_os::cold::watch_faults();
    // Only the first quarter of the list runs in the window.
    run(&mut vm, "var warm = sum(0, NN / 4);");
    assert!(bare_os::cold::watch_faults() > faults, "the window saw the touches");
    let st = evacuate(&mut vm);
    assert!(vm.realm.heap.watch_age().is_none(), "the collection ended the window");
    assert!(st.moved_cells > 0 && st.hot_bytes > 0 && st.cold_bytes > 0 && st.cold_blocks > 0, "{st:?}");
    assert!(st.cold_bytes + st.hot_bytes == st.moved_bytes, "every moved byte is in a stream: {st:?}");
    let cold: Vec<usize> = vm.realm.heap.cold_dest.iter().map(|&(b, _)| b.as_ptr().addr()).collect();
    assert_eq!(cold.len(), st.cold_blocks);
    let hot = (0..N / 4).step_by(5).map(|i| block_of(addr(&mut vm, &format!("list[{i}]")))).collect::<Vec<_>>();
    assert!(hot.iter().all(|b| !cold.contains(b)), "no hot object is in a cold block");
    let quiet = (N / 2..N).step_by(5).map(|i| block_of(addr(&mut vm, &format!("list[{i}]")))).collect::<Vec<_>>();
    let in_cold = quiet.iter().filter(|b| cold.contains(b)).count();
    assert!(in_cold * 2 > quiet.len(), "most untouched objects are in cold blocks: {in_cold} of {}", quiet.len());
    run(&mut vm, "var all = sum(0, NN);");
    assert_eq!(vm.global_text("all"), (N * (N - 1) / 2).to_string());
}

#[test]
#[cfg_attr(miri, ignore)]
fn without_a_window_nothing_is_separated_and_the_cutoff_is_normal() {
    let mut vm = vm_with("");
    vm.realm.heap.evac_seg = true;
    let st = evacuate(&mut vm);
    assert!(st.moved_cells > 0, "{st:?}");
    assert_eq!((st.hot_bytes, st.cold_bytes, st.cold_blocks), (0, 0, 0), "{st:?}");
    assert!(vm.realm.heap.cold_dest.is_empty());
    run(&mut vm, "var all = sum(0, NN);");
    assert_eq!(vm.global_text("all"), (N * (N - 1) / 2).to_string());
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_fuller_block_with_a_cold_cell_moves_only_in_a_segregated_evacuation() {
    // Four of five objects live: the blocks of their class are about 80% full, over the normal cutoff (75%) and under `SEG_CUTOFF`.
    let src = "var a = [], b = []; for (var i = 0; i < NN; i++) { a.push({ u: i }); b.push({ u: i }); a.push({ u: i }); b.push({ u: i }); ({ u: i }); }";
    let (mut plain, mut seg) = (vm_with(src), vm_with(src));
    let p = evacuate(&mut plain);
    seg.realm.heap.evac_seg = true;
    assert!(seg.realm.heap.watch_begin());
    run(&mut seg, "var warm = 0; for (var i = 0; i < NN / 2; i++) warm += a[i].u + b[i].u;");
    let s = evacuate(&mut seg);
    assert_eq!(p.cold_bytes, 0);
    assert!(s.cold_bytes > 0, "{s:?}");
    assert!(s.moved_cells > p.moved_cells, "the fuller blocks moved too: {} against {}", s.moved_cells, p.moved_cells);
    run(&mut seg, "var r = 0; for (var i = 0; i < 2 * NN; i++) r += a[i].u - b[i].u; var ok = r === 0 && a[2 * NN - 1].u === NN - 1;");
    assert_eq!(seg.global_text("ok"), "true");
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_collection_that_does_not_move_cells_throws_the_window_away() {
    let mut vm = vm_with("");
    vm.realm.heap.evac_seg = true;
    assert!(vm.realm.heap.watch_begin());
    run(&mut vm, "var warm = sum(0, NN / 4);");
    // An ordinary collection: it marks every cell, so what the window saw says nothing.
    vm.collect_idle();
    assert!(vm.realm.heap.watch_age().is_none());
    let st = evacuate(&mut vm);
    assert_eq!((st.cold_bytes, st.cold_blocks), (0, 0), "{st:?}");
    // The pages of the blocks are all readable and writable again.
    run(&mut vm, "var all = sum(0, NN);");
    assert_eq!(vm.global_text("all"), (N * (N - 1) / 2).to_string());
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_block_that_the_window_released_or_unmapped_leaves_the_table() {
    let mut vm = vm_with("");
    assert!(vm.realm.heap.watch_begin());
    // The lazy sweep of the next allocations pools and unmaps blocks while the window is open.
    run(&mut vm, "var big = []; for (var i = 0; i < NN; i++) big.push({ k: i, s: 'v' + i }); big = null;");
    vm.realm.heap.watch_end(false);
    let table_empty = vm.realm.heap.swept.iter().chain(&vm.realm.heap.unswept).flatten().all(|b| unsafe { b.as_ref().ev } & EV_WATCH == 0);
    assert!(table_empty, "no block keeps the watch flag");
    run(&mut vm, "var all = sum(0, NN);");
    assert_eq!(vm.global_text("all"), (N * (N - 1) / 2).to_string());
}
