// Tests of the views that `Str::slice` makes (`string.rs`): when a cut is a view, what a view keeps alive, how much a loop that
// eats a string from the front copies, and that a view survives a collection and an evacuation. The results of the cuts against a
// reference are in `string_view_diff_tests.rs`.
use super::*;
use crate::atoms::SharedAtoms;
use crate::heap::Trigger;
use crate::interp_rt::Realm;
use crate::script::load;
use std::sync::Arc;

fn realm() -> Realm {
    Realm::new(Arc::new(SharedAtoms::default()))
}

fn flat_str(rt: &mut Realm, n: usize) -> Str {
    let text: String = (0..n).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    Realm::str_of(rt.string(&text)).unwrap()
}

fn root(rt: &mut Realm, name: &str, v: Value) {
    let (k, g) = (rt.intern(name), rt.state.global);
    rt.define(g, crate::interp_rt::Key::Name(k), v).unwrap();
}

fn units(s: Str) -> Vec<u16> {
    s.chars().unwrap().units().collect()
}

#[test]
fn a_cut_is_a_view_only_when_long_and_at_least_half_of_the_parent() {
    let mut rt = realm();
    let p = flat_str(&mut rt, 4096);
    let heap = &mut rt.heap;
    for (a, b, view) in [
        (0, 1023, false),     // below the least length
        (0, 1024, false),     // long enough, a quarter of the parent
        (2048, 4096, true),   // exactly half
        (2049, 4096, false),  // just under half
        (1, 4096, true),
        (0, 2048, true),
        (10, 20, false),
        (4000, 4096, false),
    ] {
        let v = Str::slice(heap, p, a, b).unwrap();
        assert_eq!(v.is_view(), view, "{a}..{b}");
        assert_eq!(v.len(), b - a);
        assert_eq!(units(v), units(p)[a..b].to_vec(), "{a}..{b}");
        assert!(!v.is_rope() && !v.is_atom() && !v.is_two_byte());
    }
}

#[test]
fn a_view_of_a_view_points_to_the_flat_parent_and_the_half_rule_is_against_it() {
    let mut rt = realm();
    let p = flat_str(&mut rt, 4000);
    let heap = &mut rt.heap;
    let v1 = Str::slice(heap, p, 100, 4000).unwrap();
    assert!(v1.is_view());
    let v2 = Str::slice(heap, v1, 100, v1.len()).unwrap();
    assert!(v2.is_view());
    assert_eq!(v2.view_of(), (p, 200), "the parent is the flat string, not the first view");
    assert_eq!(units(v2), units(p)[200..].to_vec());
    // 1,900 units are under half of the 4,000 of the flat parent, though 61% of the view v1: a copy.
    let c = Str::slice(heap, v1, 100, 2000).unwrap();
    assert!(!c.is_view());
    assert_eq!(units(c), units(p)[200..2100].to_vec());
    // The same result by units: 2,000 is exactly half.
    let h = Str::slice(heap, v1, 100, 2100).unwrap();
    assert!(h.is_view() && h.view_of() == (p, 200));
}

#[test]
fn two_byte_and_rope_parents_give_copies() {
    let mut rt = realm();
    let text: String = (0..3000).map(|i| if i == 0 { '\u{20ac}' } else { 'x' }).collect();
    let wide = Realm::str_of(rt.string(&text)).unwrap();
    assert!(wide.is_two_byte());
    let heap = &mut rt.heap;
    // The cut has no wide unit, so it must be one-byte (the narrowest form): a copy.
    let tail = Str::slice(heap, wide, 1, 3000).unwrap();
    assert!(!tail.is_view() && !tail.is_two_byte());
    let all = Str::slice(heap, wide, 0, 2999).unwrap();
    assert!(!all.is_view() && all.is_two_byte());
    let a = Str::from_str(heap, &"a".repeat(2000)).unwrap();
    let rope = Str::concat(heap, a, a).unwrap();
    assert!(rope.is_rope());
    assert_eq!(Str::slice(heap, rope, 0, 3000).unwrap().len(), 0, "a rope is flattened by the caller");
}

