//! The installed fonts, asked from `fontconfig` as Chrome on Linux asks (Skia, `SkFontConfigInterface_direct.cpp`, and Chromium,
//! `font_fallback_linux.cc`). The library is opened at run time on the first question. With no library, no question has an answer.
//!
//! The answers name a file and the number of the face in it. The caller keeps them: a question costs about 0.1 ms, and the first one 5 ms.

use crate::dl::Lib;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};

/// An installed face.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// The number of the face in a collection.
    pub index: u32,
    /// The weight as in CSS.
    pub weight: f32,
    pub italic: bool,
}

/// What a style asks for: the weight and the width (in percent) as in CSS, and italic.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    pub weight: f32,
    pub stretch: f32,
    pub italic: bool,
}

type P = *mut c_void;

#[repr(C)]
struct FontSet {
    nfont: c_int,
    sfont: c_int,
    fonts: *mut P,
}

/// The functions of the library that we call.
struct Fc {
    _lib: Lib,
    pattern_create: unsafe extern "C" fn() -> P,
    pattern_destroy: unsafe extern "C" fn(P),
    add_string: unsafe extern "C" fn(P, *const c_char, *const c_char) -> c_int,
    add_integer: unsafe extern "C" fn(P, *const c_char, c_int) -> c_int,
    add_bool: unsafe extern "C" fn(P, *const c_char, c_int) -> c_int,
    del: unsafe extern "C" fn(P, *const c_char) -> c_int,
    get_string: unsafe extern "C" fn(P, *const c_char, c_int, *mut *mut c_char) -> c_int,
    get_integer: unsafe extern "C" fn(P, *const c_char, c_int, *mut c_int) -> c_int,
    get_bool: unsafe extern "C" fn(P, *const c_char, c_int, *mut c_int) -> c_int,
    get_charset: unsafe extern "C" fn(P, *const c_char, c_int, *mut P) -> c_int,
    has_char: unsafe extern "C" fn(P, u32) -> c_int,
    substitute: unsafe extern "C" fn(P, P, c_int) -> c_int,
    defaults: unsafe extern "C" fn(P),
    font_match: unsafe extern "C" fn(P, P, *mut c_int) -> P,
    sort: unsafe extern "C" fn(P, P, c_int, *mut P, *mut c_int) -> *mut FontSet,
    set_destroy: unsafe extern "C" fn(*mut FontSet),
    list: unsafe extern "C" fn(P, P, P) -> *mut FontSet,
    objects_create: unsafe extern "C" fn() -> P,
    objects_add: unsafe extern "C" fn(P, *const c_char) -> c_int,
    objects_destroy: unsafe extern "C" fn(P),
    font_dirs: unsafe extern "C" fn(P) -> P,
    config_files: unsafe extern "C" fn(P) -> P,
    list_next: unsafe extern "C" fn(P) -> *const c_char,
    list_done: unsafe extern "C" fn(P),
}

/// The fonts in the order in which they are asked for a letter that no named font has. It is kept: `FcFontSort` reads all fonts.
struct Order(*mut FontSet);
// SAFETY: the set is read only under the lock of `STATE`.
unsafe impl Send for Order {}

static STATE: OnceLock<Option<(Fc, Mutex<[Option<Order>; 2]>)>> = OnceLock::new();

const FAMILY: &CStr = c"family";
const WEIGHT: &CStr = c"weight";
const WIDTH: &CStr = c"width";
const SLANT: &CStr = c"slant";
const SCALABLE: &CStr = c"scalable";
const FILE: &CStr = c"file";
const INDEX: &CStr = c"index";
const COLOR: &CStr = c"color";
const LANG: &CStr = c"lang";
const CHARSET: &CStr = c"charset";
const FULL_NAME: &CStr = c"fullname";
const POSTSCRIPT_NAME: &CStr = c"postscriptname";

/// CSS weights and widths, and the numbers of `fontconfig` for them.
const WEIGHTS: [(f32, f32); 12] = [(100.0, 0.0), (200.0, 40.0), (300.0, 50.0), (350.0, 55.0), (380.0, 75.0), (400.0, 80.0), (500.0, 100.0), (600.0, 180.0), (700.0, 200.0), (800.0, 205.0), (900.0, 210.0), (1000.0, 215.0)];

