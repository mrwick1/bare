// Tests of the sealed root maps that live in the slab (`bytecode::pack`): the same answers as before the seal, also after the pages were
// released, for an odd and an even count of safepoints, with and without the index of the dedup.
use super::*;

fn live(m: &RootMaps, pc: u32) -> Vec<usize> {
    m.find(pc).expect("a map").slots().collect()
}

fn maps(regs: usize, n: u32, distinct: usize) -> RootMaps {
    let mut m = RootMaps::new(regs);
    for pc in 0..n {
        m.add(pc * 3 + 1, [(pc as usize % distinct) % regs, (pc as usize * 7 % distinct + 1) % regs]);
    }
    m
}

#[test]
fn a_sealed_map_lives_in_the_slab_and_reads_back_after_the_release() {
    // `distinct == n`: no map repeats, so the seal keeps the words and writes no index. A small `distinct`: an index of `u16`.
    for regs in [1, 5, 64, 65, 130] {
        for n in [1, 2, 3, 4, 5, 8, 401] {
            for distinct in [3, n as usize] {
                let m = maps(regs, n, distinct);
                let before: Vec<_> = (0..n).map(|k| live(&m, k * 3 + 1)).collect();
                let sealed = m.clone().seal();
                assert!(matches!(sealed.store, Store::Packed { .. }), "{regs} registers, {n} maps");
                assert_eq!(sealed.pcs(), &(0..n).map(|k| k * 3 + 1).collect::<Vec<_>>()[..]);
                let same = |s: &RootMaps| (0..n).map(|k| live(s, k * 3 + 1)).collect::<Vec<_>>() == before && s.find(0).is_none() && s.find(n * 3 + 1).is_none();
                assert!(same(&sealed), "{regs} registers, {n} maps, {distinct} distinct");
                crate::bytecode::release_slabs();
                assert!(same(&sealed), "after the release: {regs} registers, {n} maps");
                let copy = sealed.clone();
                drop(sealed);
                assert!(same(&copy), "a clone outlives the original");
            }
        }
    }
}

#[test]
fn a_function_with_no_safepoint_stays_empty_and_a_second_seal_changes_nothing() {
    let m = RootMaps::new(4).seal();
    assert!(matches!(m.store, Store::Heap { .. }) && m.pcs().is_empty() && m.find(0).is_none() && m.bytes() == 0);
    let m = maps(70, 9, 2).seal();
    let bytes = m.bytes();
    let m = m.seal();
    assert_eq!(m.bytes(), bytes);
}

#[test]
#[should_panic(expected = "the maps are sealed")]
fn a_sealed_map_takes_no_new_safepoint() {
    let mut m = maps(8, 4, 2).seal();
    m.add(100, [0]);
}
