//! A `::first-line` rule makes layout read the color of a text. It makes no other change of paint, and no transform, a change of the layout.

use crate::browser_frame_damage_tests::{same_frames, snap};
use crate::browser_kept_read_tests::{rows, steps};
use crate::browser_layout_damage_tests::{js, layouts};

const WARM: [&str; 2] = ["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"];

/// The layouts of one edit with a read after it, on a page with the rules `css`.
fn cost(css: &str, edit: &str) -> u64 {
    let mut p = steps(|| rows(40, css), &WARM);
    let before = layouts(&mut p);
    js(&mut p, &format!("({edit}, r9.getBoundingClientRect().x)"));
    layouts(&mut p) - before
}

const STILL: [&str; 4] = ["r3.style.transform = 'translateX(-9px)'", "r3.style.transform = 'scale(.5)'", "r3.style.opacity = '.5'", "r3.style.backgroundColor = 'red'"];

#[test]
fn a_change_that_no_first_line_reads_makes_no_layout() {
    for css in ["", ".none::first-line { font-size: 60px }", "#r3::first-line { font-size: 60px }", "#r7::first-line { color: red }"] {
        for edit in STILL {
            assert_eq!(cost(css, edit), 0, "{css} {edit}");
        }
    }
    assert_eq!(cost(".none::first-line { font-size: 60px }", "r3.style.color = 'red'"), 0);
    assert_eq!(cost("#r3::first-line { font-size: 60px }", "r3.lastChild.style.color = 'red'"), 1);
}

/// The boxes that a read and a window frame give are the ones of a new layout, when the color of a text takes it out of the first line.
#[test]
fn a_color_in_a_first_line_moves_the_boxes() {
    let css = "#r3::first-line { font-size: 60px } #r5.x::first-line { font-size: 40px }";
    let edits = [
        "r3.lastChild.style.color = 'red'", "r3.style.color = 'red'", "r3.style.color = ''", "r3.lastChild.style.color = ''", "r5.className = 'r x'", "r5.lastChild.style.color = 'red'",
        "r5.className = 'r'", "r5.lastChild.style.color = ''", "document.body.style.color = 'blue'", "r3.lastChild.style.transform = 'scale(2)'", "r3.style.opacity = '.5'",
    ];
    steps(|| rows(20, css), &edits);
    let (mut kept, mut twin) = (rows(20, css), rows(20, css));
    snap(&mut kept);
    for e in edits {
        for p in [&mut kept, &mut twin] {
            js(p, e);
            p.touched();
        }
        same_frames(&mut kept, &mut twin, e);
    }
}
