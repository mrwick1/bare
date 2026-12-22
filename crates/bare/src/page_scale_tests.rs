//! A window page at a device scale (`App::scale`, `docs/internal/design-hidpi.md`): the viewport is in CSS pixels, and the frame
//! fills the buffer in device pixels.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::{App, Control};

const HTML: &str = "<style>body { margin: 0 }</style><div style='width: 100vw; height: 20px; background: #f00'></div>\
    <div style='position: absolute; left: 10px; top: 30px; width: 50px; height: 50px; background: #00f'></div>";

/// The frame of `HTML` in a window of `dev` device pixels at `scale`.
fn frame(dev: (u32, u32), scale: f32) -> Vec<u32> {
    let b = Browser::new(tree::parse(HTML), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let mut p = Page::new(Source::Browser(Box::new(b.into())), (1, 1));
    p.scale(scale);
    p.resize(dev.0, dev.1);
    let mut out = vec![0; dev.0 as usize * dev.1 as usize];
    assert!(p.frame(&mut Control::default(), &mut out));
    out
}

fn at(px: &[u32], w: u32, x: u32, y: u32) -> u32 {
    px[(y * w + x) as usize] & 0xff_ffff
}

#[test]
fn scale_two_lays_out_in_css_pixels_and_fills_the_buffer() {
    let px = frame((400, 300), 2.0);
    // `100vw` is 200 CSS pixels: the whole 400 device pixels. 20 CSS pixels high: 40 device rows.
    assert_eq!(at(&px, 400, 399, 39), 0xff0000);
    assert_eq!(at(&px, 400, 399, 40), 0xffffff);
    // The blue box: CSS 10 to 60 across, 30 to 80 down.
    assert_eq!(at(&px, 400, 20, 60), 0x0000ff);
    assert_eq!(at(&px, 400, 119, 159), 0x0000ff);
    assert_eq!(at(&px, 400, 120, 160), 0xffffff);
}

#[test]
fn scale_one_and_a_half_rounds_the_viewport() {
    // 301 / 1.5 = 200.67: a viewport of 201 CSS pixels, so `100vw` covers the buffer.
    let px = frame((301, 150), 1.5);
    assert_eq!(at(&px, 301, 300, 29), 0xff0000);
    assert_eq!(at(&px, 301, 300, 30), 0xffffff);
    assert_eq!(at(&px, 301, 15, 45), 0x0000ff);
}
