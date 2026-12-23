//! The computed value of a gradient `background-image` (`docs/internal/design-css-gradients.md`).

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::eng_new::Peek;
use bare_html::tree;

fn computed(css: &str, src: &str) -> String {
    let html = format!("<style>{css}</style><body><div id=d></div></body>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    let v = b.run_script(&format!("var d = document.getElementById('d'); function bg() {{ return getComputedStyle(d).getPropertyValue('background-image') }} {src}")).expect("script");
    b.it.display(v)
}

#[test]
fn a_gradient_is_computed_with_pixels_and_the_color_of_the_element() {
    assert_eq!(
        computed("div { color: blue; font-size: 10px; background: repeating-linear-gradient(90deg, red 0 1em, currentcolor 1em calc(1em + 10px)) }", "bg()"),
        "repeating-linear-gradient(90deg, rgb(255, 0, 0) 0px, rgb(255, 0, 0) 10px, rgb(0, 0, 255) 10px, rgb(0, 0, 255) 20px)"
    );
}

#[test]
fn a_gradient_reads_var_and_changes_from_script() {
    let css = ":root { --a: red; --to: to right } div { background-image: linear-gradient(var(--to), var(--a), rgb(0 0 0 / 50%) 80%) }";
    assert_eq!(
        computed(css, "var a = bg(); d.style.setProperty('background-image', 'radial-gradient(circle at left, lime, blue)'); var b = bg(); d.style.setProperty('background-image', 'conic-gradient(from 90deg, red, blue 180deg)'); [a, b, bg()].join('|')"),
        "linear-gradient(90deg, rgb(255, 0, 0), rgba(0, 0, 0, 0.502) 80%)|radial-gradient(circle at 0% 50%, rgb(0, 255, 0), rgb(0, 0, 255))|conic-gradient(from 90deg, rgb(255, 0, 0), rgb(0, 0, 255) 180deg)"
    );
}
