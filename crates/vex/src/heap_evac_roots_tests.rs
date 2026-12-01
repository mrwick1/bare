// Tests of evacuation v2: roots by address, atoms in blocks of their own, and inline caches that survive a move.
use crate::api::RawOwn;
use crate::heap::{NPIN, PIN_ATOM, Trigger};
use crate::interp::Vm;
use crate::script::load;
use crate::value::Value;
use bare_js_api::Engine;

/// The kept cells of each test: few under Miri, which interprets every step.
const N: usize = if cfg!(miri) { 120 } else { 3000 };

fn sized(src: &str) -> String {
    src.replace("NN", &N.to_string()).replace("LAST", &(N - 1).to_string())
}

/// `junk` makes garbage between the kept cells, so that they fill their blocks thinly. The first loop fills the blocks that the realm's
/// own cells share.
const SETUP: &str = r#"
var J = [];
function junk(i) { J.push({ n: i }, { i: i }, { key: i }, { a: i, b: 2 }, [i, i, i], 'x' + i + 'y', { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 }); }
for (var p = 0; p < 2000; p++) junk(p);
"#;

fn vm_with(src: &str) -> Vm {
    let mut vm = load(&sized(&format!("{SETUP}\n{src}\nJ = null;"))).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    vm
}

/// A host collection with evacuation forced (no least gain).
fn evacuate(vm: &mut Vm) -> crate::heap::EvacStats {
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    vm.realm.last_evac
}

