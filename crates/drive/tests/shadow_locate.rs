//! The agent reaches elements inside shadow trees: a role, label or text locator and a CSS selector find a control of a component, a click on it
//! runs the listeners of the component (the event crosses the shadow root), and the text of the component counts for its host.

mod common;

use bare_drive::run::{Options, Redactor, run};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::Duration;

const PAGE: &str = r#"<!doctype html><title>Shadow</title>
<x-menu id="m" style="display:block"></x-menu>
<div id="out">idle</div>
<script>
var r = document.getElementById('m').attachShadow({mode: 'open'});
r.innerHTML = '<button id="b" type="button">Open menu</button><label for="cb">Agree</label><input id="cb" type="checkbox"><input id="nm" aria-label="Your name"><div id="inner"><x-deep></x-deep></div>';
var d = r.querySelector('x-deep').attachShadow({mode: 'open'});
d.innerHTML = '<button type="button">Deep button</button>';
r.getElementById('b').addEventListener('click', function (e) { document.getElementById('out').textContent = 'clicked ' + e.target.id; });
d.querySelector('button').addEventListener('click', function () { document.getElementById('out').textContent = 'deep'; });
document.getElementById('m').addEventListener('click', function (e) { document.getElementById('out').dataset.host = e.target.id; });
</script>"#;

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", PAGE.as_bytes().to_vec())
}

fn run_steps(steps: &str) {
    let origin = common::serve_route(route);
    let src = format!("open {origin}/\n{steps}");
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

#[test]
fn a_role_locator_clicks_a_button_inside_a_component() {
    run_steps("click role=button name=\"Open menu\"\nexpect css=\"#out\" text=\"clicked b\"\nexpect css=\"#out\" count 1\n");
}

#[test]
fn a_css_locator_reaches_into_open_and_nested_trees() {
    run_steps("expect css=\"#b\" visible\nclick css=\"#b\"\nexpect css=\"#out\" text=\"clicked b\"\nclick role=button name=\"Deep button\"\nexpect css=\"#out\" text=\"deep\"\n");
}

#[test]
fn a_label_locator_and_a_text_locator_work_inside_a_component() {
    run_steps("check label=\"Agree\"\nexpect css=\"#cb\" checked\ntype label=\"Your name\" \"Ada\"\nexpect css=\"#nm\" value=\"Ada\"\nclick text=\"Open menu\"\nexpect css=\"#out\" text=\"clicked b\"\n");
}