#[test]
fn a_view_equals_and_hashes_like_its_copy() {
    let mut rt = realm();
    let p = flat_str(&mut rt, 5000);
    let heap = &mut rt.heap;
    let v = Str::slice(heap, p, 7, 5000).unwrap();
    let c = Str::new(heap, v.chars().unwrap()).unwrap();
    assert!(v.is_view() && !c.is_view() && v != c);
    assert!(Str::equals(heap, v, c).unwrap());
    assert_eq!(v.hash(heap).unwrap(), c.hash(heap).unwrap());
    assert_eq!(v.cached_hash(), c.cached_hash());
    let t = Str::slice(heap, p, 8, 5000).unwrap();
    assert!(!Str::equals(heap, v, t).unwrap());
    // A rope of views flattens to the same units.
    let r = Str::concat(heap, v, t).unwrap();
    let flat = r.flatten(heap).unwrap();
    let mut want = units(c);
    want.extend(units(t));
    assert_eq!(units(flat), want);
    let l = Str::concat(heap, c, v).unwrap();
    let flat = l.flatten(heap).unwrap();
    let mut want = units(c);
    want.extend(units(c));
    assert_eq!(units(flat), want);
    // A wide rope with a view as a leaf widens it.
    let e = Str::from_str(heap, "\u{20ac}").unwrap();
    let w = Str::concat(heap, v, e).unwrap().flatten(heap).unwrap();
    assert!(w.is_two_byte());
    let mut want = units(c);
    want.push(0x20ac);
    assert_eq!(units(w), want);
}

#[test]
fn an_atom_of_a_view_is_a_copy() {
    let mut rt = realm();
    let p = flat_str(&mut rt, 3000);
    let v = Str::slice(&mut rt.heap, p, 5, 3000).unwrap();
    assert!(v.is_view());
    let (heap, atoms) = (&mut rt.heap, &mut rt.atoms);
    let a = atoms.atomize(heap, v).unwrap();
    assert!(a.is_atom() && !a.is_view() && a != v);
    assert_eq!(units(a), units(v));
    assert_eq!(atoms.atomize(heap, v).unwrap(), a);
    let c = Str::new(heap, v.chars().unwrap()).unwrap();
    assert_eq!(atoms.atomize(heap, c).unwrap(), a);
}

#[test]
fn pieces_that_live_on_do_not_keep_the_parent_alive() {
    let size: usize = if cfg!(miri) { 1 << 17 } else { 1 << 20 };
    // The parent is 1 MB. Each piece is 1 KB, far under half of it, so it is a copy.
    let mut vm = load("var pieces = [];").unwrap();
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    let parent = flat_str(&mut vm.realm, size);
    let mut pieces = Vec::new();
    for i in 0..size / 1024 {
        let piece = Str::slice(&mut vm.realm.heap, parent, i * 1024, i * 1024 + 1024).unwrap();
        assert!(!piece.is_view());
        pieces.push(piece);
    }
    // Only the pieces are roots: put them in a script array.
    let arr = vm.realm.new_array(&pieces.iter().map(|p| p.value()).collect::<Vec<_>>());
    root(&mut vm.realm, "pieces", arr);
    vm.collect_idle();
    let live = vm.realm.heap.marked_bytes();
    assert!(live >= size, "{live} bytes live: the pieces are left");
    assert!(vm.realm.heap.large_bytes() < size / 2, "the large parent is freed");
}

#[test]
fn a_view_keeps_its_parent_alive_and_is_less_than_twice_its_size() {
    let mut vm = load("var held = null;").unwrap();
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    vm.collect_idle();
    let base = vm.realm.heap.marked_bytes();
    let parent = flat_str(&mut vm.realm, 200_000);
    let v = Str::slice(&mut vm.realm.heap, parent, 100_000, 200_000).unwrap();
    assert!(v.is_view());
    root(&mut vm.realm, "held", v.value());
    vm.collect_idle();
    let live = vm.realm.heap.marked_bytes() - base;
    assert!((200_000..2 * 100_000 + (1 << 16)).contains(&live), "{live}");
    let held = vm.global("held");
    assert_eq!(vm.realm.text(Realm::str_of(held).unwrap()).len(), 100_000);
}

