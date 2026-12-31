//! A custom element that is defined and a new shadow root: the next read styles and lays out only what they reach.

use crate::browser_kept_read_tests::{reused, rows, steps};
use crate::browser_layout_damage_tests::js;
use crate::page::Page;

/// How many cascades of the whole page ran.
fn computes(p: &mut Page) -> u64 {
    p.browser().unwrap().computed_stats().computes
}

const WARM: [&str; 2] = ["r1.firstChild.nodeValue = 'a'", "r1.firstChild.nodeValue = 'b'"];

#[test]
fn a_custom_element_and_a_shadow_root_restyle_no_other_part() {
    let mut p = steps(|| rows(200, ""), &WARM);
    let before = computes(&mut p);
    for (i, e) in [
        "r5.innerHTML = '<x-a>light</x-a>'",
        "customElements.define('x-a', class extends HTMLElement { constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<p>shadow <slot></slot></p>' } })",
        "r6.appendChild(document.createElement('x-a')).textContent = 'more'",
        "r7.appendChild(document.createElement('div')).attachShadow({ mode: 'open' }).textContent = 'other'",
    ]
    .iter()
    .enumerate()
    {
        js(&mut p, &format!("(function () {{ {e} }})()"));
        js(&mut p, "u.offsetHeight + getComputedStyle(r9).color");
        assert_eq!(computes(&mut p), before, "a cascade of the whole page after edit {i}");
        assert!(reused(&mut p).is_some_and(|n| n > 500), "edit {i}: {:?} fragments come from the last layout", reused(&mut p));
    }
}

#[test]
fn a_read_after_a_custom_element_or_a_shadow_root_is_right() {
    let define = "customElements.define('x-a', class extends HTMLElement { constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<style>:host { display: block; padding: 7px } b { font-size: 30px }</style><b>in</b><slot></slot>' } })";
    for (css, edits) in [
        ("x-a:not(:defined) { display: none } x-a:defined + span { padding-left: 50px }", &["r3.innerHTML = '<x-a>one <i>two</i></x-a><span>x</span>'", "r4.innerHTML = '<x-a></x-a>'", define, "r5.innerHTML = '<x-a>late</x-a>'"][..]),
        (".r:has(:defined) { margin-top: 3px } .r:has(x-a:not(:defined)) { height: 90px }", &["r3.innerHTML = '<x-a>one</x-a>'", define]),
        // The light children go, and come back with a slot.
        ("span { display: block; height: 30px }", &["r3.attachShadow({ mode: 'open' })", "r3.shadowRoot.innerHTML = 'a <slot></slot>'", "r3.shadowRoot.innerHTML = ''", "r4.attachShadow({ mode: 'open' }).innerHTML = '<div style=\"height: 5px\"></div>'"]),
        // A host that joins the page later, and a tree with a sheet.
        ("", &["window.h = document.createElement('div'); h.attachShadow({ mode: 'open' }).innerHTML = '<style>p { margin: 40px }</style><p>p</p>'", "r8.appendChild(h)", "h.remove()", "u.insertBefore(h, r2)"]),
        (
            "x-s:state(big) { display: block; height: 70px } x-s:state(big) ~ span { font-size: 40px }",
            &["customElements.define('x-s', class extends HTMLElement { constructor() { super(); this.i = this.attachInternals() } })", "r3.innerHTML = '<x-s>s</x-s><span>x</span>'", "r3.firstChild.i.states.add('big')", "r3.firstChild.i.states.delete('big')"],
        ),
        ("dialog { height: 50px } dialog:modal { height: 90px }", &["r3.innerHTML = '<dialog id=d>text</dialog>'", "d.show()", "d.close()", "d.showModal()", "d.close()"]),
    ] {
        let all: Vec<&str> = WARM.iter().chain(edits).copied().collect();
        steps(|| rows(30, css), &all);
    }
}
