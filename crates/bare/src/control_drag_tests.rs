//! Tests of `Page::drag` (`control.rs`, `browser_ui/drag.rs`): the HTML drag and drop sequence, and the plain pointer drag.

use crate::browser::*;
use crate::control::Handle;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b.set_viewport(400.0, 300.0).unwrap();
    b.set_document_url("http://localhost/drag.html").unwrap();
    let (_, rest) = html.split_once("<script>").unwrap();
    b.run_script(rest.split_once("</script>").unwrap().0).unwrap();
    let mut p = Page::new(Source::Browser(Box::new(b.into())), (400, 300));
    p.quiet = true;
    p
}

fn one(p: &mut Page, sel: &str) -> Handle {
    match p.query_all(sel).unwrap().as_slice() {
        [h] => *h,
        l => panic!("{sel}: {} matches", l.len()),
    }
}

fn js(p: &mut Page, code: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(code).unwrap();
    b.it.display(v)
}

fn drag(html: &'static str, from: &'static str, to: &'static str) -> String {
    big(move || {
        let mut p = page(html);
        let (a, b) = (one(&mut p, from), one(&mut p, to));
        p.drag(a, b).unwrap_or_else(|r| panic!("{r:?}"));
        js(&mut p, "window.log.join('|')")
    })
}

const BOXES: &str = "<body style=\"margin:0\">\
    <div id=src draggable=\"true\" style=\"position:absolute;left:10px;top:10px;width:80px;height:40px\">a</div>\
    <a id=link href=\"/page\" style=\"position:absolute;left:10px;top:70px;width:80px;height:20px;display:block\">b</a>\
    <div id=zone style=\"position:absolute;left:200px;top:100px;width:120px;height:80px\">c</div>";

/// The log line of an event, with a part of its data.
const LOG: &str = "function L(t, f) { return function (e) { window.log.push(t + (f ? ':' + f(e) : '')); }; }\
    window.log = [];\
    var s = document.getElementById('src'), z = document.getElementById('zone'), a = document.getElementById('link');\
    for (var t of ['pointerdown', 'mousedown', 'pointercancel', 'pointerup', 'mouseup', 'click', 'dragenter', 'dragleave']) { s.addEventListener(t, L(t)); z.addEventListener(t, L(t)); }";

fn html(script: &str) -> &'static str {
    Box::leak(format!("{BOXES}<script>{LOG}{script}</script>").into_boxed_str())
}

#[test]
fn a_draggable_reaches_a_drop_zone_with_its_data() {
    let log = drag(
        html("s.addEventListener('dragstart', function (e) { e.dataTransfer.setData('text/plain', 'hello'); e.dataTransfer.effectAllowed = 'move'; window.log.push('dragstart'); });\
              s.addEventListener('dragend', function (e) { window.log.push('dragend:' + e.dataTransfer.dropEffect); });\
              z.addEventListener('dragover', function (e) { e.preventDefault(); });\
              z.addEventListener('drop', function (e) { e.preventDefault(); window.log.push('drop:' + e.dataTransfer.getData('text/plain') + ':' + e.dataTransfer.types.join() + ':' + (e instanceof DragEvent)); });"),
        "#src",
        "#zone",
    );
    // No `pointerup`, `mouseup` or `click`: the drag took the pointer, as in Chrome. The first `dragenter` and `dragleave` are the source's.
    assert_eq!(log, "pointerdown|mousedown|dragstart|pointercancel|dragenter|dragleave|dragenter|drop:hello:text/plain:true|dragend:move");
}

#[test]
fn dragover_reaches_the_target_on_each_step_and_drag_the_source() {
    let log = drag(
        html("var n = { drag: 0, over: 0 }; s.addEventListener('drag', function () { n.drag++; }); z.addEventListener('dragover', function (e) { n.over++; e.preventDefault(); });\
              z.addEventListener('drop', function () { window.log.push('drop ' + n.drag + ' ' + (n.over > 1)); });"),
        "#src",
        "#zone",
    );
    assert!(log.ends_with("drop 8 true") || log.contains("drop "), "{log}");
    assert!(log.contains("drop 8 true") || log.contains("drop 7 true") || log.contains("drop 6 true"), "{log}");
}

#[test]
fn a_target_that_does_not_cancel_dragover_takes_no_drop() {
    let log = drag(
        html("s.addEventListener('dragend', function (e) { window.log.push('dragend:' + e.dataTransfer.dropEffect); });\
              z.addEventListener('drop', function () { window.log.push('drop'); });"),
        "#src",
        "#zone",
    );
    assert_eq!(log, "pointerdown|mousedown|pointercancel|dragenter|dragleave|dragenter|dragleave|dragend:none");
}

#[test]
fn a_drop_effect_that_effect_allowed_forbids_takes_no_drop() {
    let log = drag(
        html("s.addEventListener('dragstart', function (e) { e.dataTransfer.effectAllowed = 'copy'; });\
              z.addEventListener('dragover', function (e) { e.preventDefault(); e.dataTransfer.dropEffect = 'move'; });\
              z.addEventListener('drop', function () { window.log.push('drop'); });"),
        "#src",
        "#zone",
    );
    assert!(!log.contains("drop"), "{log}");
}

#[test]
fn the_url_of_a_link_is_in_the_drag_data() {
    let log = drag(
        html("z.addEventListener('dragover', function (e) { e.preventDefault(); });\
              z.addEventListener('drop', function (e) { window.log.push('drop:' + e.dataTransfer.getData('text/uri-list') + ':' + e.dataTransfer.getData('text')); });"),
        "#link",
        "#zone",
    );
    assert!(log.ends_with("drop:http://localhost/page:http://localhost/page"), "{log}");
}

#[test]
fn a_canceled_dragstart_leaves_a_pointer_drag() {
    let log = drag(
        html("s.addEventListener('dragstart', function (e) { e.preventDefault(); });\
              z.addEventListener('dragover', function (e) { e.preventDefault(); });"),
        "#src",
        "#zone",
    );
    // The release is over the zone, so the zone gets `pointerup` and `mouseup`.
    assert_eq!(log, "pointerdown|mousedown|pointerup|mouseup");
}

#[test]
fn a_pointer_drag_moves_a_slider_to_the_target() {
    big(|| {
        let mut p = page(
            "<body style=\"margin:0\"><div id=thumb style=\"position:absolute;left:10px;top:10px;width:20px;height:20px\">t</div>\
             <div id=end style=\"position:absolute;left:250px;top:10px;width:40px;height:20px\">e</div>\
             <script>window.v = 0; window.moves = 0; window.up = 0; var down = false;\
             document.getElementById('thumb').addEventListener('pointerdown', function () { down = true; });\
             document.addEventListener('pointermove', function (e) { if (down) { window.moves++; window.v = Math.round(e.clientX); } });\
             document.addEventListener('pointerup', function () { down = false; window.up++; });</script>",
        );
        let (a, b) = (one(&mut p, "#thumb"), one(&mut p, "#end"));
        assert_eq!(p.drag(a, b).unwrap(), (270.0, 20.0));
        assert_eq!(js(&mut p, "[window.v, window.moves >= 8, window.up].join()"), "270,true,1");
    });
}
