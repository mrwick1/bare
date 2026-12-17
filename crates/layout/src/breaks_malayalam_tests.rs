//! A Malayalam conjunct and its signs are one grapheme: `overflow-wrap: anywhere` never breaks inside them.

#[test]
fn a_conjunct_is_one_grapheme() {
    let t = "ക്കാ";
    assert_eq!(crate::text::grapheme_breaks([t].into_iter()), [0, t.len()]);
}
