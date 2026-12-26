//! The name of a control (`<label for>`, wrapping `<label>`, `aria-labelledby`) and the folded link runs of the outline. These tests
//! pin the names that the id maps of `locate::Cx` must give, in the order of the document.

mod common;

use bare::page::Page;
use bare_drive::snap::{self, Mode, Refs};
use std::time::Duration;

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let body: &'static str = match target {
        "/dup" => r#"<!doctype html><title>t</title><body><span id=n>First</span><span id=n>Second</span><input id=a aria-labelledby="n"><input id=a><label for=a>One</label><label for=a>Two</label>
<label for=a>Three <input id=w></label><label for=w>Outer</label><label for="">Empty</label><input id=""><input aria-labelledby="missing n nope"><input aria-labelledby="missing"><button id=bt>Go</button><label for=bt>Press</label>"#,
        "/wrap" => r#"<!doctype html><title>t</title><body><label for=x>Named <input id=y></label><label for=y>Other</label><input id=x><label>Plain <input id=z> <input id=q></label>"#,
        "/shadow" => r#"<!doctype html><title>t</title><body><label for=f>Light</label><input id=f><x-a id=h></x-a><script>
var r = document.getElementById('h').attachShadow({mode: 'open'});
r.innerHTML = '<label for="f">Shadow</label><input id="f"><span id="s">InShadow</span><input aria-labelledby="s">';
var d = document.createElement('div'); d.innerHTML = '<label for="g">Detached</label><input id="g">'; window.d = d;</script><input id=g>"#,
        "/links" => r#"<!doctype html><title>t</title><body><a href=/1>L1</a><a href=/2>L2</a><a href=/3>L3</a><a href=/4>L4</a><a href=/5>L5</a><a href=/6>L6</a><a href=/7>L7</a><a href=/8>L8</a><a href=/9>L9</a><a href=/10>L10</a><button>B</button><a href=/1>M1</a><a href=/2>M2</a>
<ul><li><a href=/1>N1</a><a href=/2>N2</a><a href=/3>N3</a><a href=/4>N4</a><a href=/5>N5</a><a href=/6>N6</a><a href=/7>N7</a><a href=/8>N8</a><a href=/9>N9</a></ul>"#,
        "/nav" => r#"<!doctype html><title>t</title><body><nav><a href=/1>L1</a><a href=/2>L2</a><a href=/3>L3</a><a href=/4>L4</a><a href=/5>L5</a><a href=/6>L6</a><a href=/7>L7</a><a href=/8>L8</a><a href=/9>L9</a></nav>"#,
        "/chg" => r#"<!doctype html><title>t</title><body><span id=s>Old</span><label for=f>Lab</label><input id=f aria-labelledby=s><a href=/1>L1</a><a href=/2>L2</a><a href=/3>L3</a><a href=/4>L4</a><a id=m href=/5>L5</a><a href=/6>L6</a><a href=/7>L7</a><a href=/8>L8</a><a href=/9>L9</a><a href=/10>L10</a>"#,
        _ => "",
    };
    (200, "text/html", body.as_bytes().to_vec())
}

fn run(path: &'static str, f: impl FnOnce(&mut Page, &mut Refs) -> String + Send + 'static) -> String {
    let origin = common::serve_route(route);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut p = Page::open(&format!("{origin}{path}"), (800, 600)).unwrap();
            let _ = p.wait_load(Duration::from_secs(5));
            f(&mut p, &mut Refs::default())
        })
        .unwrap()
        .join()
        .unwrap()
}

fn shot(path: &'static str, mode: Mode) -> String {
    run(path, move |p, r| snap::snapshot(p, r, mode, None, 0, 100_000, false).unwrap())
}

/// The snapshot without the parts that change between runs: the port, the document number and the numbers of the refs (they count up
/// over all the pages of the test process).
fn plain(s: &str) -> String {
    let mut out = String::new();
    for l in s.lines().filter(|l| !l.starts_with("url: ") && !l.starts_with("doc: ")) {
        let c: Vec<char> = l.chars().collect();
        let mut i = 0;
        while i < c.len() {
            out.push(c[i]);
            if i + 1 < c.len() && c[i + 1] == 'e' && (c[i] == '[' || c[i] == '=') && c.get(i + 2).is_some_and(char::is_ascii_digit) {
                out.push('e');
                i += 2;
                while c.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
        out.push('\n');
    }
    out
}

#[test]
fn duplicate_ids_and_two_labels_keep_document_order() {
    let s = shot("/dup", Mode::All);
    assert_eq!(plain(&s), include_str!("snap_names_dup.txt"), "{s}");
}

#[test]
fn a_wrapping_label_with_for_and_a_plain_wrapper() {
    let s = shot("/wrap", Mode::All);
    assert_eq!(plain(&s), include_str!("snap_names_wrap.txt"), "{s}");
}

#[test]
fn labels_of_a_shadow_root_stay_in_it() {
    let s = shot("/shadow", Mode::All);
    assert_eq!(plain(&s), include_str!("snap_names_shadow.txt"), "{s}");
}

#[test]
fn a_run_of_links_folds_only_with_a_root_above_it() {
    let s = shot("/links", Mode::Interactive) + "\n--\n" + &shot("/nav", Mode::Interactive) + "\n--\n" + &shot("/links", Mode::All);
    assert_eq!(plain(&s), include_str!("snap_names_links.txt"), "{s}");
}

#[test]
fn a_name_that_changes_between_two_snapshots_is_read_again() {
    let s = run("/chg", |p, r| {
        let a = snap::snapshot(p, r, Mode::All, None, 0, 100_000, false).unwrap();
        p.browser().unwrap().run_script("document.getElementById('s').textContent='New'; document.getElementById('m').textContent='Changed'").unwrap();
        let b = snap::snapshot(p, r, Mode::All, None, 0, 100_000, true).unwrap();
        format!("{a}\n--\n{b}")
    });
    assert_eq!(plain(&s), include_str!("snap_names_chg.txt"), "{s}");
}
