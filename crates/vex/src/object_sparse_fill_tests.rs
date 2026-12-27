// Tests of the sparse and dense element forms when an array is filled out of order. Miri runs them: the sizes shrink under it.
use crate::atoms::{Atoms, SharedAtoms};
use crate::cell::{Layout, Shapes};
use crate::heap::Heap;
use crate::object::Obj;
use crate::value::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

const MIRI: bool = cfg!(miri);

fn array(heap: &mut Heap, shapes: &mut Shapes) -> Obj {
    let root = shapes.root(Layout::Indexed, None, 0);
    Obj::array(heap, shapes, root, &[]).unwrap()
}

fn int(i: usize) -> Value {
    Value::int(i as i32)
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) % n
    }
}

fn check(a: Obj, model: &BTreeMap<u32, Value>, len: u32, what: &str) {
    assert_eq!(a.len(), len, "{what}");
    for (&k, &v) in model {
        assert_eq!(a.get_element(k), Some(v), "{what} index {k}");
    }
    // The keys in order: every index below a bound that holds a value is in the model.
    let upto = len.min(6_000);
    let found: Vec<u32> = (0..upto).filter(|&i| a.get_element(i).is_some()).collect();
    let want: Vec<u32> = model.keys().copied().filter(|&k| k < upto).collect();
    assert_eq!(found, want, "{what}");
}

#[test]
fn random_phases_follow_a_map_and_cross_the_dense_and_sparse_forms_both_ways() {
    let (mut to_dense, mut to_sparse) = (0, 0);
    for seed in 1..=if MIRI { 2u64 } else { 8 } {
        let mut heap = Heap::default();
        let mut shapes = Shapes::default();
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let a = array(&mut heap, &mut shapes);
        let mut model: BTreeMap<u32, Value> = BTreeMap::new();
        let mut len = 0u32;
        let n: u64 = if MIRI { 1_500 } else { 4_000 };
        let mut was = a.is_sparse();
        for step in 0..if MIRI { 1_800 } else { 20_000 } {
            // The phase sets the mix: a declared length first, then fills that are dense or thin, and deletes that thin the array.
            let phase = (step / (if MIRI { 300 } else { 2_000 })) % 6;
            let i = match (phase, rng.below(20)) {
                (5, 0) => rng.below(u32::MAX as u64 - 1) as u32,
                (3, 0..=1) => (n + rng.below(5_000)) as u32,
                (0, _) => (n - 1 - (step as u64 % n)) as u32,
                (1, _) | (4, _) => rng.below(n) as u32,
                (2, _) => rng.below(n / 40) as u32 * 40,
                _ => rng.below(n) as u32,
            };
            let op = match phase {
                0..=2 => rng.below(10) / 8,
                3 | 5 => 1 + rng.below(9) / 4,
                _ => rng.below(5) / 4 + rng.below(3) / 2,
            };
            match op {
                0 => {
                    let v = int(step);
                    a.set_element(&mut heap, i, v).unwrap();
                    model.insert(i, v);
                    len = len.max(i + 1);
                }
                1 => {
                    a.delete_element(i);
                    model.remove(&i);
                }
                _ => {
                    let m = if rng.below(2) == 0 { n as u32 + rng.below(30) as u32 } else { rng.below(n * 2) as u32 };
                    a.set_len(&mut heap, m).unwrap();
                    model.retain(|&k, _| k < m);
                    len = m;
                }
            }
            assert_eq!(a.get_element(i), model.get(&i).copied(), "seed {seed} step {step} index {i}");
            assert_eq!(a.len(), len, "seed {seed} step {step}");
            let now = a.is_sparse();
            if now != was {
                if now { to_sparse += 1 } else { to_dense += 1 }
                was = now;
            }
            if step % 97 == 0 {
                check(a, &model, len, &format!("seed {seed} step {step}"));
            }
        }
        check(a, &model, len, &format!("seed {seed} end"));
    }
    assert!(to_dense > 0 && to_sparse > 0, "dense {to_dense}, sparse {to_sparse}");
}

/// Fill `0..n` in the order of `order`, after a declared length `n`; return whether the record is dense at the end.
fn fill(n: usize, order: impl Iterator<Item = usize>) -> bool {
    let mut heap = Heap::default();
    let mut shapes = Shapes::default();
    let a = array(&mut heap, &mut shapes);
    a.set_len(&mut heap, n as u32).unwrap();
    for i in order {
        a.set_element(&mut heap, i as u32, int(i)).unwrap();
    }
    assert_eq!(a.len(), n as u32);
    assert!((0..n).all(|i| a.get_element(i as u32) == Some(int(i))));
    assert_eq!(a.get_element(n as u32), None);
    !a.is_sparse()
}

#[test]
fn a_descending_and_a_shuffled_fill_of_a_declared_length_reads_back_and_ends_dense() {
    let n = if MIRI { 3_000 } else { 50_000 };
    assert!(fill(n, (0..n).rev()), "descending");
    let mut rng = Rng(7);
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        order.swap(i, rng.below(i as u64 + 1) as usize);
    }
    assert!(fill(n, order.into_iter()), "shuffled");
    assert!(fill(n, 0..n), "ascending");
}

#[test]
fn one_far_write_costs_a_record_of_a_few_pairs_not_the_length() {
    let mut heap = Heap::default();
    let mut shapes = Shapes::default();
    for (declared, at) in [(10_000_000u32, 9_999_999u32), (0, 1_000_000_000), (0, u32::MAX - 1)] {
        let a = array(&mut heap, &mut shapes);
        a.set_len(&mut heap, declared).unwrap();
        a.set_element(&mut heap, at, int(1)).unwrap();
        assert!(a.is_sparse());
        assert!(a.elements_cap() <= 16, "{}", a.elements_cap());
        assert_eq!((a.len(), a.get_element(at), a.get_element(0)), (declared.max(at + 1), Some(int(1)), None));
    }
}

#[test]
fn an_id_keyed_array_with_few_ids_in_a_wide_range_stays_sparse() {
    let mut heap = Heap::default();
    let mut shapes = Shapes::default();
    let a = array(&mut heap, &mut shapes);
    let mut rng = Rng(3);
    let ids: Vec<u32> = (0..if MIRI { 200 } else { 1_000 }).map(|_| rng.below(10_000_000) as u32).collect();
    for &i in &ids {
        a.set_element(&mut heap, i, int(i as usize)).unwrap();
    }
    assert!(a.is_sparse());
    assert!(a.elements_cap() <= 4 * ids.len(), "{}", a.elements_cap());
    assert!(ids.iter().all(|&i| a.get_element(i) == Some(int(i as usize))));
}

#[test]
fn far_writes_after_the_end_keep_a_thin_array_sparse() {
    // Each far write makes a dense record sparse. If the write then made it dense again, every write would read the whole record.
    let mut heap = Heap::default();
    let mut shapes = Shapes::default();
    let a = array(&mut heap, &mut shapes);
    let n = if MIRI { 1_100 } else { 10_000 };
    for i in 0..n {
        a.set_element(&mut heap, i, int(i as usize)).unwrap();
    }
    let mut dense = 0;
    for j in 1..=100 {
        a.set_element(&mut heap, n + j * 1_500, int(j as usize)).unwrap();
        dense += u32::from(!a.is_sparse());
    }
    assert!(dense <= 40, "dense after {dense} of 100 far writes");
    assert!((0..n).all(|i| a.get_element(i) == Some(int(i as usize))));
    assert!((1..=100).all(|j| a.get_element(n + j * 1_500) == Some(int(j as usize)) && a.get_element(n + j * 1_500 - 1).is_none()));
}
