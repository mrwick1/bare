//! The rest of `String` and `String.prototype`: `raw`, `fromCodePoint`, `normalize`, the locale case methods, `isWellFormed`,
//! `toWellFormed`. (`match`, `matchAll` and `search` are in `bi_string_regexp.rs`.)
//! `normalize` uses the Unicode data in `bare-unicode`.
use crate::lazy::{Ent, m};
use crate::bi_array::len_of;
use crate::builtins::arg;
use crate::interp_rt::{ErrKind, Key, R, Realm};
use crate::string::Chars;
use crate::value::Value;

impl Realm {
    pub(crate) fn install_string_more(&mut self) {
        let proto = self.string_proto;
        let c = self.global_string_ctor();
        static STRING_STATICS_MORE: &[Ent] = &[m("raw", 1, raw), m("fromCodePoint", 1, from_code_point)];
        self.lazy_table(c, STRING_STATICS_MORE);
        static STRING_PROTO_MORE: &[Ent] = &[
            m("normalize", 0, normalize),
            m("toLocaleLowerCase", 0, to_locale_lower),
            m("toLocaleUpperCase", 0, to_locale_upper),
            m("isWellFormed", 0, is_well_formed),
            m("toWellFormed", 0, to_well_formed),
            m("match", 1, crate::bi_string_regexp::match_),
            m("matchAll", 1, crate::bi_string_regexp::match_all),
            m("search", 1, crate::bi_string_regexp::search),
        ];
        self.lazy_table(proto, STRING_PROTO_MORE);
    }

    /// The `String` constructor (the global).
    fn global_string_ctor(&mut self) -> crate::object::Obj {
        let k = self.intern("String");
        let g = self.global;
        let v = self.get_prop(g.value(), Key::Name(k)).expect("String is installed");
        Realm::obj(v).expect("a function")
    }

    /// `RequireObjectCoercible(this)` and `ToString`, for the methods below.
    fn coerce_this(&mut self, this: Value, name: &str) -> R<crate::string::Str> {
        if this.is_undefined() || this.is_null() {
            return self.type_error(&format!("String.prototype.{name} called on null or undefined"));
        }
        self.to_str(this)
    }
}

/// `String.raw(template, ...substitutions)`.
fn raw(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let cooked = arg(args, 0);
    if cooked.is_undefined() || cooked.is_null() {
        return rt.type_error("String.raw called on undefined or null");
    }
    let raw = rt.get_named(cooked, "raw")?;
    if raw.is_undefined() || raw.is_null() {
        return rt.type_error("String.raw needs a template object with a raw property");
    }
    let len = len_of(rt, raw)?;
    let mut out: Vec<u16> = Vec::new();
    let mut i = 0.0;
    while i < len {
        let seg = rt.get_prop(raw, Key::Idx(i as u32))?;
        let seg = rt.to_str(seg)?;
        rt.push_units(&mut out, seg);
        if i + 1.0 == len {
            break;
        }
        if let Some(&sub) = args.get(i as usize + 1) {
            let s = rt.to_str(sub)?;
            rt.push_units(&mut out, s);
        }
        i += 1.0;
    }
    Ok(rt.make_units(&out))
}

fn from_code_point(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let mut out: Vec<u16> = Vec::with_capacity(args.len());
    for &a in args {
        let n = rt.to_number(a)?;
        if n.fract() != 0.0 || !(0.0..=1114111.0).contains(&n) {
            return Err(rt.error(ErrKind::Range, "invalid code point"));
        }
        let c = n as u32;
        if c < 0x10000 {
            out.push(c as u16);
        } else {
            let c = c - 0x10000;
            out.push(0xd800 + (c >> 10) as u16);
            out.push(0xdc00 + (c & 0x3ff) as u16);
        }
    }
    Ok(rt.make_units(&out))
}

