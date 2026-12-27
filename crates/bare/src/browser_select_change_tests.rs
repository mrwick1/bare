//! A change of a `<select>` (and of a checkbox) moves no box that the page did not change: the frame and the reads of a script keep the cascade
//! and the layout. The state of a select is outside the tree. The tests compare each page with a page that reads only at the end, so it makes
//! its cascade and its layout once from nothing.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 200_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.set_viewport(400.0, 300.0).expect("viewport");
    b.set_document_url("http://localhost/select.html").expect("url");
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn layouts(p: &mut Page) -> u64 {
    p.browser().unwrap().geometry_stats().layouts
}

const FORM: &str = "<form id=f><select id=s><option>one</option><option>two two two</option><option selected>three</option></select>\
<select id=m multiple><option>a</option><option>bb</option><option>ccc</option></select>\
<select id=z size=3><option>a</option><option>bb</option><option>ccc</option></select>\
<select id=fs class=fs><option>x</option><option>a much longer label</option><option>mid label</option></select>\
<input type=checkbox id=c><input id=t value=hi></form><div id=h class=h><select id=hs><option>p</option><option>q</option></select></div><p id=after>after</p>";

const CSS: &str = "body { margin: 0 } .fs { field-sizing: content } select:has(option:checked) { margin-left: 2px } .h:has(:checked) { height: 40px } option:checked { color: red } input:checked + select { width: 100px }";

fn doc(rows: usize) -> String {
    let list: String = (0..rows).map(|i| format!("<div>row {i}</div>")).collect();
    format!("<!doctype html><style>{CSS}</style>{FORM}{list}")
}

/// The page without the select that has the size of its text: a reset lays that one out again, as it must.
fn plain(rows: usize) -> String {
    doc(rows).replace(" class=fs", "")
}

/// The state of the selects as a script reads it. The rules of the selectedness run at the next call that reads a select, so both pages read it
/// after each edit: the time of the first read is not what the tests compare.
fn state(p: &mut Page) -> String {
    js(p, "[...document.querySelectorAll('select')].map(s => s.selectedIndex + '/' + s.value + '/' + s.selectedOptions.length).join(';')")
}

/// The reads that a script and the window show: the box of each element and the pixels.
fn look(p: &mut Page) -> (String, Vec<u32>) {
    let reads = js(p, "[...document.querySelectorAll('[id]')].map(e => { var r = e.getBoundingClientRect(); return e.id + ':' + [e.offsetWidth, e.offsetHeight, r.x, r.y, r.width, r.height, e.scrollHeight].join(',') }).join(';')");
    (reads, p.paint().to_vec())
}

#[test]
fn a_change_of_a_select_makes_no_layout() {
    big(|| {
        let mut p = page(&plain(300));
        js(&mut p, "document.body.offsetHeight");
        let before = layouts(&mut p);
        for edit in [
            "s.selectedIndex = 0",
            "s.selectedIndex = 0",
            "s.value = 'two two two'",
            "m.options[1].selected = true",
            "z.selectedIndex = 2",
            "c.checked = true",
            "f.reset()",
            "hs.selectedIndex = 1",
        ] {
            js(&mut p, &format!("{edit}; document.body.offsetHeight"));
        }
        assert_eq!(layouts(&mut p) - before, 0);
    });
}

#[test]
fn a_select_that_has_the_size_of_its_text_is_laid_out_again() {
    big(|| {
        let mut p = page(&doc(10));
        js(&mut p, "fs.selectedIndex = 0");
        let narrow: f64 = js(&mut p, "fs.offsetWidth").parse().unwrap();
        js(&mut p, "fs.selectedIndex = 1");
        let wide: f64 = js(&mut p, "fs.offsetWidth").parse().unwrap();
        assert!(wide > narrow + 20.0, "{narrow} {wide}");
        js(&mut p, "fs.selectedIndex = 0");
        assert_eq!(js(&mut p, "fs.offsetWidth").parse::<f64>().unwrap(), narrow);
        // A select with an auto width is as wide as its widest option, not as its chosen one.
        let auto: f64 = js(&mut p, "s.offsetWidth").parse().unwrap();
        js(&mut p, "s.selectedIndex = 0");
        assert_eq!(js(&mut p, "s.offsetWidth").parse::<f64>().unwrap(), auto);
    });
}

