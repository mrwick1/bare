// Tests of `Heap::evacuate` through a realm: the cells of sparse blocks move, and every script result stays the same.
use crate::heap::{POISON, Trigger};
use crate::interp::Vm;
use crate::script::load;

/// The kept cells of each test: few under Miri, which interprets every step.
const N: usize = if cfg!(miri) { 120 } else { 3000 };

/// `src` with the counts of the tests scaled to [`N`]: `NN` is N, `HALF` is N / 2, `LAST` is N - 1.
fn sized(src: &str) -> String {
    src.replace("NN", &N.to_string()).replace("HALF", &(N / 2).to_string()).replace("LAST", &(N - 1).to_string())
}

/// `J` holds garbage that the tests make between the cells they keep, so that the kept cells fill their blocks thinly. It dies before
/// the first collection. The first loop fills the blocks that the realm's own cells share, so the kept cells start new blocks.
const SETUP: &str = r#"
var J = [];
function junk(i) { J.push({ n: i }, { i: i }, { key: i }, { a: i, b: 2 }, [i, i, i], 'x' + i + 'y', { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 }); }
for (var p = 0; p < 2000; p++) junk(p);
"#;

const GRAPH: &str = r#"
class Base { constructor(n) { this.n = n; } twice() { return this.n * 2; } }
class Kid extends Base { constructor(n) { super(n); this.tag = 'kid' + n; } }
var protoObj = { hello: function () { return 'hi ' + this.who; } };
var nodes = [], m = new Map(), s = new Set(), wm = new WeakMap(), keys = [], wkeys = [], fns = [];
// A live prototype pins its block, so the kept cells start new blocks after the prototypes.
for (var p = 0; p < 2000; p++) junk(p);
// Each part is made four times and one is kept, so the kept cells fill a quarter of their blocks.
function make(i) {
  var a = { id: i, self: null, kid: new Kid(i), arr: [i, i + 1, { deep: i }], rope: ('abcdefghijklmnopqrstuvwxyz0123456789' + i) + ('-tail-of-the-rope-' + i) };
  a.self = a;
  var b = Object.create(protoObj); b.who = 'n' + i; b.back = a; a.next = b;
  var f = (function (x, node) { var hidden = { x: x }; return function () { return hidden.x + node.id; }; })(i * 3, a);
  return [a, { key: i }, f];
}
for (var i = 0; i < NN; i++) {
  var it = make(i); make(i); make(i); make(i);
  nodes.push(it[0]);
  keys.push(it[1]);
  m.set(it[1], i);
  s.add(it[1]);
  fns.push(it[2]);
}
it = null; // A root pins the block of its cell, and the last array shares a block with the last key.
// A weak table pins its keys (their hash is their address), so they get blocks of their own.
for (var p = 0; p < 2000; p++) junk(p);
for (var i = 0; i < NN; i++) { wkeys.push({ wkey: i }); wm.set(wkeys[i], { weakval: i }); }
function check() {
  var out = 0, txt = '';
  for (var i = 0; i < nodes.length; i += 1) {
    var a = nodes[i];
    if (a.self !== a || a.next.back !== a || a.kid.twice() !== 2 * i || a.kid.tag !== 'kid' + i) return 'node ' + i;
    if (!(a.kid instanceof Base) || Object.getPrototypeOf(a.next) !== protoObj || a.next.hello() !== 'hi n' + i) return 'proto ' + i;
    if (a.arr[2].deep !== i || a.rope !== 'abcdefghijklmnopqrstuvwxyz0123456789' + i + '-tail-of-the-rope-' + i) return 'arr ' + i;
    if (m.get(keys[i]) !== i || !s.has(keys[i]) || wm.get(wkeys[i]).weakval !== i) return 'coll ' + i;
    if (fns[i]() !== i * 3 + i) return 'closure ' + i;
    out += a.id;
  }
  if (m.get({ key: 1 }) !== undefined || s.has({}) || m.size !== NN || s.size !== NN) return 'miss';
  var n = 0;
  m.forEach(function (v, k) { if (k.key !== v) n++; });
  for (var k of s) if (m.get(k) !== k.key) n++;
  return n === 0 ? 'ok ' + out : 'iter ' + n;
}
var before = check();
"#;

/// Load `src` after the setup, run it, and collect once with no evacuation (the setup's garbage dies).
fn vm_with(src: &str) -> Vm {
    let mut vm = load(&sized(&format!("{SETUP}\n{src}\nJ = null;"))).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    vm
}

/// A collection that the host runs between tasks, with evacuation forced (no least gain).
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

/// The address of the cell of the value of expression `e`.
fn addr(vm: &mut Vm, e: &str) -> usize {
    run(vm, &format!("var probe = {e};"));
    let p = vm.global("probe").as_pointer().expect("a cell").1;
    run(vm, "probe = undefined;");
    p.as_ptr().addr()
}

