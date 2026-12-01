//! A `<label>` without `for` names the first labelable element inside it (HTML "labeled control"). A custom checkbox (a button with
//! `role=checkbox`) next to a hidden native input gets the label, so `check label="..."` finds it. A label around a field and a
//! button names the field only.

mod common;

use bare_drive::run::{Options, Redactor, run};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::Duration;

const PAGE: &str = r#"<!doctype html><title>Labels</title>
<label><button type="button" role="checkbox" aria-checked="false" id="remember"></button><input type="checkbox" aria-hidden="true" tabindex="-1" style="position: absolute; opacity: 0; pointer-events: none">Remember me</label>
<label>Nick <input id="nick"> <button type="button">Clear</button></label>
<script>
document.getElementById('remember').addEventListener('click', function () {
  this.setAttribute('aria-checked', String(this.getAttribute('aria-checked') !== 'true'));
});
</script>"#;

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", PAGE.as_bytes().to_vec())
}

#[test]
fn a_wrapping_label_names_its_first_labelable_element() {
    let origin = common::serve_route(route);
    let src = format!(
        "open {origin}/\ncheck label=\"Remember me\"\nexpect css=\"#remember\" checked\nexpect label=\"Remember me\" checked\ntype label~\"Nick\" \"x\"\nexpect css=\"#nick\" value=\"x\"\n"
    );
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut red = Redactor::default();
            let steps = parse(&src, &HashMap::new()).unwrap();
            let opt = Options { size: (800, 600), timeout: Duration::from_millis(1500), out: None, window: false, progress: false };
            let rep = run(&steps, &opt, &mut red);
            assert!(rep.ok, "{}", rep.json(&red));
        })
        .unwrap()
        .join()
        .unwrap();
}
