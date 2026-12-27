//! A CSS picture that arrives late, in a frame that is updated in place (`Browser::refresh`): the frame must equal one made from nothing.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use crate::browser_loader::PageConfig;
use bare_html::tree;
use bare_net::http::Client;

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(100_000.0).expect("clock");
    b.set_viewport(400.0, 300.0).expect("viewport");
    // The load ends: the pictures of the page are asked for (`Page::images_step`).
    b.run_page(PageConfig { url: "http://example.test/p".into(), client: Client::new(), limits: Default::default(), fetch: None });
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

/// The boxes and the pixels of the frame now.
fn snap(p: &mut Page) -> (String, Vec<u32>) {
    let boxes = {
        let f = p.frame_now().expect("a frame");
        f.layout.fragments.iter().map(|f| format!("{}:{:?}", f.node.index(), (f.rect.x, f.rect.y, f.rect.w, f.rect.h))).collect::<Vec<_>>().join(" ")
    };
    (boxes, p.paint().to_vec())
}

/// Compare the frame of `kept` with a frame that is made from nothing: (the boxes differ, the number of pixels that differ).
fn against_new(kept: &mut Page) -> (bool, usize) {
    let (a, ap) = snap(kept);
    kept.release_frame();
    let (b, bp) = snap(kept);
    (a != b, ap.iter().zip(&bp).filter(|(x, y)| x != y).count())
}

const LIST: &str = "<!doctype html><style>body { margin: 0 } li { list-style-image: url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='40' height='30'%3E%3C/svg%3E\"); list-style-position: inside }</style><ul><li id=l>marker</li></ul>";

/// Make the first frame (it asks for the picture), then let the picture arrive the way a window does: in `tick`.
fn arrive(p: &mut Page) {
    snap(p);
    for _ in 0..800 {
        p.tick();
        if p.images.done > 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the picture did not arrive");
}

/// The marker of a list item gets its size from `list-style-image` (`layout::boxes::marker_image`).
#[test]
fn a_list_picture_that_arrives_moves_the_text_after_its_marker_in_a_frame() {
    let mut p = page(LIST);
    arrive(&mut p);
    assert_eq!(against_new(&mut p), (false, 0));
}

/// The picture arrives, then a script edits the item with a change that moves no box (`edit`). `frame`: a frame is made between the two.
fn picture_then_edit(edit: &str, frame: bool) -> (bool, usize) {
    let mut p = page(LIST);
    arrive(&mut p);
    if frame {
        snap(&mut p);
    }
    p.browser().unwrap().run_script(&format!("(function () {{ var e = document.getElementById('l'); {edit} }})()")).expect("script");
    p.touched();
    against_new(&mut p)
}

#[test]
fn a_data_attribute_after_a_list_picture_that_arrived() {
    assert_eq!((picture_then_edit("e.dataset.x = '1'", false), picture_then_edit("e.dataset.x = '1'", true)), ((false, 0), (false, 0)));
}

#[test]
fn a_color_after_a_list_picture_that_arrived() {
    assert_eq!((picture_then_edit("e.style.color = 'red'", false), picture_then_edit("e.style.color = 'red'", true)), ((false, 0), (false, 0)));
}