fn run(vm: &mut Vm, src: &str) {
    let src = &sized(src);
    vm.realm.run_text(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

/// The value of expression `e`; the probe that holds it is cleared.
fn value(vm: &mut Vm, e: &str) -> Value {
    run(vm, &format!("var probe = {e};"));
    let v = vm.global("probe");
    run(vm, "probe = undefined;");
    v
}

fn addr(v: Value) -> usize {
    v.as_pointer().expect("a cell").1.as_ptr().addr()
}

/// The own data property `name` of object `o`.
fn field(vm: &mut Vm, o: Value, name: &str) -> Value {
    let k = value(vm, &format!("'{name}'"));
    match vm.realm.raw_own(o, k).unwrap() {
        Some(RawOwn::Data { value, .. }) => value,
        _ => panic!("no data property {name}"),
    }
}

#[test]
fn roots_by_address_find_their_moved_cells_and_host_copies_stay_pinned() {
    let mut vm = vm_with(
        "var held = [], pers = [], owned = [], reasons = []; \
         for (var i = 0; i < NN; i++) { held.push({ h: i }); junk(i); } \
         for (var p = 0; p < 2000; p++) junk(p); \
         for (var i = 0; i < NN; i++) { pers.push({ p: i }); owned.push({ o: i }); junk(i); } \
         for (var i = 0; i < 64; i++) { var r = { v: i }; reasons.push(r); Promise.reject(r); junk(i); }",
    );
    // A handle on the API stack holds the first cell of `held`; a persistent slot and a host owner hold the last cells of the others.
    // The filler between the loops keeps the pinned cells out of the blocks of `held`. The arrays let go of the first two.
    let h = value(&mut vm, "held[0]");
    let local = vm.realm.raw_local(&h);
    let p = value(&mut vm, "pers[LAST]");
    let pl = vm.realm.raw_local(&p);
    let slot = vm.realm.persist(pl);
    let o = value(&mut vm, "owned[LAST]");
    let ol = vm.realm.raw_local(&o);
    vm.realm.set_host_owner(ol, 7).unwrap();
    run(&mut vm, "held = null; pers = null;");
    // The rejected promises are only in the realm's list of unhandled rejections.
    let st = evacuate(&mut vm);
    assert!(st.moved_cells > 0, "{st:?}");
    let h2 = vm.realm.raw(local);
    assert_ne!(addr(h2), addr(h), "the handle's cell moved, and the handle names the copy");
    assert_eq!(field(&mut vm, h2, "h"), Value::int(0));
    // The host keeps copies of persistent values and of owners (`crates/bare`): they stay in place.
    let p2 = vm.realm.raw_persistent(slot);
    assert_eq!(addr(p2), addr(p), "a persistent value is pinned");
    assert_eq!(field(&mut vm, p2, "p"), Value::int(N as i32 - 1));
    assert_eq!(addr(value(&mut vm, "owned[LAST]")), addr(o), "an owner is pinned");
    assert!(vm.realm.api.hs.owners.contains_key(&o.as_pointer().unwrap().1));
    let rej = vm.realm.take_rejections();
    assert_eq!(rej.unhandled.len(), 64);
    let reasons = (0..64).map(|i| value(&mut vm, &format!("reasons[{i}]"))).collect::<Vec<_>>();
    for (i, (p, r)) in rej.unhandled.iter().zip(&reasons).enumerate() {
        let (state, reason) = vm.realm.promise_status(*p).expect("a promise");
        assert_eq!((state, reason), (2, *r), "rejection {i}");
        assert_eq!(field(&mut vm, reason, "v"), Value::int(i as i32));
    }
}

#[test]
fn atoms_stay_in_their_own_blocks_while_ordinary_cells_move() {
    // Each name is made at run time, so each is a new atom of the realm, made between ordinary cells that are kept.
    let mut vm = vm_with("var objs = [], names = []; for (var i = 0; i < NN; i++) { var k = 'name' + i; var o = {}; o[k] = i; objs.push(o); names.push(k); junk(i); }");
    let atom = value(&mut vm, "Object.keys(objs[LAST])[0]");
    assert!(crate::string::Str::from_cell(atom.as_pointer().unwrap().1).is_atom());
    let obj = value(&mut vm, "objs[LAST]");
    let st = evacuate(&mut vm);
    assert!(st.moved_cells > 0, "{st:?}");
    assert_eq!(st.pin_src[PIN_ATOM as usize], 0, "no ordinary sparse block holds an atom: {:?}", &st.pin_src[..NPIN]);
    assert_ne!(addr(value(&mut vm, "objs[LAST]")), addr(obj), "the object moved");
    assert_eq!(addr(value(&mut vm, "Object.keys(objs[LAST])[0]")), addr(atom), "the atom stayed");
    run(&mut vm, "var bad = 0; for (var i = 0; i < NN; i++) if (objs[i]['name' + i] !== i || Object.keys(objs[i])[0] !== names[i]) bad++;");
    assert_eq!(vm.global("bad"), Value::int(0));
}

#[test]
fn inline_caches_still_hit_after_a_move() {
    let mut vm = vm_with(
        "var objs = []; for (var i = 0; i < NN; i++) { objs.push({ a: i, b: 1 }); junk(i); } \
         function sum() { var t = 0; for (var i = 0; i < objs.length; i++) t += objs[i].a + objs[i].b; return t; } sum(); sum();",
    );
    let slow = || crate::interp_rt::SLOW_GETS.with(|n| n.get());
    let misses = |vm: &mut Vm| {
        let before = slow();
        run(vm, "var t = sum();");
        assert_eq!(vm.global("t"), Value::int((N * (N - 1) / 2 + N) as i32));
        slow() - before
    };
    // Warm runs without a move give the reads that never hit (the `length` of the array).
    misses(&mut vm);
    let warm = misses(&mut vm);
    let obj = value(&mut vm, "objs[LAST]");
    let st = evacuate(&mut vm);
    assert!(st.moved_cells > 0, "{st:?}");
    assert_ne!(addr(value(&mut vm, "objs[LAST]")), addr(obj), "the objects moved");
    // The 2 * N reads of `a` and `b` hit the caches that the warm runs filled: a cleared cache would miss again at each site.
    assert_eq!(misses(&mut vm), warm, "reads that missed their cache after the move");
}

#[test]
fn a_host_collection_moves_cells_only_when_idle_and_quiet() {
    let mut vm = vm_with("var list = []; for (var i = 0; i < NN; i++) { list.push({ n: i }); junk(i); }");
    vm.realm.evac_min = Some(0);
    run(&mut vm, "var n = list.length;");
    vm.realm.raw_evac_open();
    vm.realm.raw_collect(&[]);
    assert_eq!(vm.realm.last_evac.moved_cells, 0, "script ran right before: no move");
    vm.realm.evac_quiet = std::time::Duration::ZERO;
    vm.realm.raw_collect(&[]);
    assert_eq!(vm.realm.last_evac.moved_cells, 0, "not the idle collection: no move");
    vm.realm.raw_evac_open();
    vm.realm.raw_collect(&[]);
    assert!(vm.realm.last_evac.moved_cells > 0, "{:?}", vm.realm.last_evac);
    run(&mut vm, "var bad = 0; for (var i = 0; i < NN; i++) if (list[i].n !== i) bad++;");
    assert_eq!(vm.global("bad"), Value::int(0));
}
