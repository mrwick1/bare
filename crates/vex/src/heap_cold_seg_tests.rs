// Stress test of the ordered cold spill (`Heap::spill_cold_dest`): a hotness window, the segregated idle evacuation, then the pure-cold
// blocks go to the spill file; reading a cold object brings its block back at the same address. Miri has no fault handler, so these
// tests do not run under it.
use super::*;
use crate::interp::Vm;
use crate::script::load;
use bare_os::cold::State;

const N: usize = 3000;

fn sized(src: &str) -> String {
    src.replace("NN", &N.to_string())
}

/// Mixed cells: objects with a cycle, a class instance, an array, a rope string, a closure and a `Map` entry whose key is the object
/// (the hash of the key is its address). `junk` fills the blocks between them, so that the kept cells fill their blocks thinly.
const SCRIPT: &str = r#"
var J = [];
function junk(i) { J.push({ n: i }, { i: i }, { key: i }, { a: i, b: 2 }, [i, i, i], 'x' + i + 'y', { a: 1, b: 2, c: 3, d: 4, e: 5, f: 6 }); }
for (var p = 0; p < 2000; p++) junk(p);
class Base { constructor(n) { this.n = n; } twice() { return this.n * 2; } }
class Kid extends Base { constructor(n) { super(n); this.tag = 'kid' + n; } }
var nodes = [], fns = [], m = new Map();
function make(i) {
  var a = { id: i, self: null, kid: new Kid(i), arr: [i, i + 1, { deep: i }], rope: ('abcdefghijklmnopqrstuvwxyz0123456789' + i) + ('-tail-of-the-rope-' + i) };
  a.self = a;
  var f = (function (x, node) { var hidden = { x: x }; return function () { return hidden.x + node.id; }; })(i * 3, a);
  return [a, f];
}
for (var i = 0; i < NN; i++) {
  var it = make(i); make(i); make(i); make(i);
  nodes.push(it[0]); fns.push(it[1]); m.set(it[0], i);
}
it = null;
J = null;
function check(from, to) {
  var out = 0;
  for (var i = from; i < to; i++) {
    var a = nodes[i];
    if (a.self !== a || a.kid.twice() !== 2 * i || a.kid.tag !== 'kid' + i || !(a.kid instanceof Base)) return 'node ' + i;
    if (a.arr[2].deep !== i || a.rope !== 'abcdefghijklmnopqrstuvwxyz0123456789' + i + '-tail-of-the-rope-' + i) return 'arr ' + i;
    if (m.get(a) !== i || fns[i]() !== i * 3 + i) return 'link ' + i;
    out += a.id;
  }
  return 'ok ' + out;
}
"#;

fn vm_with() -> Vm {
    let mut vm = load(&sized(SCRIPT)).unwrap_or_else(|e| panic!("{e}"));
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    vm.run_main(0).unwrap_or_else(|e| panic!("uncaught {e:?}"));
    vm.collect_idle();
    vm
}

