use crate::atoms::{Atoms, SharedAtoms};
use crate::cell::{Layout, Shapes};
use crate::gc::{Marker, collect};
use crate::heap::Heap;
use crate::object::Obj;
use crate::value::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

struct W {
    heap: Heap,
    shapes: Shapes,
    atoms: Atoms,
    a: Obj,
}

fn world(values: &[Value]) -> W {
    let mut heap = Heap::default();
    let mut shapes = Shapes::default();
    let atoms = Atoms::new(Arc::new(SharedAtoms::default()));
    let id = shapes.root(Layout::Indexed, None, 0);
    let a = Obj::array(&mut heap, &shapes, id, values).unwrap();
    W { heap, shapes, atoms, a }
}

impl W {
    fn gc(&mut self) {
        let a = self.a.value();
        collect(&mut self.heap, &mut self.shapes, &mut self.atoms, &mut |m: &mut Marker| m.values(&[a]));
    }
    fn set_len(&mut self, n: u32) {
        self.a.set_len(&mut self.heap, n).unwrap();
        assert!(self.a.holes_above_len());
    }
    fn set(&mut self, i: u32, v: i32) {
        self.a.set_element(&mut self.heap, i, Value::int(v)).unwrap();
        assert!(self.a.holes_above_len());
    }
}

#[test]
fn pop_then_push_then_read() {
    let mut w = world(&(0..10).map(Value::int).collect::<Vec<_>>());
    w.set_len(7);
    assert_eq!(w.a.get_element(7), None);
    assert_eq!(w.a.append_dense(&mut w.heap, Value::int(99)), Some(8));
    assert_eq!(w.a.get_element(7), Some(Value::int(99)));
    assert_eq!(w.a.get_element(8), None);
    assert_eq!(w.a.get_element(6), Some(Value::int(6)));
}

#[test]
fn a_longer_length_gives_holes_not_old_values() {
    for gc in [false, true] {
        let mut w = world(&(0..10).map(Value::int).collect::<Vec<_>>());
        w.set_len(3);
        if gc {
            w.gc();
        }
        w.set_len(8);
        assert_eq!(w.a.len(), 8);
        assert_eq!(w.a.get_element(2), Some(Value::int(2)));
        assert!((3..10).all(|i| w.a.get_element(i).is_none()), "gc {gc}");
        // Past the capacity: length above cap adds no memory.
        w.set_len(1_000_000);
        assert!((3..20).all(|i| w.a.get_element(i).is_none()));
        w.set_len(2);
        assert_eq!(w.a.len(), 2);
        w.set_len(50);
        assert_eq!(w.a.get_element(1), Some(Value::int(1)));
        assert!((2..50).all(|i| w.a.get_element(i).is_none()));
    }
}

#[test]
fn length_zero_and_empty_arrays() {
    let mut w = world(&[Value::int(1), Value::int(2)]);
    w.set_len(0);
    assert_eq!((w.a.len(), w.a.get_element(0)), (0, None));
    w.set_len(2);
    assert_eq!(w.a.get_element(1), None);
    let mut e = world(&[]);
    e.set_len(0);
    e.set_len(5);
    assert_eq!((e.a.len(), e.a.get_element(0)), (5, None));
}

#[test]
fn sparse_arrays_drop_pairs_at_or_above_the_length() {
    let mut w = world(&[]);
    w.set(5, 5);
    w.set(1_000_000, 1);
    assert!(w.a.is_sparse());
    w.set_len(10);
    assert_eq!(w.a.get_element(5), Some(Value::int(5)));
    assert_eq!(w.a.get_element(1_000_000), None);
    w.set_len(2_000_000);
    assert_eq!(w.a.get_element(1_000_000), None);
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

#[test]
fn random_push_pop_length_and_writes_match_a_model_and_keep_holes_above_len() {
    for seed in 1..=if cfg!(miri) { 2u64 } else { 8 } {
        let mut w = world(&[]);
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut model: BTreeMap<u32, i32> = BTreeMap::new();
        let mut len = 0u32;
        for step in 0..if cfg!(miri) { 300 } else { 5_000 } {
            match rng.below(8) {
                0 | 1 => {
                    if len < 5_000_000 {
                        w.a.set_element(&mut w.heap, len, Value::int(step)).unwrap();
                        model.insert(len, step);
                        len += 1;
                    }
                }
                2 | 3 => {
                    if len > 0 {
                        len -= 1;
                        model.remove(&len);
                        w.set_len(len);
                    }
                }
                4 => {
                    let n = if rng.below(2) == 0 { rng.below(60) } else { rng.below(3_000) } as u32;
                    w.set_len(n);
                    model.retain(|&k, _| k < n);
                    len = n;
                }
                5 => {
                    let i = rng.below(80) as u32;
                    w.set(i, step);
                    model.insert(i, step);
                    len = len.max(i + 1);
                }
                6 => {
                    let i = rng.below(80) as u32;
                    w.a.delete_element(i);
                    model.remove(&i);
                }
                _ => {
                    if step % 7 == 0 {
                        w.gc();
                    }
                }
            }
            assert_eq!(w.a.len(), len, "seed {seed} step {step}");
            assert!(w.a.holes_above_len(), "seed {seed} step {step}");
            if step % 25 == 0 {
                let upto = len.min(200);
                assert!((0..upto + 20).all(|k| w.a.get_element(k) == model.get(&k).map(|&v| Value::int(v))), "seed {seed} step {step}");
            }
        }
    }
}