/// The window: a change of a select (or a checkbox) makes no new frame, and the next paint shows the new text of the select.
#[test]
fn a_change_of_a_select_makes_no_render_of_the_frame() {
    big(|| {
        let mut p = page(&plain(300));
        let blank = p.paint().to_vec();
        let renders = p.renders;
        for edit in ["s.selectedIndex = 0", "m.options[1].selected = true", "c.checked = true", "f.reset()", "hs.selectedIndex = 1"] {
            js(&mut p, &format!("{edit}; 1"));
            p.touched();
            p.paint();
        }
        assert_eq!(p.renders, renders);
        js(&mut p, "s.selectedIndex = 1; 1");
        p.touched();
        let shown = p.paint().to_vec();
        assert!(shown != blank);
        let mut fresh = page(&plain(300));
        js(&mut fresh, "s.selectedIndex = 0; m.options[1].selected = true; c.checked = true; f.reset(); hs.selectedIndex = 1; s.selectedIndex = 1; 1");
        assert!(fresh.paint() == shown);
    });
}

/// The layout of a read is kept across a form state that a selector reads: a rule on `:checked` or `:placeholder-shown` still moves the box.
#[test]
fn a_form_state_that_a_rule_reads_moves_the_box() {
    big(|| {
        let html = "<!doctype html><style>body { margin: 0 } div { height: 10px } input:checked + div { height: 80px } input:placeholder-shown + b { display: block; height: 30px } \
            #sel:has(option:checked) { height: 9px }</style><input type=checkbox id=c><div id=d>box</div><input id=t placeholder=p><b id=b>b</b>\
            <select id=sel><option>a</option><option>b</option></select><p id=after>after</p>";
        let mut p = page(html);
        let read = |p: &mut Page| js(p, "[d, b, after].map(e => e.offsetHeight + '@' + e.getBoundingClientRect().y).join()");
        let first = read(&mut p);
        let mut done = String::new();
        for edit in ["c.checked = true", "t.value = 'x'", "c.checked = false", "t.value = ''", "sel.selectedIndex = 1", "c.click()"] {
            js(&mut p, &format!("{edit}; 1"));
            let kept = read(&mut p);
            done += &format!("{edit}; ");
            let mut fresh = page(html);
            js(&mut fresh, &format!("{done} 1"));
            assert_eq!(kept, read(&mut fresh), "{done}");
        }
        assert_ne!(first, read(&mut p));
    });
}

