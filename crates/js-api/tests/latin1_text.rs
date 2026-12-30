//! `latin1_text` gives the character of each unit, for every unit and every place in a group.

#[test]
fn each_unit_is_one_character() {
    for len in [0, 1, 63, 64, 65, 200] {
        for at in 0..len {
            for unit in [0u8, 0x7f, 0x80, 0xa0, 0xc3, 0xff] {
                let mut b = vec![b'a'; len];
                b[at] = unit;
                if at + 1 < len {
                    b[at + 1] = 0xa9; // After 0xc3 this is UTF-8 for one character. It must stay two.
                }
                assert_eq!(bare_js_api::latin1_text(&b), b.iter().map(|&c| c as char).collect::<String>());
            }
        }
    }
}
