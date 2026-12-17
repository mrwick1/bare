// The in-place cold spill (`Heap::spill_cold_dest`): after a segregated idle evacuation, a block that did not move (a pinned block, a
// full block) goes to the spill file when no watched page of it was touched in the window. It keeps its address, so a host copy of a
// pointer into it still works: the first read brings the block back. Miri has no fault handler, so these tests do not run under it.
use super::*;
use crate::api::RawOwn;
use crate::interp::Vm;
use crate::script::load;
use crate::value::Value;
use bare_js_api::Engine;
use bare_os::cold::State;

const N: usize = 3000;

fn sized(src: &str) -> String {
    src.replace("NN", &N.to_string()).replace("LAST", &(N - 1).to_string())
}

/// `pers` holds thin cells between junk (its blocks are sparse); `dense` fills whole blocks with live cells.
const SCRIPT: &str = r#"
var J = [];
function junk(i) { J.push({ n: i }, { i: i }, { key: i }, { a: i, b: 2 }, [i, i, i], 'x' + i + 'y', { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 }); }
for (var p = 0; p < 2000; p++) junk(p);
var pers = [], dense = [], warm = [];
for (var i = 0; i < NN; i++) { pers.push({ p: i, q: 'pers' + i }); junk(i); }
for (var i = 0; i < NN * 4; i++) dense.push({ d: i });
for (var i = 0; i < 64; i++) warm.push({ w: i });
J = null;
function sum(a) { var s = 0; for (var i = 0; i < a.length; i++) s += a[i].d; return s; }
"#;

fn run(vm: &mut Vm, src: &str) {
    let src = &sized(src);
    vm.realm.run_text(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn value(vm: &mut Vm, e: &str) -> Value {
    run(vm, &format!("var probe = {e};"));
    let v = vm.global("probe");
    run(vm, "probe = undefined;");
    v
}

fn addr(v: Value) -> usize {
    v.as_pointer().expect("a cell").1.as_ptr().addr()
}

fn field(vm: &mut Vm, o: Value, name: &str) -> Value {
    let k = value(vm, &format!("'{name}'"));
    match vm.realm.raw_own(o, k).unwrap() {
        Some(RawOwn::Data { value, .. }) => value,
        _ => panic!("no data property {name}"),
    }
}

fn state_of(a: usize) -> Option<State> {
    bare_os::cold::state(NonNull::new((a & !(BLOCK - 1)) as *mut u8).unwrap())
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_pinned_untouched_block_spills_in_place_and_a_raw_read_brings_it_back() {
    let mut vm = load(&sized(SCRIPT)).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    // The test drives the spill itself.
    vm.realm.cold_seg = false;
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    // A persistent slot holds a thin cell: the host keeps a copy of its address, so its block is pinned and cannot move.
    let p = value(&mut vm, "pers[LAST]");
    let pl = vm.realm.raw_local(&p);
    let slot = vm.realm.persist(pl);
    let d = value(&mut vm, "dense[NN * 2]");
    let (pa, da) = (addr(p), addr(d));
    // The window: only `warm` runs.
    vm.realm.heap.evac_seg = true;
    assert!(vm.realm.heap.watch_begin(), "this target has a fault handler");
    run(&mut vm, "var w = 0; for (var i = 0; i < warm.length; i++) w += warm[i].w;");
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    assert!(vm.realm.heap.enable_cold());
    let sp = vm.realm.heap.spill_cold_dest(&vm.realm.shapes);
    assert!(sp.dense > 0 && sp.kept > 0 && sp.in_place_bytes > 0, "{sp:?}");
    // The pinned cell and the dense cell did not move, and their blocks are in the file.
    let p2 = vm.realm.raw_persistent(slot);
    assert_eq!(addr(p2), pa, "a pinned cell stays in place");
    assert_eq!(state_of(pa), Some(State::Cold), "the pinned block went to the file in place");
    assert_eq!(state_of(da), Some(State::Cold), "the dense block went to the file in place");
    let (spilled, _) = vm.realm.heap.cold_fault_backs();
    assert_eq!(spilled, sp.blocks + sp.dense + sp.kept);
    // A collection with the blocks out reads none of them.
    vm.collect_idle();
    assert_eq!((state_of(pa), state_of(da)), (Some(State::Cold), Some(State::Cold)), "the collection read a cold block");
    // A raw read through the host's copy of the pointer faults the block back at the same address, with the same bytes.
    // SAFETY: `pa` is a live cell; its first word is its header.
    let header = unsafe { std::ptr::read_volatile(pa as *const u64) };
    assert_ne!(header, 0);
    assert_eq!(state_of(pa), Some(State::Hot), "the read brought the block back");
    assert_eq!(field(&mut vm, p2, "p"), Value::int(N as i32 - 1));
    run(&mut vm, "var q = pers[LAST].q;");
    assert_eq!(vm.global_text("q"), format!("pers{}", N - 1));
    // The dense cells come back through script.
    run(&mut vm, "var s = sum(dense);");
    let n = 4 * N;
    assert_eq!(vm.global("s"), Value::int((n * (n - 1) / 2) as i32));
    assert_eq!(state_of(da), Some(State::Hot));
    // The next collection takes the blocks back and counts the fault-backs.
    vm.collect_idle();
    let (_, backs) = vm.realm.heap.cold_fault_backs();
    assert!(backs >= 2, "{backs}");
    run(&mut vm, "var s2 = sum(dense) + pers[LAST].p;");
    assert_eq!(vm.global("s2"), Value::int((n * (n - 1) / 2 + N - 1) as i32));
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_block_touched_in_the_window_stays_in_ram() {
    let mut vm = load(&sized(SCRIPT)).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    // The test drives the spill itself.
    vm.realm.cold_seg = false;
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    let d = addr(value(&mut vm, "dense[NN * 2]"));
    vm.realm.heap.evac_seg = true;
    assert!(vm.realm.heap.watch_begin());
    // The window reads every dense cell.
    run(&mut vm, "var s = sum(dense);");
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    assert!(vm.realm.heap.enable_cold());
    vm.realm.heap.spill_cold_dest(&vm.realm.shapes);
    assert_ne!(state_of(d), Some(State::Cold), "a hot block stays in RAM");
}
