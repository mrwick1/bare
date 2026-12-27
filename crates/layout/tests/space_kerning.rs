//! A font can kern a space with the letter next to it. The numbers are those of Chrome 159: the place of the picture after the text, or the
//! width of the box.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_layout::web;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("fonts/Lato-Regular-subset.ttf");

fn check(html: &str, want: f32) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><style>@font-face {{ font-family: Page; src: url(x) }} body {{ margin: 0; font: 40px Page }} div {{ width: 200px }} img {{ width: 7px; height: 1px }}</style>{html}"));
    let viewport = (600.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(t) = source {
            rules.add(&mut doc, &t, Origin::Author);
        }
    }
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(LATO)));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    web::install(None);
    let named = |tag: &str| layout.fragments.iter().find(|f| doc.is_html(f.node, tag)).map(|f| f.rect);
    let got = named("img").map_or_else(|| named("div").unwrap().w, |r| r.x);
    assert!((got - want).abs() < 0.02, "{html:?}: {got}, and {want} in Chrome");
}

#[test]
fn a_space_that_is_not_shown_has_no_kerning() {
    check("<div>Yo<img></div>", 43.265625);
    check("<div>\n   Yo<img></div>", 43.265625);
    check("<div>relate the Yo<img></div>", 43.265625);
    check("<div>relate the Yo To<img></div>", 93.734375);
    check("<div style='width:max-content'> Yo T</div>", 75.921875);
    check("<div style='width:min-content'>T Yo</div>", 43.265625);
}

#[test]
fn a_newline_is_kerned_as_a_space() {
    check("<div>T Yo<img></div>", 74.375);
    check("<div>T\nYo<img></div>", 74.375);
    check("<div style='width:max-content'>T\nYo </div>", 74.375);
    check("<div style='text-transform:uppercase'>\n yo t\n yo<img></div>", 151.0625);
}

#[test]
fn kept_spaces_are_kerned() {
    check("<div style='white-space:pre'>  Yo<img></div>", 62.1875);
    check("<div>o <a>Yo</a><img></div>", 74.640625);
}

#[test]
fn small_capitals_have_a_whole_size_and_kerning() {
    let caps = |kind: &str, size: &str, text: &str, want: f32| check(&format!("<div style='width:max-content;white-space:pre;font-size:{size};font-variant-caps:{kind}'>{text}</div>"), want);
    caps("small-caps", "22.4px", "To", 26.03125);
    caps("small-caps", "22.4px", "relate", 55.875);
    caps("small-caps", "22.4px", "Yo a To. 12 -a(b)", 158.609375);
    caps("all-small-caps", "22.4px", "To", 22.265625);
    caps("all-small-caps", "22.4px", "Yo a To. 12 -a(b)", 129.796875);
    caps("all-small-caps", "15px", "Yo a 12", 41.515625);
    caps("unicase", "22.4px", "Yo a To 12", 86.328125);
}
