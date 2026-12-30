//! Lengths of UTF-8 text in UTF-16 units.

/// The length of `s` in UTF-16 units: one for each character, and one more for each character over U+FFFF. It reads the bytes in groups
/// whose count fits a byte, so the compiler makes a loop over whole vectors of it.
pub fn utf16_len(s: &str) -> usize {
    s.as_bytes().chunks(127).map(|c| c.iter().fold(0u8, |n, &b| n + u8::from(b as i8 >= -64) + u8::from(b >= 0xF0)) as usize).sum()
}

#[cfg(test)]
mod tests {
    use super::utf16_len;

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