fn along(v: f32, from: impl Fn(usize) -> f32, to: impl Fn(usize) -> f32, n: usize) -> f32 {
    if v < from(0) {
        return to(0);
    }
    (0..n - 1).find(|&i| v < from(i + 1)).map_or(to(n - 1), |i| to(i) + (v - from(i)) * (to(i + 1) - to(i)) / (from(i + 1) - from(i)))
}

fn load() -> Option<(Fc, Mutex<[Option<Order>; 2]>)> {
    let lib = Lib::open("libfontconfig.so.1")?;
    macro_rules! f {
        ($name:literal) => {
            // SAFETY: the type of each field is the one of the function in `fontconfig.h`.
            unsafe { std::mem::transmute::<*mut c_void, _>(lib.sym($name)?) }
        };
    }
    let init: unsafe extern "C" fn() -> c_int = f!("FcInit");
    let fc = Fc {
        pattern_create: f!("FcPatternCreate"),
        pattern_destroy: f!("FcPatternDestroy"),
        add_string: f!("FcPatternAddString"),
        add_integer: f!("FcPatternAddInteger"),
        add_bool: f!("FcPatternAddBool"),
        del: f!("FcPatternDel"),
        get_string: f!("FcPatternGetString"),
        get_integer: f!("FcPatternGetInteger"),
        get_bool: f!("FcPatternGetBool"),
        get_charset: f!("FcPatternGetCharSet"),
        has_char: f!("FcCharSetHasChar"),
        substitute: f!("FcConfigSubstitute"),
        defaults: f!("FcDefaultSubstitute"),
        font_match: f!("FcFontMatch"),
        sort: f!("FcFontSort"),
        set_destroy: f!("FcFontSetDestroy"),
        list: f!("FcFontList"),
        objects_create: f!("FcObjectSetCreate"),
        objects_add: f!("FcObjectSetAdd"),
        objects_destroy: f!("FcObjectSetDestroy"),
        font_dirs: f!("FcConfigGetFontDirs"),
        config_files: f!("FcConfigGetConfigFiles"),
        list_next: f!("FcStrListNext"),
        list_done: f!("FcStrListDone"),
        _lib: lib,
    };
    // SAFETY: `FcInit` has no argument. 0 is a failure.
    (unsafe { init() } != 0).then(|| (fc, Mutex::new([None, None])))
}

/// The library, for one question at a time.
fn with<R>(f: impl FnOnce(&Fc, &mut [Option<Order>; 2]) -> Option<R>) -> Option<R> {
    let (fc, order) = STATE.get_or_init(load).as_ref()?;
    f(fc, &mut order.lock().unwrap_or_else(|e| e.into_inner()))
}

impl Fc {
    /// # Safety
    /// `p` is a live pattern.
    unsafe fn string(&self, p: P, name: &CStr, n: c_int) -> Option<String> {
        let mut s = null_mut();
        // SAFETY: the library writes a pointer to a string that lives as long as the pattern.
        unsafe { ((self.get_string)(p, name.as_ptr(), n, &mut s) == 0 && !s.is_null()).then(|| CStr::from_ptr(s).to_string_lossy().into_owned()) }
    }

    /// # Safety
    /// `p` is a live pattern.
    unsafe fn integer(&self, p: P, name: &CStr, missing: c_int) -> c_int {
        let mut n = 0;
        // SAFETY: as above.
        if unsafe { (self.get_integer)(p, name.as_ptr(), 0, &mut n) } == 0 { n } else { missing }
    }

    /// The face of a pattern, if its file can be read.
    ///
    /// # Safety
    /// `p` is a live pattern.
    unsafe fn found(&self, p: P) -> Option<Found> {
        // SAFETY: the pattern is live.
        unsafe {
            let path = PathBuf::from(self.string(p, FILE, 0)?);
            std::fs::File::open(&path).ok()?;
            Some(Found {
                path,
                index: self.integer(p, INDEX, 0) as u32 & 0xffff,
                weight: along(self.integer(p, WEIGHT, 80) as f32, |i| WEIGHTS[i].1, |i| WEIGHTS[i].0, WEIGHTS.len()).round(),
                italic: self.integer(p, SLANT, 0) != 0,
            })
        }
    }
}

