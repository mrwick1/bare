//! Pause of an evacuation (`Heap::evacuate`, `docs/internal/design-read-set-memory.md` 3.1): a script makes N small objects, each with
//! a 4-element array, and keeps one of each K. Each kept object goes into a `Map` too. The script runs, a host collection without
//! evacuation frees the rest, and then `R` host collections run with evacuation. The first one moves the sparse blocks; the next ones
//! find dense blocks and move nothing, so they give the cost of a plain collection with the pinning on.
//!   evac_load N K R
//! Prints the live MiB, the MiB that moved, the pause of each collection in ms, and the pause per MiB moved over the plain pause.
use bare_vex::script::load;
use std::time::Instant;

fn main() {
    let a: Vec<usize> = std::env::args().skip(1).map(|s| s.parse().expect("a number")).collect();
    let [n, k, r] = a[..] else { panic!("usage: evac_load N K R") };
    let src = format!(
        "var keep = [], m = new Map(), junk = []; \
         for (var i = 0; i < {n}; i++) {{ var o = {{ i: i, a: [i, i, i, i], s: null }}; if (i % {k} === 0) {{ keep.push(o); m.set(o, i); }} else junk.push(o); }} \
         junk = null;"
    );
    let mut vm = load(&src).expect("the script compiles");
    vm.run_main(0).expect("the script runs");
    vm.realm.raw_collect(&[]);
    let live = vm.realm.heap.marked_bytes() as f64 / (1 << 20) as f64;
    vm.realm.evac_min = Some(0);
    let mut pauses = Vec::new();
    let mut moved = 0.0;
    for i in 0..r {
        let t = Instant::now();
        vm.realm.raw_collect(&[]);
        pauses.push(t.elapsed().as_secs_f64() * 1e3);
        if i == 0 {
            moved = vm.realm.last_evac.moved_bytes as f64 / (1 << 20) as f64;
            eprintln!("{:?}", vm.realm.last_evac);
        }
    }
    let plain = if r > 1 { pauses[1..].iter().sum::<f64>() / (r - 1) as f64 } else { 0.0 };
    let per = if moved > 0.0 { (pauses[0] - plain) / moved } else { 0.0 };
    println!("live_mib={live:.1} moved_mib={moved:.1} pauses_ms={pauses:.1?} plain_ms={plain:.1} evac_extra_ms_per_moved_mib={per:.2}");
}
