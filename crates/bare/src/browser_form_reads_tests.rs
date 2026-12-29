//! `labels` and `form.checkValidity()` on a page with many controls (`browser_controls.rs`).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(body: &str, max_steps: u64, src: &str) -> String {
    let doc = tree::parse(&format!("<!doctype html><body>{body}</body>"));
    let mut b = Browser::new(doc, BrowserLimits::default(), EvalLimits { max_steps, ..Default::default() }, HeapLimits::default()).expect("browser");
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("{e:?}"),
    }
}

#[test]
fn labels_does_not_walk_the_page_for_each_label() {
    let body: String = (0..2000).map(|i| format!("<label for=i{i}>l</label><input id=i{i}>")).collect();
    assert_eq!(js(&body, 1_000_000, "var l = document.getElementById('i1990').labels; l.length + l[0].htmlFor"), "1i1990");
}

#[test]
fn a_control_with_a_form_attribute_does_not_walk_the_page() {
    let body: String = (0..2000).map(|i| format!("<label for=i{i}>l</label><input id=i{i} form=f>")).collect();
    let src = "let n = 0; for (const l of document.querySelectorAll('label')) n += l.control.form == f; n + ' ' + f.checkValidity()";
    assert_eq!(js(&format!("{body}<form id=f></form>"), 3_000_000, src), "2000 true");
}

/// A small random page: labels with a `for`, labels around a control, IDs that are used twice, radio groups of two forms and of none.
const RANDOM: &str = r#"
    let seed = 7, bad = [], labeled = 0, missing = 0;
    const rnd = n => { seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5; return (seed >>> 0) % n; };
    for (let round = 0; round < 40; round++) {
        document.body.innerHTML = '<form id=F></form><form id=G></form><div id=D></div>';
        const at = [F, G, D];
        for (let i = 0; i < 30; i++) {
            const e = document.createElement(['label', 'label', 'input', 'input', 'input', 'div', 'button'][rnd(7)]);
            if (e.localName == 'label') { if (rnd(2)) e.htmlFor = ['a', 'b', 'c', ''][rnd(4)]; }
            else if (rnd(2)) e.id = ['a', 'b', 'c'][rnd(3)];
            if (e.localName == 'input') {
                e.type = ['radio', 'radio', 'radio', 'text', 'hidden'][rnd(5)];
                if (rnd(5)) e.name = ['x', 'y'][rnd(2)];
                if (!rnd(3)) e.required = true;
                if (!rnd(4)) e.disabled = true;
                if (!rnd(4)) e.setAttribute('form', ['F', 'G', 'none'][rnd(3)]);
            }
            at[rnd(at.length)].append(e);
            if (e.localName != 'input' && e.localName != 'button') at.push(e);
            if (e.type == 'radio' && !rnd(4)) e.checked = true;
        }
        const labels = [...document.querySelectorAll('label')];
        for (const c of document.querySelectorAll('input, button')) {
            const want = labels.filter(l => l.control === c);
            const got = c.labels === null ? [] : [...c.labels];
            if (got.length != want.length || got.some((l, i) => l !== want[i])) bad.push('labels ' + round);
            labeled += got.length;
        }
        for (const f of [F, G]) {
            // Each control alone walks the page for its group.
            const want = [...document.querySelectorAll('input')].filter(c => c.form === f && c.willValidate && !c.validity.valid);
            const got = [];
            const see = e => got.push(e.target);
            document.addEventListener('invalid', see, true);
            const ok = f.checkValidity();
            document.removeEventListener('invalid', see, true);
            if (ok != (want.length == 0) || got.length != want.length || got.some((c, i) => c !== want[i])) bad.push('validity ' + round);
            missing += got.length;
        }
    }
    bad.length ? bad.join() : labeled > 100 && missing > 50 ? 'ok' : labeled + ' ' + missing
"#;

#[test]
fn random_pages_give_the_labels_and_the_invalid_controls_of_each_control_alone() {
    assert_eq!(js("", 500_000_000, RANDOM), "ok");
}

#[test]
fn a_form_with_many_radio_buttons_checks_each_group_once() {
    let body: String = (0..300).map(|i| format!("<input type=radio name=r{} required>", i / 3)).collect();
    // The last group has no checked button.
    let src = "for (const r of document.querySelectorAll('input:nth-child(3n)')) r.checked = r.name != 'r99'; let n = 0; f.addEventListener('invalid', () => n++, true); f.checkValidity() + ' ' + n";
    assert_eq!(js(&format!("<form id=f>{body}</form>"), 50_000_000, src), "false 3");
}
