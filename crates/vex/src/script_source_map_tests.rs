//! Tests of the source text of a large script in a file mapping (`source_map.rs`): the lazy compile, `toString` and the stack read the
//! text after the pages went back to the OS.
use crate::script;
use crate::source_map::{self, MIN_MAPPED, Src};
use bare_js_api::enter;

/// Mapped text needs a Unix that runs system calls. Elsewhere the text stays on the heap.
const MAPS: bool = cfg!(all(unix, not(miri)));

/// A script of `n` one-line functions, `f0` to `f{n-1}`, and a function `thrower` on line `n + 1`.
fn big(n: usize) -> String {
    let mut s: String = (0..n).map(|i| format!("function f{i}(x) {{ return x + {i}; }}\n")).collect();
    s.push_str("function thrower() { return new Error(\"x\"); }\n");
    s
}

fn global_text(r: &mut crate::interp_rt::Realm, name: &str) -> String {
    enter(r, |s| {
        let g = s.global();
        let v = s.get_str(g, name).unwrap();
        s.as_str(v).map(|t| t.to_string_lossy()).unwrap_or_default()
    })
}

#[test]
fn a_large_text_is_mapped_and_a_small_text_stays_on_the_heap() {
    let text = big(3000);
    assert!(text.len() >= MIN_MAPPED);
    let s = Src::new(&text);
    assert_eq!(s.is_mapped(), MAPS);
    assert_eq!(&*s, text.as_str());
    let small = Src::new("var a = 1;");
    assert!(!small.is_mapped());
    assert_eq!(&*small, "var a = 1;");
}

#[test]
fn mapped_bytes_read_right_after_the_give_back() {
    let text = big(5000);
    let s = Src::new(&text);
    assert_eq!(&*s, text.as_str());
    source_map::give_back_all();
    assert_eq!(&*s, text.as_str());
    let clone = s.clone();
    drop(s);
    source_map::give_back_all();
    assert_eq!(&*clone, text.as_str());
}

#[test]
fn lazy_functions_of_a_mapped_script_run_after_the_give_back() {
    let n = 3000;
    let text = big(n);
    let mut r = script::load("").unwrap().realm;
    let before = source_map::mapped_on_thread();
    r.run_text(&text).unwrap();
    assert_eq!(source_map::mapped_on_thread(), before + MAPS as usize);
    source_map::give_back_all();
    r.run_text("var sum = String(f0(1) + f1500(1) + f2999(1)); var src = f1234.toString(); var st = thrower().stack;").unwrap();
    assert_eq!(global_text(&mut r, "sum"), (1 + 1501 + 3000).to_string());
    assert_eq!(global_text(&mut r, "src"), "function f1234(x) { return x + 1234; }");
    let col = "function thrower() { return ".len() + 1;
    let st = global_text(&mut r, "st");
    assert!(st.starts_with(&format!("Error: x\n    at thrower (<anonymous>:{}:{col})", n + 1)), "{st}");
    // The stack made the line table, which read the whole text: give it back once more and compile one more function.
    source_map::give_back_all();
    r.run_text("var again = String(f2998(2));").unwrap();
    assert_eq!(global_text(&mut r, "again"), "3000");
}

/// `Pss_Anon` of this process in KiB (Linux only).
fn pss_anon_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix("Pss_Anon:")).and_then(|v| v.trim().trim_end_matches(" kB").parse().ok()).unwrap_or(0)
}

/// The gain on one page: anonymous memory that a 2 MiB script keeps after its load, a call and a collection. It uses only the API of
/// the engine, so the same test runs on a tree without `source_map.rs`. Run it alone:
/// `cargo test --release -p bare-vex --lib source_map_tests::measure -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_pss_anon_of_a_2_mib_script() {
    let text = big(52_000);
    let mut vm = script::load("").unwrap();
    vm.collect_idle();
    let before = pss_anon_kib();
    vm.realm.run_text(&text).unwrap();
    let loaded = pss_anon_kib();
    vm.realm.run_text("var st = f100(1) + f51000(1) + String(f7) + thrower().stack;").unwrap();
    vm.collect_idle();
    let after = pss_anon_kib();
    println!("text_kib={} pss_anon_kib before={before} loaded={loaded} (+{}) after_call_gc={after} (+{})", text.len() / 1024, loaded - before, after - before);
}
