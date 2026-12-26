use super::*;
use crate::atoms::SharedAtoms;
use crate::script::load;
use std::sync::Arc;

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn text(r: &mut Rng, len: usize, alpha: &[u16]) -> Vec<u16> {
    (0..len).map(|_| alpha[r.next(alpha.len())]).collect()
}

fn find_model(h: &[u16], n: &[u16], from: usize) -> i32 {
    (from..=h.len()).find(|&i| h[i..].starts_with(n)).map_or(-1, |i| i as i32)
}

#[test]
fn search_methods_match_a_model_on_narrow_and_wide_texts() {
    let mut rt = Realm::new(Arc::new(SharedAtoms::default()));
    let narrow: &[u16] = &[b'a' as u16, b'b' as u16, 0xE9];
    let wide: &[u16] = &[b'a' as u16, b'b' as u16, 0x436, 0xD83D, 0xDE00];
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    for round in 0..3000 {
        let (ha, na) = match round % 4 {
            0 => (narrow, narrow),
            1 => (wide, wide),
            2 => (wide, narrow),
            _ => (narrow, wide),
        };
        let hl = r.next(14);
        let h = text(&mut r, hl, ha);
        let nl = r.next(4);
        let n = text(&mut r, nl, na);
        let (hv, nv) = (rt.make_units(&h), rt.make_units(&n));
        let pos = r.next(h.len() + 4) as i32 - 2;
        let p = Value::int(pos);
        let from = pos.clamp(0, h.len() as i32) as usize;
        let call = |rt: &mut Realm, f: fn(&mut Realm, Value, &[Value]) -> R<Value>, args: &[Value]| f(rt, hv, args).unwrap();
        assert_eq!(call(&mut rt, index_of, &[nv, p]).as_int(), Some(find_model(&h, &n, from)), "{h:?} {n:?} {pos}");
        assert_eq!(call(&mut rt, index_of, &[nv]).as_int(), Some(find_model(&h, &n, 0)));
        assert_eq!(call(&mut rt, includes, &[nv, p]).as_bool(), Some(find_model(&h, &n, from) >= 0));
        assert_eq!(call(&mut rt, starts_with, &[nv, p]).as_bool(), Some(h[from..].starts_with(&n)));
        let end = pos.clamp(0, h.len() as i32) as usize;
        assert_eq!(call(&mut rt, ends_with, &[nv, p]).as_bool(), Some(h[..end].ends_with(&n)));
        assert_eq!(call(&mut rt, ends_with, &[nv]).as_bool(), Some(h.ends_with(&n)));
        let last = (0..=from).rev().find(|&i| i + n.len() <= h.len() && h[i..].starts_with(&n)).map_or(-1, |i| i as i32);
        assert_eq!(call(&mut rt, last_index_of, &[nv, p]).as_int(), Some(last), "{h:?} {n:?} {pos}");
    }
}