/// Fonts with the same widths, which can stand for each other (the table of Skia).
fn same_widths(a: &str, b: &str) -> bool {
    const CLASSES: [&[&str]; 17] = [
        &["arial", "arimo", "liberation sans"],
        &["times new roman", "tinos", "liberation serif"],
        &["courier new", "cousine", "liberation mono"],
        &["symbol", "symbol neu"],
        &["ms pgothic", "ｍｓ ｐゴシック", "noto sans cjk jp", "ipapgothic", "motoyag04gothic"],
        &["ms gothic", "ｍｓ ゴシック", "noto sans mono cjk jp", "ipagothic", "motoyag04gothicmono"],
        &["ms pmincho", "ｍｓ ｐ明朝", "noto serif cjk jp", "ipapmincho", "motoyag04mincho"],
        &["ms mincho", "ｍｓ 明朝", "noto serif cjk jp", "ipamincho", "motoyag04minchomono"],
        &["simsun", "宋体", "noto serif cjk sc", "msung gb18030", "song asc"],
        &["nsimsun", "新宋体", "noto serif cjk sc", "msung gb18030", "n song asc"],
        &["simhei", "黑体", "noto sans cjk sc", "myingheigb18030", "myingheib5hk"],
        &["pmingliu", "新細明體", "noto serif cjk tc", "msung b5hk"],
        &["mingliu", "細明體", "noto serif cjk tc", "msung b5hk"],
        &["pmingliu_hkscs", "新細明體_hkscs", "noto serif cjk tc", "msung b5hk"],
        &["mingliu_hkscs", "細明體_hkscs", "noto serif cjk tc", "msung b5hk"],
        &["cambria", "caladea"],
        &["calibri", "carlito"],
    ];
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    CLASSES.iter().any(|c| c.contains(&&*a) && c.contains(&&*b))
}

/// The face for a family name, or `None` when `fontconfig` has nothing that stands for that name. Then the next name of the list has its turn.
pub fn find(family: &str, want: Want) -> Option<Found> {
    let name = CString::new(family).ok()?;
    with(|fc, _| {
        // SAFETY: each pattern is made here, used, and destroyed once. The strings outlive the calls, which copy them.
        unsafe {
            let p = (fc.pattern_create)();
            (fc.add_string)(p, FAMILY.as_ptr(), name.as_ptr());
            (fc.add_integer)(p, WEIGHT.as_ptr(), along(want.weight, |i| WEIGHTS[i].0, |i| WEIGHTS[i].1, WEIGHTS.len()) as c_int);
            (fc.add_integer)(p, WIDTH.as_ptr(), want.stretch as c_int);
            (fc.add_integer)(p, SLANT.as_ptr(), if want.italic { 100 } else { 0 });
            (fc.add_bool)(p, SCALABLE.as_ptr(), 1);
            (fc.add_string)(p, c"fontwrapper".as_ptr(), c"SFNT".as_ptr());
            (fc.substitute)(null_mut(), p, 0);
            (fc.defaults)(p);
            let after = fc.string(p, FAMILY, 0).unwrap_or_default();
            let mut result = 0;
            let m = (fc.font_match)(null_mut(), p, &mut result);
            let mut out = None;
            if !m.is_null() {
                let any = ["sans", "serif", "monospace"].iter().any(|f| family.eq_ignore_ascii_case(f));
                let good = any || (0..255).map_while(|n| fc.string(m, FAMILY, n)).any(|f| f.to_lowercase() == after.to_lowercase() || f.to_lowercase() == family.to_lowercase() || same_widths(family, &f));
                out = if good { fc.found(m) } else { None };
                (fc.pattern_destroy)(m);
            }
            (fc.pattern_destroy)(p);
            out
        }
    })
}

