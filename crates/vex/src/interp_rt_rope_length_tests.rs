//! `length` of a string that is a rope: the answer needs no copy of the units.

use crate::interp_rt::Realm;
use crate::script;

/// The same script gives the same text before and after the change. Every line reads the length of a rope in another way.
#[test]
fn length_of_a_rope_is_the_same_on_every_path() {
    let mut vm = script::run(
        r#"
        function grow(w, n) { let s = ''; for (let i = 0; i < n; i++) s += w; return s; }
        const cases = {
            latin1: grow('abcdefgh', 20),
            two: grow('日本語', 30),
            mixed: grow('ab', 20) + grow('é', 20) + grow('日', 20) + grow('xyz', 20),
            pairs: grow('a\u{1F600}b', 30),
            lone: grow('\uD83D', 30) + grow('\uDE00x', 30),
            empty: grow('', 50),
            short: grow('ab', 3),
        };
        const out = [];
        for (const name in cases) {
            const s = cases[name];
            const w = Object(s);
            const { length } = s;
            const n = s.length;
            out.push([
                name, n, s['length'], length, new String(s).length, w.length,
                Object.getOwnPropertyDescriptor(s, 'length').value,
                Object.getOwnPropertyDescriptor(w, 'length').value,
                Reflect.get(w, 'length'), Object.hasOwn(s, 'length'), 'length' in w,
                n === 0, !s, s === '', s !== '', s == '', n === [...s].join('').length,
            ].join(':'));
        }
        var result = out.join('|');
        "#,
    )
    .unwrap();
    let expected = [
        "latin1:160:160:160:160:160:160:160:160:true:true:false:false:false:true:false:true",
        "two:90:90:90:90:90:90:90:90:true:true:false:false:false:true:false:true",
        "mixed:140:140:140:140:140:140:140:140:true:true:false:false:false:true:false:true",
        "pairs:120:120:120:120:120:120:120:120:true:true:false:false:false:true:false:true",
        "lone:90:90:90:90:90:90:90:90:true:true:false:false:false:true:false:true",
        "empty:0:0:0:0:0:0:0:0:true:true:true:true:true:false:true:true",
        "short:6:6:6:6:6:6:6:6:true:true:false:false:false:true:false:true",
    ];
    assert_eq!(vm.global_text("result"), expected.join("|"));
}

/// A read of `length` leaves the rope as it is, so a loop that reads it after each `+=` copies nothing.
#[test]
fn length_read_does_not_flatten_a_rope() {
    let mut vm = script::run(
        r#"
        var a = '', b = '', c = '', d = '', e = '';
        const w = 'lorem ipsum dolor sit amet ';
        for (let i = 0; i < 100; i++) { a += w; b += w; c += w; d += w; e += w; }
        var n = a.length + b['length'] + (({ length }) => length)(c) + Object.getOwnPropertyDescriptor(d, 'length').value;
        var m = Object(e).length;
        "#,
    )
    .unwrap();
    assert_eq!(vm.global_text("n"), (4 * 2700).to_string());
    assert_eq!(vm.global_text("m"), "2700");
    for name in ["a", "b", "c", "d", "e"] {
        let v = vm.global(name);
        assert!(Realm::str_of(v).unwrap().is_rope(), "{name} was flattened");
    }
}

/// A deep rope that was never flat: the first read of a unit flattens it with no deep recursion, and the units are right.
#[test]
fn deep_rope_with_length_reads_flattens_once_and_keeps_its_units() {
    let mut vm = script::run(
        r#"
        let s = '';
        for (let i = 0; i < 100000; i++) { s += i % 3 === 0 ? 'ab' : i % 3 === 1 ? 'é' : '日'; if (s.length < 0) break; }
        var len = s.length, first = s.charCodeAt(0), last = s.charCodeAt(s.length - 1);
        var again = s.length;
        "#,
    )
    .unwrap();
    // 33,334 'ab' (2 units), 33,333 'é' and 33,333 '日'.
    assert_eq!(vm.global_text("len"), "133334");
    assert_eq!(vm.global_text("again"), "133334");
    assert_eq!(vm.global_text("first"), "97");
    assert_eq!(vm.global_text("last"), "98");
}
