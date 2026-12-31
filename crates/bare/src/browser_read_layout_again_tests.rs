//! A read after a change that moves no box lays nothing out: a node out of the page, a picture that no list marker shows, an attribute that only the
//! styles read. Each test compares what the page reads with what a new layout gives.

use crate::browser_kept_read_tests::{reused, rows, steps};
use crate::browser_layout_damage_tests::{bitmap, fresh, js, layouts};

const READ: &str = "[].map.call(document.querySelectorAll('*'), function (e) { var r = e.getBoundingClientRect(); return [e.id, r.x, r.y, r.width, r.height].join() }).join(' ')";
const WARM: [&str; 2] = ["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"];

#[test]
fn a_change_that_moves_no_box_lays_nothing_out() {
    // `content: attr()` makes the layout follow each change of an attribute in the page.
    for css in ["", ".r::before { content: attr(data-x) }"] {
        let mut p = steps(|| rows(200, css), &WARM);
        for e in ["window.out = document.createElement('div'), out.textContent = 'x'", "out.append('more'), out.className = 'r'", "r3.style.color = 'red'"].into_iter().take(if css.is_empty() { 3 } else { 2 }) {
            let before = layouts(&mut p);
            js(&mut p, e);
            let got = js(&mut p, READ);
            assert_eq!(layouts(&mut p), before, "{css}: {e}");
            fresh(&mut p);
            assert_eq!(got, js(&mut p, READ), "{css}: {e}");
            js(&mut p, "r1.firstChild.nodeValue += 'c'");
            js(&mut p, READ);
        }
        // The layout after it takes the kept results.
        js(&mut p, "out.remove(), out = document.createElement('p')");
        js(&mut p, READ);
        js(&mut p, "r9.firstChild.nodeValue = 'word '.repeat(50)");
        let got = js(&mut p, READ);
        assert!(reused(&mut p).is_some_and(|n| n > 500), "{css}");
        fresh(&mut p);
        assert_eq!(got, js(&mut p, READ), "{css}");
    }
}

/// The value of a control that takes the size of its text is not in the tree: no change names a box.
#[test]
fn a_control_with_another_value_gets_its_size() {
    steps(|| rows(20, "input, textarea { field-sizing: content; font: 20px monospace }"), &[
        "r2.innerHTML = '<input id=in>'", "r3.innerHTML = '<textarea id=ta></textarea>'", "document.getElementById('in').value = 'some long words'", "ta.value = 'one\\ntwo\\nthree'",
        "document.getElementById('in').value = ''", "ta.value = 'x'",
    ]);
}

#[test]
fn a_picture_that_no_marker_shows_keeps_the_layout() {
    let mut p = steps(|| rows(200, ".r { background: url(back.png); list-style: url(mark.png) inside } #r5 { display: list-item }"), &WARM);
    let mut arrives = |name: &str, more: u64| {
        let before = layouts(&mut p);
        p.browser().unwrap().document().borrow_mut().set_css_image(bare_css::urls::intern(name), bitmap(40, 30));
        let got = js(&mut p, READ);
        assert_eq!(layouts(&mut p) - before, more, "{name}");
        fresh(&mut p);
        assert_eq!(got, js(&mut p, READ), "{name}");
    };
    arrives("back.png", 0);
    arrives("mark.png", 1);
    // Another picture at the same address.
    arrives("mark.png", 1);
}

/// An item that is a list item only after its picture came.
#[test]
fn a_marker_that_comes_after_its_picture() {
    let mut p = steps(|| rows(20, ".r { list-style: url(late.png) inside }"), &WARM);
    p.browser().unwrap().document().borrow_mut().set_css_image(bare_css::urls::intern("late.png"), bitmap(40, 30));
    js(&mut p, "r4.style.display = 'list-item'");
    let got = js(&mut p, READ);
    fresh(&mut p);
    assert_eq!(got, js(&mut p, READ));
}

/// New rules give a new cascade, and a layout of the whole page. The change after it lays out its part only.
#[test]
fn the_layout_after_a_new_cascade_keeps_its_results() {
    let mut p = steps(|| rows(200, ""), &["document.head.append(Object.assign(document.createElement('style'), { textContent: '.r { padding: 1px } .r:nth-child(2n) { height: 40px }' }))"]);
    js(&mut p, "r1.firstChild.nodeValue = 'a'");
    js(&mut p, READ);
    assert!(reused(&mut p).is_some_and(|n| n > 500));
}
