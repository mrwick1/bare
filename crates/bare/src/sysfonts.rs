//! The installed fonts for layout and paint (`bare_layout::web::System`): `bare_os::fonts` gives the file for a name or a letter, the file is mapped,
//! and its tables are made once for the process. All pages share them, and nothing is dropped: a process sees few different fonts.
//!
//! A program calls `start` before its first page. The library and its tests do not, so their pixels do not depend on the machine.
//! `BARE_FONTS=builtin` keeps the built-in fonts in a program too.

use crate::font_answers::Answers;
use bare_css::font_face::{Display, FontFace, Style};
use bare_css::font_set::{Request, State, WebFace};
use bare_layout::face_tables::FaceTables;
use bare_layout::web::{Installed, System};
use bare_os::fonts::{self, Found, Want};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

type Answer = Option<Arc<Installed>>;
/// The name in lowercase, the weight, the width, and italic.
type Asked = (Box<str>, u32, u32, bool);

#[derive(Default)]
struct Host {
    names: Mutex<HashMap<Asked, Answer>>,
    chars: Mutex<HashMap<(char, bool), Answer>>,
    /// By file and place in the file.
    faces: Mutex<HashMap<(PathBuf, u32), Answer>>,
    /// The answers of the system to this process and to the ones before it.
    answers: Mutex<Answers>,
}

static HOST: LazyLock<Host> = LazyLock::new(Host::default);

/// Use the installed fonts in this process.
pub fn start() {
    if std::env::var_os("BARE_FONTS").is_none_or(|v| v != "builtin") {
        *HOST.answers.lock().unwrap_or_else(|e| e.into_inner()) = Answers::at(bare_os::cache_dir().map(|d| d.join("fonts.txt")));
        bare_layout::web::use_system(&*HOST);
    }
}

/// The answer of `map`, or of `ask` the first time.
fn once<K: std::hash::Hash + Eq>(map: &Mutex<HashMap<K, Answer>>, key: K, ask: impl FnOnce(&K) -> Answer) -> Answer {
    // The lock stays while we ask: two pages with the same question read the file once.
    let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(a) = map.get(&key) {
        return a.clone();
    }
    let a = ask(&key);
    map.insert(key, a.clone());
    a
}

impl Host {
    /// The face for a question: the kept answer, or else the one of the system.
    fn ask(&self, question: &str, ask: impl FnOnce() -> Option<Found>) -> Answer {
        let found = self.answers.lock().unwrap_or_else(|e| e.into_inner()).get(question, fonts::sources, ask)?;
        once(&self.faces, (found.path.clone(), found.index), |_| open(&found))
    }
}

impl System for Host {
    fn generic(&self, name: &str) -> Option<&'static str> {
        fonts::generic(name)
    }

    fn find(&self, family: &str, want: &Request) -> Answer {
        let italic = !matches!(want.style, Style::Normal);
        let key = (family.to_lowercase().into(), want.weight.to_bits(), want.stretch.to_bits(), italic);
        once(&self.names, key, |(name, ..)| self.ask(&format!("family {} {} {italic} {name}", want.weight, want.stretch), || fonts::find(family, Want { weight: want.weight, stretch: want.stretch, italic })))
    }

    fn for_char(&self, c: char, color: bool) -> Answer {
        once(&self.chars, (c, color), |_| self.ask(&format!("letter {:x} {color}", c as u32), || fonts::for_char(c, color)))
    }
}

/// Map the file of a face and read its tables. `None` when the shaper cannot read it.
fn open(found: &Found) -> Answer {
    let bytes = bare_os::pages::file(&found.path).ok()?;
    // A panic in the font code loses the face, not the page.
    std::panic::catch_unwind(|| {
        let tt = ttf_parser::Face::parse(bytes, found.index).ok()?;
        // A variable font serves each weight and width of its axes.
        let axis = |tag: &[u8; 4], fixed: f32| tt.variation_axes().into_iter().find(|a| a.tag.to_bytes() == *tag).map_or((fixed, fixed), |a| (a.min_value, a.max_value));
        // Chrome on macOS moves the lines of these three apart, to the heights of the fonts of Windows that pages are made for.
        let taller = cfg!(target_os = "macos") && ["Times.ttc", "Helvetica.ttc", "Courier.ttc"].iter().any(|n| found.path.ends_with(n));
        let (up, down) = (f32::from(tt.ascender()), f32::from(tt.descender()));
        let ascent = taller.then(|| (up + 0.15 * (up - down)) / f32::from(tt.units_per_em()) * 100.0);
        let face = FontFace {
            family: "".into(),
            style: if found.italic { Style::Italic } else { Style::Normal },
            weight: axis(b"wght", found.weight),
            stretch: axis(b"wdth", 100.0),
            ranges: Box::new([(0, 0x10ffff)]),
            display: Display::Auto,
            ascent,
            descent: None,
            line_gap: None,
            size_adjust: 100.0,
            sources: Box::new([]),
            sheet: 0,
        };
        let tables = Arc::new(FaceTables::installed(bytes, found.index, &[], &[]).ok()?);
        Some(Arc::new(Installed { face: WebFace { face, state: State::Installed(bytes, found.index), member: true }, tables }))
    })
    .ok()
    .flatten()
}

/// The installed font with this full name or PostScript name, for `local()`.
pub(crate) fn local(name: &str) -> Option<crate::fonts::Loaded> {
    let i = HOST.ask(&format!("name {name}"), || fonts::by_name(name))?;
    Some((i.face.state.clone(), i.tables.clone()))
}