#[test]
fn search_edge_cases_and_coercion_order() {
    let mut vm = load(r#"
        var log = '';
        var rope = 'ab'; for (var i = 0; i < 9; i++) rope += rope; rope += 'zé';
        var needle = {toString() { log += 'n'; return 'ab'; }};
        var pos = {valueOf() { log += 'p'; var a = []; for (var i = 0; i < 300; i++) a.push({i}); return 1; }};
        var re = null;
        try { 'abc'.includes(/b/); } catch (e) { re = e instanceof TypeError; }
        var re2 = null;
        try { 'abc'.startsWith(/b/); } catch (e) { re2 = e instanceof TypeError; }
        var re3 = null;
        try { 'abc'.endsWith(/b/); } catch (e) { re3 = e instanceof TypeError; }
        var lone = '\ud83d x \ude00 \ud83d\ude00';
        var r = [
            'abcabc'.indexOf('', 3), 'abcabc'.indexOf('', 99), 'abcabc'.indexOf('', -5), 'abc'.indexOf('abcd'), 'abc'.indexOf('c', 2),
            'abc'.indexOf('a', NaN), 'abc'.indexOf('c', Infinity), 'abc'.indexOf('a', -Infinity), 'abc'.indexOf(),
            'abcabc'.lastIndexOf('abc'), 'abcabc'.lastIndexOf('abc', 2), 'abcabc'.lastIndexOf('abc', -1), 'abcabc'.lastIndexOf('', 99),
            'abcabc'.lastIndexOf('c', NaN), 'abcabc'.lastIndexOf('c', -Infinity), 'abc'.lastIndexOf('abcd'),
            'abcabc'.startsWith('abc', 3), 'abc'.startsWith('', 99), 'abc'.startsWith('c', Infinity), 'abc'.startsWith('abcd'),
            'abcabc'.endsWith('abc', 3), 'abc'.endsWith('', 0), 'abc'.endsWith('c', NaN), 'abc'.endsWith('bc', undefined), 'abc'.endsWith('abcd'),
            'abc'.includes('c', 3), 'abc'.includes('', 3), 'abc'.includes('b', -9), 'abc'.includes('undefined'), 'undefined'.includes(),
            'abc'.indexOf('\u0436'), 'a\u0436c'.indexOf('c'), 'a\u0436c'.indexOf('\u0436'), 'abc'.includes('\u0161'), 'a\u0161c'.indexOf('\u00e9'),
            'caf\u00e9'.indexOf('\u00e9'), 'caf\u00e9\u0436'.lastIndexOf('f\u00e9'),
            lone.indexOf('\ud83d'), lone.indexOf('\ude00'), lone.lastIndexOf('\ud83d'), lone.indexOf('\ud83d\ude00'), lone.endsWith('\ude00'),
            rope.indexOf('z'), rope.indexOf('\u00e9'), rope.lastIndexOf('ab'), rope.startsWith('ab', 2), rope.endsWith('z\u00e9'), rope.includes('bz'),
            String.prototype.indexOf.call(rope + '', needle, pos), log,
            String.prototype.includes.call(123456, 34), String.prototype.startsWith.call(true, 'tr'), 'null'.endsWith(null),
            re, re2, re3
        ].join(',');
    "#).unwrap();
    vm.run_main(0).unwrap();
    // Taken from the code before the change.
    assert_eq!(vm.global_text("r"), EXPECT);
}

const EXPECT: &str = "3,6,0,-1,2,0,-1,0,-1,3,0,0,6,5,-1,-1,true,true,false,false,true,true,false,true,false,false,true,true,false,true,-1,2,1,false,-1,3,2,0,4,6,6,true,1024,1025,1022,true,true,true,2,np,true,true,true,true,true,true";

#[test]
fn trim_matches_a_model() {
    let mut rt = Realm::new(Arc::new(SharedAtoms::default()));
    let alpha: &[u16] = &[b'a' as u16, 0x20, 9, 0xA0, 0x3000, 0x436, 0xFEFF];
    let mut r = Rng(0x1234_5678_9ABC_DEF1);
    for _ in 0..2000 {
        let l = r.next(10);
        let h = text(&mut r, l, alpha);
        let v = rt.make_units(&h);
        let a = h.iter().position(|&c| !is_space(c)).unwrap_or(h.len());
        let b = h.iter().rposition(|&c| !is_space(c)).map_or(a, |i| i + 1);
        for (f, lo, hi) in [(trim as fn(&mut Realm, Value, &[Value]) -> R<Value>, a, b), (trim_start, a, h.len()), (trim_end, 0, b.max(a).min(h.len()))] {
            let got = f(&mut rt, v, &[]).unwrap();
            let want = if f as usize == trim_end as usize { h[..h.iter().rposition(|&c| !is_space(c)).map_or(0, |i| i + 1)].to_vec() } else { h[lo..hi.max(lo)].to_vec() };
            let got = Realm::str_of(got).unwrap().chars().map(|c| c.units().collect::<Vec<_>>()).unwrap();
            assert_eq!(got, want, "{h:?}");
        }
    }
}