#[test]
fn eating_a_string_from_the_front_copies_a_linear_number_of_units() {
    // 10 units off the front each time until it is empty. Before the views, this copied n^2 / 20 units.
    for n in if cfg!(miri) { [20_000usize, 40_000] } else { [40_000, 160_000] } {
        let mut rt = realm();
        rt.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
        let mut s = flat_str(&mut rt, n);
        let before = rt.heap.grown_bytes();
        let mut views = 0;
        let mut copies = 0;
        while s.len() > 10 {
            let (t, len) = (s, s.len());
            s = Str::slice(&mut rt.heap, s, 10, len).unwrap();
            // The collector is off, so every cell stays: count them by kind.
            if s.is_view() {
                views += 1;
            } else if t.len() >= VIEW_MIN {
                copies += 1;
            }
        }
        let grown = rt.heap.grown_bytes() - before;
        // The copies add up to n bytes (half, a quarter, ...) and each view is one 32-byte cell. The count is by block, so the limit
        // has room for a few blocks. The old copy of the whole rest each time grew by about n^2 / 20 bytes.
        let limit = 8 * n + (2 << 20);
        assert!(grown < limit, "n {n}: {grown} bytes grown, limit {limit}");
        assert!(copies <= 20, "n {n}: {copies} long copies for {views} views");
        assert!(views > n / 10 - 200, "{views} views");
    }
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter and the evacuation take more than 15 minutes under Miri")]
fn views_and_their_parents_survive_an_evacuation() {
    // Parents of 3,000 units are small cells that can move; the views of 2,990 units point to them. The junk between the kept cells
    // makes the blocks sparse, so the evacuation moves them. In debug builds an emptied block is filled with poison, so a view that
    // kept the old address of its parent reads poison.
    let (n, warm) = if cfg!(miri) { (30, 150) } else { (600, 2000) };
    let src = format!(
        "var junk = [], vs = [], ps = []; \
         function j(i) {{ junk.push({{ n: i }}, {{ i: i }}, [i, i, i], 'x' + i + 'y', {{ a: 1, b: 2, c: 3, d: 4, e: 5 }}); }} \
         for (var p = 0; p < {warm}; p++) j(p); \
         for (var i = 0; i < {n}; i++) {{ var s = ('abc'.repeat(1000)).substring(0); vs.push(s.substring(10)); if (i % 2) ps.push(s); j(i); }} \
         ps = null; junk = null;"
    );
    let mut vm = load(&src).unwrap();
    vm.realm.heap.set_trigger(Trigger { min: usize::MAX, slack: 0 });
    vm.run_main(0).unwrap();
    vm.collect_idle();
    let check = "var bad = 0; for (var i = 0; i < vs.length; i++) { var v = vs[i]; if (v.length !== 2990) bad++; \
                 for (var k = 0; k < 2990; k += 97) if (v[k] !== 'abc'[(k + 10) % 3]) bad++; if (v.charCodeAt(2989) !== 'abc'.charCodeAt((2999) % 3)) bad++; }";
    vm.realm.run_text(check).unwrap();
    assert_eq!(vm.global("bad"), Value::int(0));
    vm.realm.run_text("var probe = vs[vs.length - 1];").unwrap();
    let before = vm.global("probe");
    assert!(Str::from_cell(before.as_pointer().unwrap().1).is_view());
    vm.realm.evac_min = Some(0);
    vm.realm.heap.pinning = true;
    vm.collect_idle();
    let st = vm.realm.last_evac;
    assert!(st.moved_cells > 0, "{st:?}");
    vm.realm.run_text("var probe = vs[vs.length - 1];").unwrap();
    let after = vm.global("probe");
    let (a, b) = (before.as_pointer().unwrap().1, after.as_pointer().unwrap().1);
    assert_ne!(a, b, "the view moved");
    let v = Str::from_cell(b);
    assert!(v.is_view() && v.len() == 2990);
    vm.realm.run_text("probe = undefined; var bad = 0;").unwrap();
    vm.realm.run_text(check).unwrap();
    assert_eq!(vm.global("bad"), Value::int(0));
    // A second round, with the parents of the first gone and the views moved again.
    vm.collect_idle();
    vm.realm.run_text("bad = 0;").unwrap();
    vm.realm.run_text(check).unwrap();
    assert_eq!(vm.global("bad"), Value::int(0));
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter and the evacuation take more than 15 minutes under Miri")]
fn views_in_every_holder_survive_many_evacuations() {
    // Each round cuts strings at random, puts the results in an array, a Map key, an object value, a closure and a rope that is not
    // flat yet, drops some old ones, and then the collector moves the cells. Each result is checked against sums of its units that were
    // taken from the parent before the cut. An emptied block holds poison in a debug build.
    let src = "var seed = 7, held = [], junk = []; \
         function rnd(n) { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return (seed >> 4) % n; } \
         function sum(s, a, b) { var h = 0; for (var i = a; i < b; i += 7) h = (h * 31 + s.charCodeAt(i)) | 0; return h; } \
         function round() { junk = []; \
           for (var i = 0; i < 400; i++) junk.push({ n: i }, [i, i], 'x' + i + 'y'); \
           for (var i = 0; i < 40; i++) { \
             var n = 1100 + rnd(i % 8 ? 3000 : 60000), p = ''; while (p.length < n) p += 'k' + rnd(1e6) + ' '; \
             var a = rnd(n >> 2), b = n - rnd(n >> 3), h = sum(p, a, b), s = p.substring(a, b), c = rnd(s.length >> 2), t = s.slice(c); \
             var m = /k[^]*/.exec(s)[0]; \
             held.push({ kind: i % 5, s: i % 5 === 1 ? new Map([[s, 1]]) : i % 5 === 2 ? (function (v) { return function () { return v; }; })(s) : i % 5 === 3 ? s + t : s, h: h, len: b - a, t: t, th: sum(p, a + c, b), m: m, mh: sum(s, s.length - m.length, s.length) }); \
             for (var j = 0; j < 20; j++) junk.push({ j: j, a: 1, b: 2 }); } \
           for (var i = held.length >> 1; i > 0 && held.length > 80; i--) held.splice(rnd(held.length), 1); \
           junk = junk.filter(function (x, i) { return i % 9 === 0; }); } \
         function check() { var bad = 0; held.forEach(function (o) { \
             var s = o.kind === 1 ? o.s.keys().next().value : o.kind === 2 ? o.s() : o.s; \
             if (o.kind === 1 && o.s.get(s.slice(0, 9) + s.slice(9)) !== 1) bad++; \
             if (o.kind === 3) { if (rnd(3)) return; if (s.length !== o.len + o.t.length || sum(s.slice(o.len), 0, o.t.length) !== o.th) bad++; s = s.slice(0, o.len); } \
             if (s.length !== o.len || sum(s, 0, s.length) !== o.h) bad++; \
             if (sum(o.t, 0, o.t.length) !== o.th || sum(o.m, 0, o.m.length) !== o.mh) bad++; }); return bad; } \
         var bad = 0;";
    let mut vm = load(src).unwrap();
    vm.run_main(0).unwrap();
    let mut moved = 0;
    for n in 0..6 {
        vm.realm.run_text("round(); bad = check();").unwrap();
        assert_eq!(vm.global("bad"), Value::int(0), "round {n}, before the move");
        vm.realm.evac_min = Some(0);
        vm.realm.heap.pinning = true;
        vm.collect_idle();
        moved += vm.realm.last_evac.moved_cells;
        vm.realm.run_text("bad = check();").unwrap();
        assert_eq!(vm.global("bad"), Value::int(0), "round {n}, after the move");
    }
    assert!(moved > 500, "{moved} cells moved");
}
