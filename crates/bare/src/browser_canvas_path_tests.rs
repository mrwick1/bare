//! Tests of the paths of a canvas 2D context: `beginPath`, `moveTo`, `lineTo`, `closePath`, `rect`, the curves, `fill` and `stroke`
//! draw pixels. The expected pixels are written by hand: `#` for the color, `.` for clear, `?` for a pixel covered in part.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}", b.it.get_str(v, "name")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn browser(page: &str) -> Browser {
    Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

/// The rows of the canvas `#c` read with `getImageData`: `#` for the opaque color `#122e31`, `.` for clear, `?` for another color.
fn rows(b: &mut Browser) -> Vec<String> {
    let v = js(
        b,
        "(() => { var c = document.getElementById('c'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data, r = [];
            for (var y = 0; y < c.height; y++) { var s = ''; for (var x = 0; x < c.width; x++) { var i = (y * c.width + x) * 4;
            s += d[i + 3] == 0 ? '.' : d[i] == 18 && d[i + 1] == 46 && d[i + 2] == 49 && d[i + 3] == 255 ? '#' : '?'; } r.push(s); }
            return r.join(','); })()",
    );
    v.split(',').map(String::from).collect()
}

const SETUP: &str = "var x = document.getElementById('c').getContext('2d'); x.fillStyle = x.strokeStyle = '#122e31';";

#[test]
fn a_stroked_line_paints_pixels() {
    let mut b = browser("<canvas id=c width=50 height=50></canvas>");
    b.run_script("var x = document.getElementById('c').getContext('2d'); x.strokeStyle = '#f00'; x.lineWidth = 4;
        x.beginPath(); x.moveTo(5, 5); x.lineTo(45, 45); x.stroke()").unwrap();
    let n = js(&mut b, "(() => { var d = x.getImageData(0, 0, 50, 50).data, n = 0; for (var i = 3; i < d.length; i += 4) n += d[i] > 0; return n; })()");
    assert!(n.parse::<u32>().is_ok_and(|n| n > 150), "{n} pixels");
    assert_eq!(js(&mut b, "Array.from(x.getImageData(25, 25, 1, 1).data).join()"), "255,0,0,255");
    assert_eq!(js(&mut b, "x.getImageData(45, 5, 1, 1).data[3]"), "0");
}

#[test]
fn line_caps_and_joins() {
    // Butt caps end at the points. A miter join fills the outer corner.
    let mut b = browser("<canvas id=c width=7 height=6></canvas>");
    b.run_script(&format!("{SETUP} x.lineWidth = 2; x.moveTo(1, 2); x.lineTo(5, 2); x.lineTo(5, 6); x.stroke()")).unwrap();
    assert_eq!(rows(&mut b), [".......", ".#####.", ".#####.", "....##.", "....##.", "....##."]);
    // A square cap goes on by half the width. A new path does not draw the old one again.
    b.run_script("x.clearRect(0, 0, 7, 6); x.beginPath(); x.lineCap = 'square'; x.moveTo(2, 3); x.lineTo(4, 3); x.stroke()").unwrap();
    assert_eq!(rows(&mut b), [".......", ".......", ".####..", ".####..", ".......", "......."]);
}

#[test]
fn fill_closes_each_subpath() {
    let mut b = browser("<canvas id=c width=6 height=5></canvas>");
    b.run_script(&format!("{SETUP} x.moveTo(1, 1); x.lineTo(3, 1); x.lineTo(3, 3); x.lineTo(1, 3); x.rect(4, 0, 1, 5); x.fill()")).unwrap();
    assert_eq!(rows(&mut b), ["....#.", ".##.#.", ".##.#.", "....#.", "....#."]);
    // closePath draws the last side of a stroke.
    b.run_script("x.clearRect(0, 0, 6, 5); x.beginPath(); x.lineWidth = 1; x.moveTo(0.5, 0.5); x.lineTo(4.5, 0.5); x.lineTo(4.5, 3.5);
        x.lineTo(0.5, 3.5); x.closePath(); x.stroke()").unwrap();
    assert_eq!(rows(&mut b), ["#####.", "#...#.", "#...#.", "#####.", "......"]);
}

#[test]
fn arcs_and_curves_draw() {
    let mut b = browser("<canvas id=c width=9 height=9></canvas>");
    b.run_script(&format!("{SETUP} x.arc(4.5, 4.5, 4, 0, 2 * Math.PI); x.fill()")).unwrap();
    let r = rows(&mut b);
    assert_eq!((&r[4][..], &r[0][4..5], &r[0][0..1]), ("?#######?", "?", "."));
    b.run_script("x.clearRect(0, 0, 9, 9); x.beginPath(); x.moveTo(0, 8); x.quadraticCurveTo(4, 0, 8, 8); x.bezierCurveTo(8, 8, 0, 8, 0, 8); x.fill()").unwrap();
    let r = rows(&mut b);
    assert_eq!((&r[7][3..6], &r[0][..]), ("###", "........."));
    // A negative radius throws.
    assert_eq!(js(&mut b, "x.arc(0, 0, -1, 0, 1)"), "throw:IndexSizeError");
}
