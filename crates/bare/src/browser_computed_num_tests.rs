//! The text of a number in a computed value: whole numbers take a short way, and it gives the same text.

use crate::browser_computed::num;

/// 6 significant digits, no trailing zeros.
fn long_way(v: f32) -> String {
    let exp: i32 = format!("{v:.5e}").rsplit_once('e').unwrap().1.parse().unwrap();
    let s = format!("{v:.*}", (5 - exp).clamp(0, 30) as usize);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

#[test]
fn a_whole_number_has_the_text_of_the_long_way() {
    for i in (1..5_000).chain((5_000..2_000_000).step_by(997)).chain([99_999, 100_000, 999_999, 1_000_000, 1_000_001]) {
        for v in [i as f32, -(i as f32), i as f32 + 0.5, i as f32 / 3.0] {
            assert_eq!(num(v), long_way(v), "{v}");
        }
    }
    assert_eq!((num(0.0), num(-0.0), num(640.0), num(-1e6), num(1e10)), ("0".into(), "0".into(), "640".into(), "-1000000".into(), "10000000000".into()));
}
