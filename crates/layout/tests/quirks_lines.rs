//! The heights of lines in quirks mode and limited quirks mode, as in Chrome 159: a line has no strut.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

const LIMITED: &str = "<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.0 Transitional//EN' 'x'>";

/// The heights of the boxes with the class `t`, in the order of the page.
fn heights(doctype: &str, html: &str) -> Vec<f32> {
    let mut doc = bare_html::tree::parse(&format!("{doctype}<html><head></head><body>{html}"));
    let mut rules = RuleSet::new((1280.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body{font:16px Arial} .p{line-height:12px} .b{line-height:40px}", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (1280.0, 600.0));
    let class = doc.find_atom("class").unwrap();
    layout.fragments.iter().filter(|f| matches!(f.kind, bare_layout::fragment::Kind::Box)).filter(|f| doc.attr(f.node, class).is_some_and(|c| c.starts_with('t'))).map(|f| f.rect.h).collect()
}

#[test]
fn only_what_is_on_a_line_gives_it_a_height() {
    for (html, quirks, standard) in [
        ("<div class='t b'><span class=p>a</span></div>", 12.0, 40.0),
        ("<div class='t b'> <span class=p>a </span> </div>", 12.0, 40.0),
        ("<div class='t b'><span class=p>a</span> <span class=p>b</span></div>", 40.0, 40.0),
        ("<div class='t b'><span class=p>a</span><br>x</div>", 52.0, 80.0),
        ("<div class='t b'><br></div>", 40.0, 40.0),
        ("<div class='t b'><span class=p><br></span></div>", 12.0, 40.0),
        ("<div class='t b'><span class=p>a<br></span></div>", 12.0, 40.0),
        ("<div class='t b'><span style='background:red'></span><span class=p>a</span></div>", 12.0, 40.0),
        ("<div class='t b'><span class=p style='vertical-align:top'>a</span></div>", 12.0, 40.0),
        ("<div class='t p'><span class=b style='border:1px solid'></span></div>", 40.0, 40.0),
        ("<div class='t b'><span style='display:inline-block;width:9px;height:10px'></span></div>", 10.0, 40.0),
        ("<ul><li class='t b'><span class=p>a</span></ul>", 40.0, 40.0),
    ] {
        assert_eq!(heights("", html), [quirks], "no doctype: {html}");
        assert_eq!(heights(LIMITED, html), [quirks], "limited: {html}");
        assert_eq!(heights("<!DOCTYPE html>", html), [standard], "standard: {html}");
    }
}

#[test]
fn a_table_stays_in_a_paragraph_only_with_no_doctype() {
    let html = "<p class='t p'>x<table class='t' cellspacing=0><tr><td style='padding:0;height:20px'></td></tr></table>";
    assert_eq!(heights("", html), [32.0, 20.0]);
    assert_eq!(heights(LIMITED, html), [12.0, 20.0]);
}
