//! The chains of installed fonts (`web::use_system`). The host here has three files of the tests, so no font of the machine is read. This is a
//! test binary of its own, because the installed fonts are on for the whole process.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_face::{Display, FontFace, Style};
use bare_css::font_set::{FontSet, Request, State, WebFace};
use bare_layout::face_tables::FaceTables;
use bare_layout::font::Face;
use bare_layout::web::{self, Installed, Pick, System};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

const LATO: &[u8] = include_bytes!("fonts/Lato-Regular-subset.ttf");
const ROBOTO: &[u8] = include_bytes!("fonts/Roboto-Regular-subset.ttf");
const FIRA: &[u8] = include_bytes!("fonts/FiraCode-var-subset.ttf");

/// `Times New Roman` is Lato, `Arial` is Roboto, and Fira Code has the letters that the two do not have.
struct Host {
    asked: Mutex<Vec<String>>,
}

fn face(bytes: &'static [u8]) -> Option<Arc<Installed>> {
    static ALL: OnceLock<Mutex<Vec<(usize, Arc<Installed>)>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Mutex::default).lock().unwrap();
    let key = bytes.as_ptr() as usize;
    if let Some((_, i)) = all.iter().find(|(k, _)| *k == key) {
        return Some(i.clone());
    }
    let face = FontFace { family: "".into(), style: Style::Normal, weight: (400.0, 400.0), stretch: (100.0, 100.0), ranges: Box::new([(0, 0x10ffff)]), display: Display::Auto, ascent: None, descent: None, line_gap: None, size_adjust: 100.0, sources: Box::new([]), sheet: 0 };
    let i = Arc::new(Installed { face: WebFace { face, state: State::Installed(bytes, 0), member: true }, tables: Arc::new(FaceTables::installed(bytes, 0, &[], &[]).unwrap()) });
    all.push((key, i.clone()));
    Some(i)
}

impl System for Host {
    fn generic(&self, name: &str) -> Option<&'static str> {
        match name {
            "serif" => Some("Times New Roman"),
            "sans-serif" => Some("Arial"),
            "cursive" => Some("Comic Sans MS"),
            _ => None,
        }
    }

    fn find(&self, family: &str, _: &Request) -> Option<Arc<Installed>> {
        self.asked.lock().unwrap().push(family.into());
        match family {
            "Times New Roman" => face(LATO),
            "Arial" => face(ROBOTO),
            _ => None,
        }
    }

    fn for_char(&self, c: char, _: bool) -> Option<Arc<Installed>> {
        (c == '\u{2192}').then(|| face(FIRA)).flatten()
    }
}

static HOST: Host = Host { asked: Mutex::new(Vec::new()) };

/// The file that draws `text` in a `p` with this style, and the names that the host was asked for.
fn drawn(style: &str, text: &str) -> (Vec<&'static str>, Vec<String>) {
    web::use_system(&HOST);
    HOST.asked.lock().unwrap().clear();
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><style>@font-face {{ font-family: Page; src: url(x) }} p {{ {style} }}</style><p>{text}</p>"));
    let viewport = (600.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(t) = source {
            rules.add(&mut doc, &t, Origin::Author);
        }
    }
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(FIRA)));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    fn last(doc: &bare_html::dom::Document, n: bare_html::dom::NodeId) -> bare_html::dom::NodeId {
        doc.children(n).filter(|&c| doc.children(c).next().is_some()).last().map_or(n, |c| last(doc, c))
    }
    let chain = Face::of(styles.style(last(&doc, doc.root())).unwrap()).chain().expect("a chain");
    let runs = web::run_list(chain, text);
    let files = runs.iter().map(|(_, pick)| match pick {
        Pick::Built => "built-in",
        Pick::Web(n) => web::instance_of(*n, |_, b| match b.len() {
            n if n == LATO.len() => "standard",
            n if n == ROBOTO.len() => "arial",
            _ => "fira",
        })
        .unwrap(),
    });
    let files = files.collect();
    web::install(None);
    (files, HOST.asked.lock().unwrap().clone())
}

/// One test: the list of questions belongs to the process.
#[test]
fn a_list_takes_the_first_installed_font_as_chrome_does() {
    // No `font-family`: the standard font.
    assert_eq!(drawn("", "Word").0, ["standard"]);
    assert_eq!(drawn("font-family: serif", "Word").0, ["standard"]);
    assert_eq!(drawn("font-family: sans-serif", "Word").0, ["arial"]);
    // A name with no font, and a generic name that Chrome has no font for, give the turn to the next one.
    let (files, asked) = drawn("font-family: Missing, ui-sans-serif, Arial, Later", "Word");
    assert_eq!((files, asked), (vec!["arial"], vec!["Missing".to_string(), "Arial".into()]), "a name after the font that has all letters is not asked");
    assert_eq!(drawn("font-family: Missing", "Word").0, ["standard"]);
    // A rule of the page comes before an installed font of the same name.
    assert_eq!(drawn("font-family: Page, Arial", "Word").0, ["fira"]);
    // A letter that no font of the list has.
    assert_eq!(drawn("font-family: Arial", "a \u{2192} b").0, ["arial", "fira", "arial"]);
    assert_eq!(drawn("font-family: Arial", "\u{4e00}").0, ["built-in"]);
}
