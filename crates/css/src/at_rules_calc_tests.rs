//! Math functions in media queries.

use crate::at_rules::media_matches;

#[test]
fn a_length_can_be_a_math_function() {
    let at = |q: &str| media_matches(q, (1000.0, 500.0));
    assert!(at("(width >= calc(1rem * 2 + (15rem + 2rem) + 31rem))"), "800px");
    assert!(!at("(width < calc(1rem * 2 + (15rem + 2rem) + 31rem))"));
    assert!(at("(min-width: calc(40px + 60rem))"), "1000px");
    assert!(!at("(min-width: calc(41px + 60rem))"));
    assert!(at("(calc(10px * 2) < width <= calc(1000px))"));
    assert!(at("(min-width: max(10px, 20rem))"));
    assert!(at("(max-height: clamp(10px, 50vw, 2000px)) and (min-height: calc(100vh))"));
    assert!(!at("(min-width: calc(10 * 2))"), "a number is not a length");
    assert!(!at("(min-width: calc(10px + ))"));
}
