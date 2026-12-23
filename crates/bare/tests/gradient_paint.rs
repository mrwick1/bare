//! `bare --paint` of `tools/fixtures/gradient/page.html`: one box of each gradient kind, with colors at known points.

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const LIME: [u8; 3] = [0, 255, 0];
const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

#[test]
fn every_gradient_kind_has_its_colors_in_the_png() {
    let page = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/gradient/page.html");
    let out = std::env::temp_dir().join(format!("bare-gradient-{}.png", std::process::id()));
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare")).arg(format!("--paint={}", out.display())).arg(page).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let png = bare_image::decode(&std::fs::read(&out).unwrap()).unwrap();
    std::fs::remove_file(out).unwrap();
    // The place in the page, and the color there. The box of a kind is 100 by 100.
    for (x, y, want) in [
        // linear: the color at the pixel center, `(x + 0.5) / 100` of the way from red to blue.
        (0, 50, [254, 0, 1]),
        (49, 50, [129, 0, 126]),
        (99, 50, [1, 0, 254]),
        // repeating linear: 10 px stripes.
        (109, 5, RED),
        (110, 5, BLUE),
        (120, 95, RED),
        // radial: a circle of 25 px at (250, 50).
        (250, 50, RED),
        (273, 50, RED),
        (276, 50, BLUE),
        (250, 10, BLUE),
        // repeating radial: 10 px rings around (350, 50).
        (355, 50, RED),
        (365, 50, BLUE),
        (375, 50, RED),
        (350, 65, BLUE),
        // conic: a quarter for each color, clockwise from the top.
        (475, 25, RED),
        (475, 75, LIME),
        (425, 75, BLUE),
        (425, 25, BLACK),
        // repeating conic: eighths, at 22, 68, 112 and 158 degrees.
        (565, 12, RED),
        (587, 35, BLUE),
        (587, 65, RED),
        (565, 87, BLUE),
        // Outside the boxes.
        (600, 50, WHITE),
        (50, 100, WHITE),
    ] {
        let p = png.pixels[y * png.width as usize + x];
        let got = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
        assert!(got.iter().zip(want).all(|(&a, b)| a.abs_diff(b) <= 2), "({x}, {y}): {got:?}, not {want:?}");
    }
}