/// The first face, in the order of `fontconfig`, that has the letter. `color`: the first one of color pictures.
pub fn for_char(c: char, color: bool) -> Option<Found> {
    with(|fc, order| {
        // SAFETY: as in `find`. The set of `FcFontSort` stays for the life of the process, and its patterns with it.
        unsafe {
            let set = order[color as usize].get_or_insert_with(|| {
                let p = (fc.pattern_create)();
                (fc.add_bool)(p, SCALABLE.as_ptr(), 1);
                if color {
                    (fc.add_string)(p, LANG.as_ptr(), c"und-zsye".as_ptr());
                    (fc.add_bool)(p, COLOR.as_ptr(), 1);
                }
                (fc.substitute)(null_mut(), p, 0);
                (fc.defaults)(p);
                if !color {
                    (fc.del)(p, LANG.as_ptr());
                }
                let mut result = 0;
                let set = (fc.sort)(null_mut(), p, 0, null_mut(), &mut result);
                (fc.pattern_destroy)(p);
                Order(set)
            });
            if set.0.is_null() {
                return None;
            }
            let fonts = if (*set.0).nfont > 0 { std::slice::from_raw_parts((*set.0).fonts, (*set.0).nfont as usize) } else { &[] };
            fonts.iter().find_map(|&p| {
                let (mut scalable, mut chars) = (0, null_mut());
                let has = (fc.get_bool)(p, SCALABLE.as_ptr(), 0, &mut scalable) == 0 && scalable == 1 && (fc.get_charset)(p, CHARSET.as_ptr(), 0, &mut chars) == 0 && (fc.has_char)(chars, c as u32) != 0;
                let mut pictures = 0;
                let has = has && (!color || (fc.get_bool)(p, COLOR.as_ptr(), 0, &mut pictures) == 0 && pictures == 1);
                has.then(|| fc.found(p)).flatten()
            })
        }
    })
}

/// The folders of the fonts and the files of the settings that the library has read. While none of them changes, no answer changes.
pub fn sources() -> Option<Vec<PathBuf>> {
    with(|fc, _| {
        let mut out = Vec::new();
        for list in [fc.font_dirs, fc.config_files] {
            // SAFETY: each list is read to its end and destroyed once. A string is copied before the next call.
            unsafe {
                let list = list(null_mut());
                if list.is_null() {
                    return None;
                }
                loop {
                    let s = (fc.list_next)(list);
                    if s.is_null() {
                        break;
                    }
                    out.push(PathBuf::from(CStr::from_ptr(s).to_str().ok()?));
                }
                (fc.list_done)(list);
            }
        }
        Some(out)
    })
}

/// The face with this full name or PostScript name, for `local()`.
pub fn by_name(name: &str) -> Option<Found> {
    let name = CString::new(name).ok()?;
    with(|fc, _| {
        [POSTSCRIPT_NAME, FULL_NAME].into_iter().find_map(|field| {
            // SAFETY: as in `find`. The set and the list of fields are destroyed here.
            unsafe {
                let p = (fc.pattern_create)();
                (fc.add_string)(p, field.as_ptr(), name.as_ptr());
                (fc.add_bool)(p, SCALABLE.as_ptr(), 1);
                let fields = (fc.objects_create)();
                for f in [FILE, INDEX, WEIGHT, SLANT] {
                    (fc.objects_add)(fields, f.as_ptr());
                }
                let set = (fc.list)(null_mut(), p, fields);
                (fc.objects_destroy)(fields);
                (fc.pattern_destroy)(p);
                if set.is_null() {
                    return None;
                }
                let out = if (*set).nfont > 0 { fc.found(*(*set).fonts) } else { None };
                (fc.set_destroy)(set);
                out
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_go_both_ways() {
        let n = WEIGHTS.len();
        for w in [100.0, 350.0, 400.0, 650.0, 700.0, 1000.0] {
            let fc = along(w, |i| WEIGHTS[i].0, |i| WEIGHTS[i].1, n);
            assert_eq!(along(fc, |i| WEIGHTS[i].1, |i| WEIGHTS[i].0, n), w);
        }
        assert_eq!(along(400.0, |i| WEIGHTS[i].0, |i| WEIGHTS[i].1, n), 80.0);
    }

    #[test]
    fn a_name_that_no_font_has_finds_nothing() {
        assert_eq!(find("No Such Font 7f3a", Want { weight: 400.0, stretch: 100.0, italic: false }), None);
        assert_eq!(by_name("No Such Font 7f3a"), None);
        assert_eq!(for_char('\u{10ffff}', false), None);
    }
}