#[test]
fn a_graph_survives_an_evacuation_with_the_same_results() {
    let mut vm = vm_with(GRAPH);
    let before = vm.global_text("before");
    assert!(before.starts_with("ok "), "{before}");
    let watched = ["nodes[LAST]", "nodes[LAST].next", "nodes[LAST].arr", "keys[LAST]", "fns[LAST]", "nodes[LAST].rope"].map(|e| addr(&mut vm, e));
    let st = evacuate(&mut vm);
    let now = ["nodes[LAST]", "nodes[LAST].next", "nodes[LAST].arr", "keys[LAST]", "fns[LAST]", "nodes[LAST].rope"].map(|e| addr(&mut vm, e));
    assert!(watched.iter().zip(&now).all(|(a, b)| a != b), "each watched cell moved: {watched:x?} {now:x?}");
    assert!(st.moved_blocks > 0 && st.moved_cells > 0, "{st:?}");
    assert!(st.freed_bytes > st.moved_bytes, "{st:?}");
    run(&mut vm, "var after = check();");
    assert_eq!(vm.global_text("after"), before);
    // A second evacuation finds the moved cells dense, and the graph still works after the script changes it.
    run(&mut vm, "for (var i = 0; i < NN; i += 2) { m.delete(keys[i]); s.delete(keys[i]); } var k2 = keys.filter(function (k, i) { return i % 2; });");
    evacuate(&mut vm);
    run(&mut vm, "var r2 = k2.every(function (k) { return m.get(k) === k.key && s.has(k); }) + ',' + m.size + ',' + s.size + ',' + m.has(keys[0]);");
    assert_eq!(vm.global_text("r2"), sized("true,HALF,HALF,false"));
}

#[test]
fn identity_and_map_lookups_find_the_moved_keys() {
    let mut vm = vm_with(
        "var ks = [], again = [], m = new Map(), s = new Set(); for (var i = 0; i < NN; i++) { var k = { i: i }; ks.push(k); again.push(k); m.set(k, 'v' + i); s.add(k); junk(i); } \
         var sym = Symbol('s'); m.set(sym, 'sym'); m.set('str', 'text'); m.set(10n ** 30n, 'big');",
    );
    let before = vm.realm.heap.marked_bytes();
    let key = addr(&mut vm, "ks[LAST]");
    let st = evacuate(&mut vm);
    assert!(st.moved_cells > 0, "{st:?}");
    assert_ne!(addr(&mut vm, "ks[LAST]"), key, "the key moved, so its hash changed");
    assert_eq!(vm.realm.heap.marked_bytes(), before, "the live bytes do not change");
    run(
        &mut vm,
        "var bad = 0; for (var i = 0; i < NN; i++) { if (ks[i] !== again[i] || m.get(ks[i]) !== 'v' + i || !s.has(again[i])) bad++; } \
         var r = bad + ',' + m.get(sym) + ',' + m.get('str') + ',' + m.get(10n ** 30n) + ',' + m.has({ i: 0 });",
    );
    assert_eq!(vm.global_text("r"), "0,sym,text,big,false");
    // New keys after the move hash by their own address and do not collide with the moved ones.
    run(&mut vm, "for (var i = 0; i < NN; i++) m.set({ j: i }, i); var r3 = m.size + ',' + ks.every(function (k, i) { return m.get(k) === 'v' + i; });");
    assert_eq!(vm.global_text("r3"), format!("{},true", 2 * N + 3));
}

#[test]
fn a_root_stays_in_place_and_a_missed_pointer_reads_poison() {
    let mut vm = vm_with("var rooted = { r: 1 }; var list = []; for (var i = 0; i < NN; i++) { list.push({ n: i }); junk(i); }");
    assert!(vm.realm.heap.poison, "tests build with debug assertions: poison mode is on");
    let global = vm.realm.global.cell();
    // A Rust copy of a cell that only the heap names: nothing fixes it, as a place that the audit missed.
    run(&mut vm, "var first = list[LAST];");
    let stale = vm.global("first").as_pointer().expect("an object").1;
    run(&mut vm, "first = undefined;");
    let st = evacuate(&mut vm);
    assert!(st.moved_cells > 0, "{st:?}");
    assert_eq!(vm.realm.global.cell(), global, "the global object is a root: pinned");
    // SAFETY: the old cell is in a quarantined block that stays mapped until the next evacuation.
    let byte = unsafe { stale.as_ptr().add(8).read() };
    assert_eq!(byte, POISON, "the old cell is poisoned");
    run(&mut vm, "var r = list[0].n + list[NN - 1].n + rooted.r;");
    assert_eq!(vm.global_text("r"), N.to_string());
}

#[test]
fn nothing_moves_below_the_least_gain_or_when_evacuation_is_off() {
    let mut vm = vm_with("var list = []; for (var i = 0; i < NN; i++) { list.push({ n: i }); junk(i); }");
    vm.realm.evac_min = Some(1 << 40);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    let st = vm.realm.last_evac;
    assert!(st.sparse > 0 && st.moved_blocks == 0, "{st:?}");
    // `raw_collect` pins only when evacuation is on.
    vm.realm.evac_min = None;
    vm.realm.raw_collect(&[]);
    assert!(!vm.realm.heap.pinning);
}
