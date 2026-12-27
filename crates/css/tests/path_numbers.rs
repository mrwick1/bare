//! Numbers of path data and of `transform` round as in Chrome 159 (`GenericParseNumber<float>`).
use bare_css::path::number;

#[test]
fn a_number_and_its_length() {
    assert_eq!(number(b"-1.5e1x"), Some((-15.0, 6)));
    assert_eq!(number(b".5.5"), Some((0.5, 2)));
    assert_eq!(number(b"7e"), Some((7.0, 1)));
    assert_eq!(number(b"3e+"), Some((3.0, 1)));
    assert_eq!((number(b""), number(b"-"), number(b".")), (None, None, None));
}

#[test]
fn the_digits_add_up_in_32_bits() {
    // The nearest number to 0.7 is 0.7f32. Seven times 0.1 is one bit more or less in other sums.
    let sum = |s: &str| number(s.as_bytes()).unwrap().0;
    assert_eq!(sum("585.927"), 585.0 + (9.0 * 0.1f32 + 2.0 * (0.1f32 * 0.1) + 7.0 * (0.1f32 * 0.1 * 0.1)));
    assert!((0..1000).any(|k| sum(&format!("0.{k:03}")) != format!("0.{k:03}").parse::<f32>().unwrap()));
}
