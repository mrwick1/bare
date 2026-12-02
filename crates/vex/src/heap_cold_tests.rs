// Tests of cold blocks (`Heap::arm`, `docs/internal/design-read-set-memory.md` 4.3). Miri runs no fault handler, so these tests are
// ignored under it. A test checks the state of its own block (`bare_os::cold::state`): the counts of `bare_os::cold` are shared by
// the tests that run at the same time.
use super::*;
use crate::atoms::{Atoms, SharedAtoms};
use crate::cell::{CellHeader, Layout, Shapes};
use crate::gc::{Marker, collect};
use crate::object::Obj;
use crate::shapes::{A_C, A_E, A_W, ShapeId};
use crate::string::{Chars, Str};
use crate::value::{Kind, Value};
use bare_os::cold::State;
use std::sync::Arc;

const WRITE: u8 = A_W | A_E | A_C;

struct Realm {
    heap: Heap,
    shapes: Shapes,
    atoms: Atoms,
    keys: Vec<Str>,
}

fn ov(p: NonNull<u8>) -> Value {
    Value::pointer(Kind::Object, p)
}

fn get(p: NonNull<u8>, i: usize) -> Value {
    // SAFETY: a test object has 8 inline slots.
    unsafe { p.as_ptr().add(CellHeader::SIZE).cast::<Value>().add(i).read() }
}

fn set(p: NonNull<u8>, i: usize, v: Value) {
    // SAFETY: as in `get`.
    unsafe { p.as_ptr().add(CellHeader::SIZE).cast::<Value>().add(i).write(v) }
}

fn block(p: NonNull<u8>) -> NonNull<u8> {
    NonNull::new(p.as_ptr().map_addr(|a| a & !(BLOCK - 1))).unwrap()
}

impl Realm {
    fn new() -> Realm {
        let mut r = Realm { heap: Heap::default(), shapes: Shapes::default(), atoms: Atoms::new(Arc::new(SharedAtoms::default())), keys: Vec::new() };
        assert!(r.heap.enable_cold(), "this target has a fault handler");
        r.keys = (0..2).map(|i| r.atoms.intern(&mut r.heap, Chars::One(format!("k{i}").as_bytes())).unwrap()).collect();
        r
    }

    /// A shape with the keys `k0` and `k1`, 8 inline slots and prototype `proto`.
    fn shape(&mut self, proto: Option<NonNull<u8>>) -> ShapeId {
        let root = self.shapes.root(Layout::Object, proto, 8);
        self.keys.clone().iter().fold(root, |s, &k| self.shapes.add(s, k, WRITE).unwrap())
    }

    fn make(&mut self, s: ShapeId) -> NonNull<u8> {
        Obj::new(&mut self.heap, &self.shapes, s).unwrap().cell()
    }

    /// New objects of shape `s` until the heap maps a new block: they take every free cell.
    fn fill(&mut self, s: ShapeId) -> Vec<NonNull<u8>> {
        let mapped = self.heap.mapped_bytes();
        let mut got = Vec::new();
        while self.heap.mapped_bytes() == mapped {
            got.push(self.make(s));
        }
        got
    }

    fn collect(&mut self, roots: &[Value]) -> crate::gc::Stats {
        collect(&mut self.heap, &mut self.shapes, &mut self.atoms, &mut |m: &mut Marker| m.values(roots))
    }

    /// `n` objects of shape `s` with slot 0 = their index, and the ones of the first block (the block of the first object).
    fn objects(&mut self, s: ShapeId, n: usize) -> (Vec<NonNull<u8>>, Vec<Value>) {
        let all: Vec<NonNull<u8>> = (0..n).map(|_| self.make(s)).collect();
        all.iter().enumerate().for_each(|(i, &p)| set(p, 0, Value::int(i as i32)));
        let first = all.iter().copied().filter(|&p| block(p) == block(all[0])).map(ov).collect();
        (all, first)
    }
}