fn run(vm: &mut Vm, src: &str) {
    let src = &sized(src);
    vm.realm.run_text(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

/// The cell of the value of `e`. A pointer in a global is not a read of the cell.
fn cell(vm: &mut Vm, e: &str) -> usize {
    run(vm, &format!("var probe = {e};"));
    let p = vm.global("probe").as_pointer().expect("a cell").1;
    run(vm, "probe = undefined;");
    p.as_ptr().addr()
}

fn evacuate(vm: &mut Vm) -> EvacStats {
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    vm.realm.last_evac
}

fn sum(a: usize, b: usize) -> String {
    format!("ok {}", (a..b).sum::<usize>())
}

#[test]
#[cfg_attr(miri, ignore)]
fn pure_cold_blocks_go_to_the_file_and_come_back_with_the_same_values_and_identity() {
    let mut vm = vm_with();
    // The test drives the spill itself.
    vm.realm.cold_seg = false;
    run(&mut vm, "var before = check(0, NN);");
    assert_eq!(vm.global_text("before"), sum(0, N));
    // The window: only the first quarter runs.
    vm.realm.heap.evac_seg = true;
    assert!(vm.realm.heap.watch_begin(), "this target has a fault handler");
    run(&mut vm, "var warm = check(0, NN / 4);");
    assert_eq!(vm.global_text("warm"), sum(0, N / 4));
    let st = evacuate(&mut vm);
    assert!(st.cold_blocks > 0 && st.cold_bytes > 0 && st.hot_bytes > 0, "{st:?}");
    // The spill comes after the evacuation, and only the cold blocks go.
    let cold: Vec<NonNull<u8>> = vm.realm.heap.cold_dest.iter().map(|&(b, _)| b.cast()).collect();
    assert!(vm.realm.heap.enable_cold());
    let sp = vm.realm.heap.spill_cold_dest(&vm.realm.shapes);
    assert!(sp.blocks > 0 && sp.bytes > 0, "{sp:?}");
    assert_eq!(sp.blocks + sp.refused + sp.armed, cold.len(), "{sp:?}");
    let gone: Vec<NonNull<u8>> = cold.iter().copied().filter(|&b| bare_os::cold::state(b) == Some(State::Cold)).collect();
    assert_eq!(gone.len(), sp.blocks);
    assert_eq!(vm.realm.heap.cold_stats().cold, gone.len());
    // The cells that the hot script ran are in no spilled block.
    for i in (0..N / 4).step_by(11) {
        let b = cell(&mut vm, &format!("nodes[{i}]")) & !(BLOCK - 1);
        assert!(!gone.iter().any(|g| g.as_ptr().addr() == b), "a hot object is in a spilled block");
    }
    // A cold object keeps its address through the fall to the file and back. Naming a cell reads no byte of it.
    let (i, j) = (N - 1, N / 2 + 7);
    let (a_i, a_j) = (cell(&mut vm, &format!("nodes[{i}]")), cell(&mut vm, &format!("nodes[{j}]")));
    assert!(gone.iter().any(|g| g.as_ptr().addr() == a_i & !(BLOCK - 1)), "an untouched object is in a spilled block");
    // A collection with the blocks out: the marker uses their summaries, and no block comes back.
    vm.collect_idle();
    assert_eq!(gone.iter().filter(|&&b| bare_os::cold::state(b) == Some(State::Cold)).count(), gone.len(), "the collection read a cold block");
    run(&mut vm, "var warm2 = check(0, NN / 4);");
    assert_eq!(vm.global_text("warm2"), sum(0, N / 4));
    // Read the cold half: its blocks come back, and every value and every identity is the same.
    run(&mut vm, "var cold = check(NN / 2, NN);");
    assert_eq!(vm.global_text("cold"), sum(N / 2, N));
    let back = gone.iter().filter(|&&b| bare_os::cold::state(b) == Some(State::Hot)).count();
    assert!(back > 0, "a read of a cold object read its block back");
    assert_eq!((cell(&mut vm, &format!("nodes[{i}]")), cell(&mut vm, &format!("nodes[{j}]"))), (a_i, a_j), "the objects did not move");
    // The next collection takes the blocks back into its lists and counts the fault-backs.
    vm.collect_idle();
    let (spilled, backs) = vm.realm.heap.cold_fault_backs();
    assert_eq!(spilled, sp.blocks + sp.dense + sp.kept);
    assert!(backs > 0 && backs <= spilled, "{backs} of {spilled}");
    run(&mut vm, "var after = check(0, NN);");
    assert_eq!(vm.global_text("after"), sum(0, N));
    // A second idle collection on the thawed heap works.
    let st = evacuate(&mut vm);
    run(&mut vm, "var last = check(0, NN);");
    assert_eq!(vm.global_text("last"), sum(0, N), "{st:?}");
}

#[test]
#[cfg_attr(miri, ignore)]
fn the_collections_of_a_heap_with_no_spill_policy_spill_nothing() {
    // The switch is off by default and is read once for the process: the test runs in a child process with no `BARE_COLD_SEG`.
    if std::env::var_os("BARE_COLD_SEG_OFF_CHILD").is_none() {
        let exe = std::env::current_exe().expect("the test binary");
        let out = std::process::Command::new(exe)
            .args(["--exact", "heap::cold_seg_tests::the_collections_of_a_heap_with_no_spill_policy_spill_nothing", "--nocapture", "--test-threads=1"])
            .env("BARE_COLD_SEG_OFF_CHILD", "1")
            .env_remove("BARE_COLD_SEG")
            .output()
            .expect("the child runs");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("1 passed"), "{text}{}", String::from_utf8_lossy(&out.stderr));
        return;
    }
    let mut vm = vm_with();
    vm.realm.heap.evac_seg = true;
    assert!(vm.realm.heap.watch_begin());
    run(&mut vm, "var warm = check(0, NN / 4);");
    let st = evacuate(&mut vm);
    assert!(st.cold_blocks > 0, "{st:?}");
    // `Realm::collect` spills only when `BARE_COLD_SEG=1` (and a heap that `enable_cold` armed): neither here.
    assert_eq!(vm.realm.heap.cold_stats(), ColdStats::default());
    assert_eq!(vm.realm.heap.cold_fault_backs(), (0, 0));
    assert!(!vm.realm.heap.cold_on());
    // With no cold policy, the spill finds nothing to do and keeps the blocks in RAM.
    let sp = vm.realm.heap.spill_cold_dest(&vm.realm.shapes);
    assert_eq!(sp, Spill::default());
    run(&mut vm, "var all = check(0, NN);");
    assert_eq!(vm.global_text("all"), sum(0, N));
}

/// The idle collection of a realm with `BARE_COLD_SEG=1`: the window, the evacuation and the spill, as the host runs them. The switch
/// is read once for the process, so the parent test runs this one in a child process with the switch set and reads its log line.
#[test]
#[cfg_attr(miri, ignore)]
fn the_idle_collection_with_cold_seg_spills_and_logs() {
    if std::env::var_os("BARE_COLD_SEG_CHILD").is_none() {
        let exe = std::env::current_exe().expect("the test binary");
        let out = std::process::Command::new(exe)
            .args(["--exact", "heap::cold_seg_tests::the_idle_collection_with_cold_seg_spills_and_logs", "--nocapture", "--test-threads=1"])
            .env("BARE_COLD_SEG_CHILD", "1")
            .env("BARE_COLD_SEG", "1")
            .env("BARE_COLD_LOG", "1")
            .env("BARE_EVAC_WINDOW_MS", "1")
            .output()
            .expect("the child runs");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        let line = err.lines().find(|l| l.starts_with("coldseg: ")).unwrap_or_else(|| panic!("no coldseg line in: {err}"));
        let field = |k: &str| line.split_whitespace().find_map(|w| w.strip_prefix(k)).unwrap_or_else(|| panic!("{k} in {line}")).to_string();
        assert!(field("spilled_blocks=").parse::<usize>().unwrap() > 0, "{line}");
        assert!(field("cold_mib=").parse::<f64>().unwrap() > 0.0 && field("hot_mib=").parse::<f64>().unwrap() > 0.0, "{line}");
        for k in ["heap=", "cold_blocks=", "spilled_mib=", "refused=", "spilled_total=", "fault_backs="] {
            field(k);
        }
        return;
    }
    let mut vm = vm_with();
    vm.realm.evac_min = Some(0);
    // The host waits for this quiet time after the last script; the test does not.
    vm.realm.evac_quiet = std::time::Duration::ZERO;
    assert!(vm.realm.heap.cold_on(), "BARE_COLD_SEG turns the cold mechanism on");
    // The host asks for the window first: it opens, and the host waits.
    assert!(vm.realm.raw_evac_window().is_some());
    run(&mut vm, "var warm = check(0, NN / 4);");
    assert!(vm.realm.raw_evac_window().is_none(), "the window is long enough");
    vm.realm.raw_evac_open();
    vm.realm.raw_collect(&[]);
    let (spilled, _) = vm.realm.heap.cold_fault_backs();
    assert!(spilled > 0 && vm.realm.heap.cold_stats().cold == spilled, "{:?}", vm.realm.heap.cold_stats());
    run(&mut vm, "var all = check(0, NN);");
    assert_eq!(vm.global_text("all"), sum(0, N));
}
