//! UTF-8 text by offsets in UTF-16 units.

use std::borrow::Cow;

/// The length of `s` in UTF-16 units: one for each character, and one more for each character over U+FFFF. It reads the bytes in groups
/// whose count fits a byte, so the compiler makes a loop over whole vectors of it.
pub fn utf16_len(s: &str) -> usize {
    s.as_bytes().chunks(127).map(units).sum()
}

/// The units of the characters that start in `c`, 127 bytes or fewer.
fn units(c: &[u8]) -> usize {
    c.iter().fold(0u8, |n, &b| n + u8::from(b as i8 >= -64) + u8::from(b >= 0xF0)) as usize
}

/// The byte index of the UTF-16 offset `at` in `s`, the end when `at` is past it. `None` when `at` is between the two units of one character.
fn byte_at(s: &str, at: usize) -> Option<usize> {
    let (b, mut i, mut n) = (s.as_bytes(), 0, 0);
    while let Some(c) = b.get(i..i + 127) {
        let k = units(c);
        if n + k >= at {
            break;
        }
        (n, i) = (n + k, i + 127);
    }
    // The group can start inside a character, whose units are counted.
    while !s.is_char_boundary(i) {
        i += 1;
    }
    for c in s[i..].chars() {
        if n >= at {
            break;
        }
        (n, i) = (n + c.len_utf16(), i + c.len_utf8());
    }
    // Past `at` in the middle of a character, or before it at the end.
    (n <= at).then_some(i)
}

/// The UTF-16 units `from..to` of `s`, clamped, with U+FFFD for a half of a character.
pub fn slice(s: &str, from: usize, to: usize) -> Cow<'_, str> {
    if let (Some(a), Some(b)) = (byte_at(s, from), byte_at(s, to)) {
        return s[a.min(b)..b].into();
    }
    let u: Vec<u16> = s.encode_utf16().collect();
    let to = to.min(u.len());
    String::from_utf16_lossy(&u[from.min(to)..to]).into()
}

/// `s` with `new` in the place of its UTF-16 units `from..to`, with U+FFFD for each half of a character that stays alone. `from <= to`.
pub fn splice(s: &str, from: usize, to: usize, new: &str) -> String {
    if let (Some(a), Some(b)) = (byte_at(s, from), byte_at(s, to)) {
        return [&s[..a], new, &s[b..]].concat();
    }
    let mut u: Vec<u16> = s.encode_utf16().collect();
    let to = to.min(u.len());
    u.splice(from.min(to)..to, new.encode_utf16());
    String::from_utf16_lossy(&u)
}

#[cfg(test)]
mod tests {
    use super::{slice, splice, utf16_len};

    #[test]
    fn a_cut_is_that_of_the_units() {
        for text in ["", "a😀b", "😀😀", "語é\u{ffff}", &"ab".repeat(100), &"é".repeat(130), &"a😀語".repeat(60), &"x語".repeat(70)] {
            let u: Vec<u16> = text.encode_utf16().collect();
            for from in 0..u.len() + 2 {
                for to in (from..u.len() + 2).step_by(1 + u.len() / 40) {
                    let (a, b) = (from.min(u.len()), to.min(u.len()));
                    assert_eq!(slice(text, from, to), String::from_utf16_lossy(&u[a..b]), "{text} {from} {to}");
                    for new in ["", "ü😀"] {
                        let want = [&u[..a], &new.encode_utf16().collect::<Vec<_>>(), &u[b..]].concat();
                        assert_eq!(splice(text, from, to, new), String::from_utf16_lossy(&want), "{text} {from} {to}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_length_is_that_of_the_encoded_text() {
        let mut s = String::new();
        for i in 0..2000 {
            s.push(['a', 'é', '\u{7ff}', '\u{800}', '語', '\u{ffff}', '\u{10000}', '😀', '\u{10ffff}'][i * i % 9]);
            assert_eq!(utf16_len(&s), s.encode_utf16().count());
        }
        assert_eq!(utf16_len(&"😀".repeat(500)), 1000);
        assert_eq!(utf16_len(&"a".repeat(1000)), 1000);
        assert_eq!(utf16_len(""), 0);
    }
}