#[test]
#[cfg_attr(miri, ignore)]
fn cold_objects_stay_alive_and_read_right_after_a_restore() {
    let mut r = Realm::new();
    let s = r.shape(None);
    let (all, roots) = r.objects(s, 300);
    assert!(roots.len() > 100);
    // A chain inside the block: slot 1 names the object before.
    for w in roots.windows(2) {
        set(w[1].as_pointer().unwrap().1, 1, w[0]);
    }
    let live = r.collect(&roots).live_bytes;
    let b = block(all[0]);
    r.heap.arm(&r.shapes, all[0]).unwrap();
    assert_eq!(bare_os::cold::state(b), Some(State::Armed));
    assert_eq!(r.heap.evict_armed(), 1);
    assert_eq!(bare_os::cold::state(b), Some(State::Cold));
    // The collector neither reads the block nor frees its cells, and counts them as live.
    for _ in 0..3 {
        assert_eq!(r.collect(&roots).live_bytes, live);
        assert_eq!(bare_os::cold::state(b), Some(State::Cold));
    }
    assert_eq!(r.heap.cold_stats(), ColdStats { armed: 0, cold: 1, hot: 0, summary_bytes: r.heap.cold_stats().summary_bytes });
    // A read restores the block at the same address.
    for (i, v) in roots.iter().enumerate() {
        let p = v.as_pointer().unwrap().1;
        assert_eq!(get(p, 0), Value::int(i as i32));
        assert_eq!(get(p, 1), if i == 0 { Value::UNDEFINED } else { roots[i - 1] });
    }
    assert_eq!(bare_os::cold::state(b), Some(State::Hot));
    // The next collection takes the block back. Its live cells stay; new cells take only dead ones.
    assert_eq!(r.collect(&roots).live_bytes, live);
    assert!(!r.heap.has_cold() && bare_os::cold::state(b).is_none());
    let fresh = r.fill(s);
    assert!(fresh.iter().all(|&p| !roots.contains(&ov(p))));
    assert!(roots.iter().enumerate().all(|(i, v)| get(v.as_pointer().unwrap().1, 0) == Value::int(i as i32)));
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_cold_cell_keeps_a_hot_cell_alive_through_its_summary() {
    let mut r = Realm::new();
    let s = r.shape(None);
    let (all, roots) = r.objects(s, 2000);
    let hot = *all.last().unwrap();
    assert_ne!(block(hot), block(all[0]));
    // Only the cold object names `hot`.
    set(all[0], 1, ov(hot));
    set(hot, 0, Value::int(-7));
    r.collect(&roots);
    let b = block(all[0]);
    r.heap.arm(&r.shapes, all[0]).unwrap();
    r.heap.evict_armed();
    for _ in 0..3 {
        r.collect(&roots);
        assert_eq!(bare_os::cold::state(b), Some(State::Cold));
    }
    // `hot` was not freed: no new cell takes its place, and its slot holds its value.
    let fresh = r.fill(s);
    assert!(!fresh.contains(&hot));
    assert_eq!(get(hot, 0), Value::int(-7));
    assert_eq!(bare_os::cold::state(b), Some(State::Cold));
    // With the edge gone (a write makes the block hot), `hot` dies.
    set(all[0], 1, Value::UNDEFINED);
    r.collect(&roots);
    let fresh = r.fill(s);
    assert!(fresh.contains(&hot));
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_shape_that_only_cold_objects_use_survives() {
    let mut r = Realm::new();
    let plain = r.shape(None);
    let proto = r.make(plain);
    set(proto, 0, Value::int(42));
    // The shape of the cold objects is theirs only, and only it names `proto`.
    let s = r.shape(Some(proto));
    let (all, roots) = r.objects(s, 300);
    r.collect(&roots);
    let (count, b) = (r.shapes.count(), block(all[0]));
    r.heap.arm(&r.shapes, all[0]).unwrap();
    r.heap.evict_armed();
    for _ in 0..3 {
        r.collect(&roots);
    }
    assert_eq!(bare_os::cold::state(b), Some(State::Cold));
    assert_eq!((r.shapes.count(), r.shapes.get(s).proto()), (count, Some(proto)));
    let other = r.shape(None);
    let fresh = r.fill(other);
    assert!(!fresh.contains(&proto));
    assert_eq!(get(proto, 0), Value::int(42));
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_write_to_a_cold_object_makes_the_block_hot_and_its_new_edge_counts() {
    let mut r = Realm::new();
    let s = r.shape(None);
    let (all, roots) = r.objects(s, 300);
    r.collect(&roots);
    let b = block(all[0]);
    r.heap.arm(&r.shapes, all[0]).unwrap();
    r.heap.evict_armed();
    // A new object that only the cold object will name: the summary of the block does not have this edge.
    let late = r.make(s);
    set(late, 0, Value::int(5));
    set(all[3], 1, ov(late));
    assert_eq!(bare_os::cold::state(b), Some(State::Hot));
    r.collect(&roots);
    assert!(!r.heap.has_cold());
    let fresh = r.fill(s);
    assert!(!fresh.contains(&late));
    assert_eq!((get(all[3], 1), get(late, 0)), (ov(late), Value::int(5)));
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_block_with_a_weak_table_or_an_atom_is_never_armed() {
    let mut r = Realm::new();
    let s = r.shape(None);
    let (all, mut roots) = r.objects(s, 300);
    // A weak table of 4 entries is in the same size class as the objects.
    let t = crate::weaktab::WeakTab::new(&mut r.heap, 1).unwrap();
    let tv = t.value();
    assert_eq!(block(tv.as_pointer().unwrap().1), block(all[0]));
    roots.push(tv);
    let atom = r.keys[0];
    r.collect(&roots);
    assert_eq!(r.heap.arm(&r.shapes, all[0]), Err(Refusal::Excluded));
    assert_eq!(r.heap.arm(&r.shapes, atom.cell()), Err(Refusal::Excluded));
    assert!(!r.heap.has_cold() && bare_os::cold::state(block(all[0])).is_none());
    // A block that is not waiting for its sweep is refused.
    let _ = r.make(s);
    let fresh = r.make(s);
    assert_eq!(r.heap.arm(&r.shapes, fresh), Err(Refusal::NotReady));
}

#[test]
#[cfg_attr(miri, ignore)]
fn a_tick_evicts_what_the_last_tick_armed_and_skips_touched_blocks() {
    let mut r = Realm::new();
    let s = r.shape(None);
    let (all, _) = r.objects(s, 2000);
    let roots: Vec<Value> = all.iter().copied().map(ov).collect();
    let blocks: Vec<_> = all.iter().map(|&p| block(p)).fold(Vec::new(), |mut v, b| {
        if !v.contains(&b) {
            v.push(b);
        }
        v
    });
    assert!(blocks.len() >= 3);
    r.collect(&roots);
    // The byte cap holds: one block.
    assert_eq!(r.heap.cold_tick(&r.shapes, BLOCK), (0, 1));
    r.collect(&roots);
    let (evicted, armed) = r.heap.cold_tick(&r.shapes, 64 << 20);
    assert_eq!((evicted, armed), (1, blocks.len() - 1));
    // A touch of an armed block (past page 0, which stays readable): the next tick evicts the others and does not arm it again.
    let past_page0 = |p: NonNull<u8>| p.as_ptr() as usize - block(p).as_ptr() as usize >= PAGE;
    let touched = all.iter().copied().find(|&p| past_page0(p) && bare_os::cold::state(block(p)) == Some(State::Armed)).unwrap();
    assert_eq!(get(touched, 0), get(touched, 0));
    r.collect(&roots);
    assert_eq!(bare_os::cold::state(block(touched)), None);
    assert_eq!(r.heap.cold_tick(&r.shapes, 64 << 20), (armed - 1, 0));
    assert_eq!(bare_os::cold::state(block(touched)), None);
    assert!(blocks.iter().filter(|&&b| b != block(touched)).all(|&b| bare_os::cold::state(b) == Some(State::Cold)));
    // Every object still reads right.
    assert!(all.iter().enumerate().all(|(i, &p)| get(p, 0) == Value::int(i as i32)));
}
