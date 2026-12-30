//! The group functions of `text.rs` give what the plain loops of the standard library give.

use bare_js_api::{latin1_text, latin1_units, utf16_text, utf16_units};

#[test]
fn latin1_both_ways() {
    for len in [0, 1, 63, 64, 65, 130] {
        for at in 0..len {
            for unit in [0u8, 0x7f, 0x80, 0xa0, 0xc3, 0xff] {
                let mut b = vec![b'a'; len];
                b[at] = unit;
                if at + 1 < len {
                    b[at + 1] = 0xa9; // After 0xc3 this is UTF-8 for one character. It must stay two.
                }
                let text = latin1_text(&b);
                assert_eq!(text, b.iter().map(|&c| c as char).collect::<String>());
                assert_eq!(latin1_units(&text), Some(b));
            }
        }
    }
    assert_eq!(latin1_units("aé\u{100}"), None);
}

#[test]
fn utf16_both_ways() {
    let mut seed = 5u64;
    let mut below = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for round in 0..3000 {
        let odd = [8, 40, 400][round % 3];
        let u: Vec<u16> = (0..below(300)).flat_map(|_| match below(odd) {
            0 => vec![0xd83d, 0xde00],
            1 => vec![[0xd800, 0xdbff, 0xdc00, 0xdfff][below(4)]; usize::from(round % 2 == 0)],
            2 => vec![0x8a9e],
            3 => vec![[0x7f, 0x80, 0xff, 0x100, 0x7ff, 0x800, 0xffff][below(7)]],
            _ => vec![0x61],
        }).collect();
        let want = String::from_utf16(&u).ok();
        assert_eq!(utf16_text(&u), want);
        let text = String::from_utf16_lossy(&u);
        assert_eq!(utf16_units(&text), text.encode_utf16().collect::<Vec<_>>());
    }
}