fn normalize(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.coerce_this(this, "normalize")?;
    let form = if arg(args, 0).is_undefined() {
        "NFC".to_string()
    } else {
        let f = rt.to_str(args[0])?;
        rt.text(f)
    };
    let known = |u: u16| match form.as_str() {
        "NFC" => nfc_stays(u),
        "NFD" => u < 0xC0,
        "NFKC" | "NFKD" => u < 0xA0,
        _ => false,
    };
    let s = rt.flat(s);
    let same = match s.chars().expect("a flat string") {
        Chars::One(b) => b.iter().all(|&c| known(c as u16)),
        Chars::Two(u) => u.iter().all(|&c| known(c)),
    };
    if same && matches!(form.as_str(), "NFC" | "NFD" | "NFKC" | "NFKD") {
        return Ok(s.value());
    }
    let src = rt.units(s);
    let out = match form.as_str() {
        "NFC" => normalize_units(&src, true),
        "NFD" => normalize_units(&src, false),
        "NFKC" => normalize_segments(&src, 0xA0, bare_unicode::nfkc),
        "NFKD" => normalize_segments(&src, 0xA0, bare_unicode::nfkd),
        _ => return Err(rt.error(ErrKind::Range, "the normalization form must be one of NFC, NFD, NFKC, NFKD")),
    };
    if out == src { Ok(s.value()) } else { Ok(rt.make_units(&out)) }
}

/// Is `u` a character that NFC never changes, alone or after any other? The common letters of most pages: Latin, Cyrillic without its marks,
/// kana, the usual Chinese characters and Hangul syllables. A combining mark or a jamo is not here, so a text of these only stays as it is.
pub(crate) fn nfc_stays(u: u16) -> bool {
    matches!(u, 0..=0x2FF | 0x400..=0x482 | 0x2010..=0x2027 | 0x3001..=0x3029 | 0x3041..=0x3096 | 0x30A0..=0x30FE | 0x4E00..=0x9FFF | 0xAC00..=0xD7A3)
}

/// NFC or NFD of the units `src`. A run of well-formed text is normalized; a lone surrogate stays as it is.
pub(crate) fn normalize_units(src: &[u16], nfc: bool) -> Vec<u16> {
    if nfc {
        normalize_segments(src, 0x300, bare_unicode::nfc)
    } else {
        normalize_segments(src, 0xC0, bare_unicode::nfd)
    }
}

fn normalize_segments(src: &[u16], first_change: u16, normalize: impl Fn(&str) -> String) -> Vec<u16> {
    if src.iter().all(|&c| c < first_change) {
        return src.to_vec();
    }
    let (mut out, mut seg): (Vec<u16>, String) = (Vec::with_capacity(src.len()), String::new());
    let flush = |seg: &mut String, out: &mut Vec<u16>| {
        out.extend(normalize(seg).encode_utf16());
        seg.clear();
    };
    for r in char::decode_utf16(src.iter().copied()) {
        match r {
            Ok(c) => seg.push(c),
            Err(e) => {
                flush(&mut seg, &mut out);
                out.push(e.unpaired_surrogate());
            }
        }
    }
    flush(&mut seg, &mut out);
    out
}

fn to_locale_lower(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let s = rt.coerce_this(this, "toLocaleLowerCase")?;
    Ok(crate::bi_string::to_case(rt, s, false))
}

fn to_locale_upper(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let s = rt.coerce_this(this, "toLocaleUpperCase")?;
    Ok(crate::bi_string::to_case(rt, s, true))
}

fn is_well_formed(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let s = rt.coerce_this(this, "isWellFormed")?;
    let u = rt.units(s);
    Ok(Value::bool(char::decode_utf16(u.iter().copied()).all(|r| r.is_ok())))
}

fn to_well_formed(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let s = rt.coerce_this(this, "toWellFormed")?;
    let u = rt.units(s);
    let out: Vec<u16> = char::decode_utf16(u.iter().copied()).flat_map(|r| r.unwrap_or('\u{fffd}').encode_utf16(&mut [0; 2]).to_vec()).collect();
    Ok(rt.make_units(&out))
}
