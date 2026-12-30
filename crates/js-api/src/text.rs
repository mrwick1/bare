//! Text between the UTF-8 of a host and the units of an engine. Most text is ASCII with a few other characters, so each function
//! works on groups: a group with only ASCII is copied whole, and only the others are read by character.

const GROUP: usize = 64;

/// The text of Latin-1 units.
pub fn latin1_text(b: &[u8]) -> String {
    let mut out = Vec::with_capacity(b.len());
    for c in b.chunks(GROUP) {
        if c.is_ascii() {
            out.extend_from_slice(c);
        } else {
            c.iter().for_each(|&u| if u < 0x80 { out.push(u) } else { out.extend([0xc0 | u >> 6, 0x80 | u & 0x3f]) });
        }
    }
    String::from_utf8(out).expect("each unit is one character")
}

/// The text of UTF-16 units. `None` when a surrogate stands alone.
pub fn utf16_text(u: &[u16]) -> Option<String> {
    let mut out = String::with_capacity(u.len());
    let mut i = 0;
    while i < u.len() {
        let mut end = (i + GROUP).min(u.len());
        let c = &u[i..end];
        if c.iter().fold(0, |a, &x| a | x) < 0x80 {
            let mut plain = [0; GROUP];
            plain.iter_mut().zip(c).for_each(|(p, &x)| *p = x as u8);
            out.push_str(std::str::from_utf8(&plain[..c.len()]).ok()?);
        } else {
            // The group does not end between the two units of one character.
            if (0xd800..0xdc00).contains(&u[end - 1]) && end < u.len() {
                end += 1;
            }
            for c in char::decode_utf16(u[i..end].iter().copied()) {
                out.push(c.ok()?);
            }
        }
        i = end;
    }
    Some(out)
}

/// The UTF-16 units of `s`.
pub fn utf16_units(s: &str) -> Vec<u16> {
    units(s, u16::from, |c, out| out.extend_from_slice(c.encode_utf16(&mut [0; 2])))
}

/// The Latin-1 units of `s`. `None` when it has a character over U+00FF.
pub fn latin1_units(s: &str) -> Option<Vec<u8>> {
    // The first byte of each character over U+00FF is 0xc4 or more, and no other byte is.
    (s.bytes().fold(0, u8::max) < 0xc4).then(|| units(s, |b| b, |c, out| out.push(c as u8)))
}

fn units<T>(s: &str, plain: impl Fn(u8) -> T, mut other: impl FnMut(char, &mut Vec<T>)) -> Vec<T> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let mut end = (i + GROUP).min(b.len());
        if b[i..end].is_ascii() {
            out.extend(b[i..end].iter().map(|&x| plain(x)));
        } else {
            while !s.is_char_boundary(end) {
                end += 1;
            }
            for c in s[i..end].chars() {
                if c.is_ascii() { out.push(plain(c as u8)) } else { other(c, &mut out) }
            }
        }
        i = end;
    }
    out
}