/// A change to the value that it has moves nothing: not the revision, so a cache of the page stays.
#[test]
fn a_change_to_the_same_value_moves_nothing() {
    big(|| {
        let mut p = page(&doc(10));
        js(&mut p, "s.selectedIndex");
        let rev = |p: &mut Page| p.browser().unwrap().dom.doc.borrow().revision();
        let at = rev(&mut p);
        js(&mut p, "s.selectedIndex = 2; s.value = 'three'; s.options[2].selected = true; m.options[0].selected = false; z.selectedIndex = -1; z.value = 'nope'");
        assert_eq!(rev(&mut p), at);
        js(&mut p, "s.selectedIndex = 1");
        assert!(rev(&mut p) > at);
    });
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

fn edit(rng: &mut Rng) -> String {
    let id = ["s", "m", "z", "fs", "hs"][rng.next(5)];
    let i = rng.next(4);
    match rng.next(16) {
        0 | 1 => format!("{id}.selectedIndex = {i} - 1"),
        2 => format!("{id}.value = ['a', 'q', 'bb', 'three', 'x', 'nope'][{i}]"),
        3 | 4 => format!("if ({id}.options[{i}]) {id}.options[{i}].selected = {}", rng.next(2) == 0),
        5 => "f.reset()".into(),
        6 => format!("c.checked = {}", rng.next(2) == 0),
        7 => format!("{id}.add(new Option('added option ' + {i} + 'x'.repeat({i} * 7)))"),
        8 => format!("if ({id}.options.length > 1) {id}.remove(0)"),
        9 => format!("if ({id}.options[{i}]) {id}.options[{i}].toggleAttribute('selected')"),
        10 => format!("{id}.multiple = {}", rng.next(2) == 0),
        11 => format!("{id}.size = {i}"),
        12 => format!("{id}.classList.toggle('fs')"),
        13 => format!("if ({id}.options[{i}]) {id}.options[{i}].disabled = {}", rng.next(2) == 0),
        14 => format!("t.value = 'v' + {i}"),
        _ => format!("if ({id}.options[{i}]) {id}.options[{i}].text = 'renamed ' + {i}"),
    }
}

#[test]
fn random_edits_look_as_a_page_that_reads_once() {
    big(|| {
        let mut bad = Vec::new();
        for seed in 0..12u64 {
            let mut rng = Rng(seed * 7919 + 1);
            let edits: Vec<String> = (0..16).map(|_| edit(&mut rng)).collect();
            let mut kept = page(&doc(20));
            look(&mut kept);
            for (n, e) in edits.iter().enumerate() {
                js(&mut kept, &format!("{e}; 1"));
                kept.touched();
                let chosen = state(&mut kept);
                let (reads, pixels) = look(&mut kept);
                let mut fresh = page(&doc(20));
                for e in &edits[..=n] {
                    js(&mut fresh, &format!("{e}; 1"));
                    state(&mut fresh);
                }
                let (want, shown) = look(&mut fresh);
                let same = (chosen == state(&mut fresh), reads == want, pixels == shown);
                if same != (true, true, true) {
                    bad.push(format!("seed {seed}, edit {n} ({e}): state, reads, pixels equal: {same:?}"));
                    break;
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    });
}

/// The text of a control is not in the key of the kept layout either: a text box that a script grows to its `scrollHeight`, and one with
/// `field-sizing: content`, still follow each new text.
#[test]
fn a_text_box_follows_its_text() {
    big(|| {
        let html = "<!doctype html><style>textarea { width: 200px; height: 20px } .auto { field-sizing: content; height: auto }</style>\
            <textarea id=a></textarea><textarea id=b class=auto></textarea><input id=d class=auto><p id=after>after</p>";
        let read = |p: &mut Page| js(p, "[a, b, d, after].map(e => [e.offsetWidth, e.offsetHeight, e.scrollWidth, e.scrollHeight, e.scrollTop, e.getBoundingClientRect().y].join()).join(';')");
        let mut kept = page(html);
        let (mut done, mut seen) = (String::new(), vec![read(&mut kept)]);
        for edit in [
            r"a.value = '1\n2\n3\n4\n5'",
            "a.style.height = a.scrollHeight + 'px'",
            r"a.value = '1\n2'",
            "a.style.height = '1px'; a.style.height = a.scrollHeight + 'px'",
            r"b.value = '1\n2\n3\n4'",
            "b.value = '1'",
            "d.value = 'x'.repeat(60)",
            "d.value = 'x'",
        ] {
            js(&mut kept, &format!("{edit}; 1"));
            let got = read(&mut kept);
            done += &format!("{edit}; ");
            let mut fresh = page(html);
            js(&mut fresh, &format!("{done} 1"));
            assert_eq!(got, read(&mut fresh), "{done}");
            // Less text in a tall box moves no size: the next edit makes the box small.
            assert!(seen.last() != Some(&got) || edit.ends_with(r"2'"), "{edit} must show");
            seen.push(got);
        }
    });
}
