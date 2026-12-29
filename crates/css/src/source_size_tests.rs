use crate::source_size::{candidates, pick, size};

const VIEW: (f32, f32) = (1280.0, 800.0);

fn urls(s: &str) -> Vec<(&str, Option<f32>, f32)> {
    candidates(s).iter().map(|c| (c.url, c.width, c.density)).collect()
}

#[test]
fn a_srcset_gives_its_files() {
    assert_eq!(urls("a.png, b.png 2x,c.png 1.5x"), [("a.png", None, 1.0), ("b.png", None, 2.0), ("c.png", None, 1.5)]);
    assert_eq!(urls("\n a.png 480w,\n b.png 960w 540h ,"), [("a.png", Some(480.0), 1.0), ("b.png", Some(960.0), 1.0)]);
    // A comma inside a URL, and one at its end.
    assert_eq!(urls("/w_100,h_50/a.png 1x, data:image/png;base64,AA== 2x"), [("/w_100,h_50/a.png", None, 1.0), ("data:image/png;base64,AA==", None, 2.0)]);
    assert_eq!(urls("a.png, b.png,, c.png"), [("a.png", None, 1.0), ("b.png", None, 1.0), ("c.png", None, 1.0)]);
    // Not valid: a unit that is not known, two of a kind, a zero width, both kinds, a height alone, a function.
    assert_eq!(urls("a 2q, b 1x 2x, c 0w, d 100w 2x, e 50h, f calc(1x, 2x), g -1x, h x, i 1.5w, ok 3x"), [("ok", None, 3.0)]);
    assert_eq!(urls(""), []);
    assert_eq!(urls(" , ,"), []);
    // The last byte of a descriptor can be a part of a letter.
    assert_eq!(urls("a 1é, b"), [("b", None, 1.0)]);
}

#[test]
fn sizes_gives_the_first_entry_that_matches() {
    for (sizes, want) in [
        ("", 1280.0),
        ("50vw", 640.0),
        ("(max-width: 600px) 100vw, (max-width: 1300px) 400px, 200px", 400.0),
        ("(max-width: 600px) 100vw, 20em", 320.0),
        ("calc(100vw - 80px)", 1200.0),
        ("(min-width: 1000px) calc((100vw - 80px) / 3), 100vw", 400.0),
        ("min(50vw, 300px)", 300.0),
        ("auto, (max-width: 2000px) 500px, 100vw", 500.0),
        ("auto", 1280.0),
        ("-5px, 300px", 300.0),
        ("50%, 300px", 300.0),
        ("nonsense, 300px", 300.0),
        ("not (min-width: 900px) 100px, 200px", 200.0),
        ("screen and (min-width: 9px) 100px, 200px", 200.0),
        ("0", 0.0),
        ("(min-width: 1px) and (max-width: 9999px) 10vw", 128.0),
    ] {
        assert_eq!(size(sizes, VIEW), want, "{sizes}");
    }
}

#[test]
fn the_file_fits_the_width_and_the_screen() {
    let set = "s.png 320w, m.png 640w, l.png 1280w, x.png 2560w";
    let at = |sizes, screen| pick(set, Some(sizes), Some("src.png"), VIEW, screen).unwrap();
    assert_eq!(at("320px", 1.0), ("s.png", 1.0));
    assert_eq!(at("320px", 2.0), ("m.png", 2.0));
    assert_eq!(at("330px", 1.0).0, "m.png", "a file that is too small is not taken on a plain screen");
    assert_eq!(at("100vw", 1.0).0, "l.png");
    assert_eq!(at("100vw", 3.0).0, "x.png", "the largest one, when none is large enough");
    // Between 1 and 2 the middle is at 1.41.
    assert_eq!((at("320px", 1.4).0, at("320px", 1.5).0), ("s.png", "m.png"));
    // `src` counts as 1x, but not with widths, and not beside a 1x file.
    assert_eq!(pick("b.png 2x", None, Some("a.png"), VIEW, 1.0), Some(("a.png", 1.0)));
    assert_eq!(pick("b.png 2x", None, Some("a.png"), VIEW, 2.0), Some(("b.png", 2.0)));
    assert_eq!(pick("b.png", None, Some("a.png"), VIEW, 1.0), Some(("b.png", 1.0)));
    assert_eq!(pick("b.png 100w", None, Some("a.png"), VIEW, 1.0).unwrap().0, "b.png");
    assert_eq!(pick("b 9q", None, Some("a.png"), VIEW, 1.0), Some(("a.png", 1.0)));
    assert_eq!(pick("b 9q", None, None, VIEW, 1.0), None);
}
