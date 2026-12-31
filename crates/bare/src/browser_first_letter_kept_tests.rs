//! A page with a `::first-letter` or a `::first-line` rule lays out only the changed part for a script read, as any other page. The first letter of an
//! element can go to a text far from the change: the layout must follow it.

use crate::browser_kept_read_tests::{reused, rows, steps};
use crate::browser_layout_damage_tests::layouts;

const WARM: [&str; 2] = ["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"];

fn all(css: &'static str, edits: &[&str]) {
    let all: Vec<&str> = WARM.iter().chain(edits).copied().collect();
    steps(|| rows(40, css), &all);
}

/// Most of the page comes from the last layout: with the rule in the sheet, with and without an element that it matches.
#[test]
fn a_rule_for_a_first_letter_or_line_keeps_the_layout() {
    for css in ["#r3::first-letter { font-size: 60px }", "#r3::first-line { font-size: 60px }", ".none::first-letter { font-size: 60px }", ".none::first-line { font-size: 60px }", "#u::first-letter { font-size: 60px }"] {
        let mut p = steps(|| rows(200, css), &["r7.firstChild.nodeValue = 'one'", "r7.firstChild.nodeValue = 'two '.repeat(60)", "r9.style.height = '50px'", "r3.firstChild.nodeValue = 'x y z'"]);
        let n = reused(&mut p).expect("the layout keeps its results");
        assert!(n > 500, "{css}: only {n} fragments come from the last layout");
        assert!(layouts(&mut p) > 4);
    }
}

#[test]
fn the_first_letter_goes_to_a_text_far_from_the_change() {
    // Out of the first row and back, by the tree, the text and the style.
    all("#u::first-letter { font-size: 60px }", &[
        "r0.style.display = 'none'", "r0.style.display = ''", "r0.style.position = 'absolute'", "r0.style.position = ''", "r0.style.float = 'left'", "r0.style.float = ''",
        "r0.style.display = 'inline-block'", "r0.style.display = ''", "r0.textContent = '  '", "r0.textContent = '\"Quote'", "r0.textContent = 'x'", "u.insertBefore(r9, r0)", "r9.remove()",
        "u.insertBefore(document.createTextNode('first'), u.firstChild)", "u.firstChild.remove()", "r0.remove()",
    ]);
}

/// The rule itself comes, changes and goes on an ancestor: the box of the letter is not one that the change names.
#[test]
fn the_rule_comes_changes_and_goes_above_the_text() {
    all("#u.x::first-letter { font-size: 60px } #u.y::first-letter { font-size: 90px; float: left } #u.z::first-letter { color: red }", &[
        "u.className = 'x'", "u.className = 'y'", "u.className = 'x'", "u.className = 'z'", "u.className = ''", "u.className = 'y'", "u.className = 'x y'", "u.className = ''",
    ]);
    // With no other pseudo-element in the page, and two elements that want the same letter.
    all("#u.x::first-letter { font-size: 60px } #r0.x::first-letter { font-size: 30px }", &["r0.className = 'r x'", "u.className = 'x'", "r0.className = 'r'", "u.className = ''"]);
}

#[test]
fn a_first_line_follows_its_text() {
    all("#r0.x::first-line { font-size: 60px } #r2::first-line { font-size: 40px } i { color: red }", &[
        "r0.className = 'r x'", "r0.firstChild.nodeValue = 'word '.repeat(90)", "u.style.width = '150px'", "r0.className = 'r'", "r2.innerHTML = '<i>one</i> two'", "r2.firstChild.style.color = 'black'",
        "r2.firstChild.style.color = ''", "r2.firstChild.style.fontSize = '9px'", "r2.style.color = 'red'", "r2.textContent = ''", "r2.textContent = 'back'",
    ]);
}
