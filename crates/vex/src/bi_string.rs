//! `String` and `String.prototype` (plan step S2.7). A string is read as a list of 16-bit units: a flat string is a slice, so a read does
//! not copy (a rope is flattened first, once). The methods that make a new string build a `Vec<u16>` and give it to [`Realm::make_units`],
//! which picks the narrow form when it can. `split` takes a string or a `RegExp`; `replace`, `match` and the others with a `RegExp` are in
//! `bi_string_regexp.rs`.
use crate::lazy::{Ent, m};
use crate::bi_array::rel_index;
use crate::builtins::arg;
use crate::interp_rt::{ErrKind, R, Realm};
use crate::string::{Chars, Str};
use crate::value::Value;

/// The longest string, in units, that [`Realm::value_str`] keeps. Teams workers read the same records of 2,000 to 3,300 units
/// five or six times through clones (docs/internal/goal-750.md, round 5). A lookup hashes the units once; the new cell keeps the hash.
const VALUE_STR_MAX: usize = 8192;
/// The slots of the cache: 32 KiB.
const VALUE_STRS: usize = 4096;

/// Is the cache of [`Realm::value_str`] on? `BARE_STR_CACHE=0` turns it off without a new build.
pub(crate) fn value_strs_on(v: Option<&str>) -> bool {
    v != Some("0")
}

/// The cache of [`Realm::value_str`]: one string per slot, by hash; a newer string takes the slot.
pub(crate) struct ValueStrs {
    moves: u32,
    slots: [Option<Str>; VALUE_STRS],
}

impl Realm {
    /// The units of a string.
    pub(crate) fn units(&mut self, s: Str) -> Vec<u16> {
        let s = self.flat(s);
        s.chars().map(Chars::to_units).unwrap_or_default()
    }

    /// Add the units of `s` to `out`.
    pub(crate) fn push_units(&mut self, out: &mut Vec<u16>, s: Str) {
        let s = self.flat(s);
        match s.chars() {
            Some(Chars::One(b)) => out.extend(b.iter().map(|&c| c as u16)),
            Some(Chars::Two(u)) => out.extend_from_slice(u),
            None => {}
        }
    }

    /// A new string with `u` as its units, in the narrowest form.
    pub(crate) fn make_units(&mut self, u: &[u16]) -> Value {
        Str::new(&mut self.heap, Chars::Two(u)).expect("memory").value()
    }

    /// A string with the units `c`, for a value that `JSON.parse` or the structured clone reads. Pages read the same short values
    /// many times (Teams: 43,637 copies of `"string"` in one worker, docs/internal/goal-750.md). A short string comes from a small
    /// cache of recent ones when it is there, so the copies share one cell. A string has no identity in JavaScript, so this is not
    /// observable. A collection may free or move a cell, so the cache is emptied when the heap marks or moves.
    pub(crate) fn value_str(&mut self, c: Chars) -> Value {
        static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| value_strs_on(std::env::var("BARE_STR_CACHE").ok().as_deref()));
        if c.len() > VALUE_STR_MAX || !*ON {
            return Str::new(&mut self.heap, c).expect("memory").value();
        }
        let (h, moves) = (c.hash(), self.heap.moves());
        let cache = self.value_strs.get_or_insert_with(|| Box::new(ValueStrs { moves, slots: [None; VALUE_STRS] }));
        if cache.moves != moves {
            **cache = ValueStrs { moves, slots: [None; VALUE_STRS] };
        }
        let slot = h as usize & (VALUE_STRS - 1);
        if let Some(s) = cache.slots[slot]
            && s.cached_hash() == h
            && s.chars().is_some_and(|x| x.same(&c))
        {
            return s.value();
        }
        let s = Str::new(&mut self.heap, c).expect("memory");
        s.set_hash(h);
        self.value_strs.as_mut().expect("made above").slots[slot] = Some(s);
        s.value()
    }

    /// `ToString(this)` of a string method: `undefined` and `null` throw.
    pub(crate) fn this_str(&mut self, this: Value, name: &str) -> R<Str> {
        if this.is_undefined() || this.is_null() {
            return self.type_error(&format!("String.prototype.{name} called on null or undefined"));
        }
        self.to_str(this)
    }

    pub(crate) fn install_string(&mut self) {
        let proto = self.string_proto;
        let c = self.ctor("String", 1, string_ctor, proto);
        static STRING_STATICS: &[Ent] = &[m("fromCharCode", 1, from_char_code)];
        self.lazy_table(c, STRING_STATICS);
        static STRING_PROTO: &[Ent] = &[
            m("replace", 2, crate::bi_string_regexp::replace),
            m("replaceAll", 2, crate::bi_string_regexp::replace_all),
            m("charAt", 1, char_at),
            m("charCodeAt", 1, char_code_at),
            m("codePointAt", 1, code_point_at),
            m("at", 1, at),
            m("indexOf", 1, index_of),
            m("lastIndexOf", 1, last_index_of),
            m("includes", 1, includes),
            m("startsWith", 1, starts_with),
            m("endsWith", 1, ends_with),
            m("slice", 2, slice),
            m("substring", 2, substring),
            m("substr", 2, substr),
            m("split", 2, split),
            m("toUpperCase", 0, to_upper),
            m("toLowerCase", 0, to_lower),
            m("trim", 0, trim),
            m("trimStart", 0, trim_start),
            m("trimEnd", 0, trim_end),
            m("concat", 1, concat),
            m("repeat", 1, repeat),
            m("padStart", 1, pad_start),
            m("padEnd", 1, pad_end),
            m("localeCompare", 1, crate::bi_intl::locale_compare),
            m("toString", 0, to_string),
            m("valueOf", 0, to_string),
            crate::lazy::sym("[Symbol.iterator]", crate::bi_symbol::ITERATOR, crate::bi_string_iter::string_iterator),
        ];
        self.lazy_table(proto, STRING_PROTO);
        self.install_string_more();
        self.install_uri();
    }
}

fn string_ctor(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    // `String(symbol)` is the one conversion that accepts a symbol; `new String(symbol)` throws.
    if let Some(sym) = args.first().and_then(|a| Realm::sym_of(*a)).filter(|_| Realm::obj(rt.nt).is_none()) {
        return Ok(rt.symbol_string(sym));
    }
    let s = if args.is_empty() { rt.string("") } else { rt.to_str(args[0])?.value() };
    if Realm::obj(rt.nt).is_none() {
        return Ok(s);
    }
    let proto = rt.new_proto()?;
    Ok(rt.wrap(proto, s).value())
}

fn from_char_code(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let mut u = Vec::with_capacity(args.len());
    for &a in args {
        u.push(match a.as_int() {
            Some(i) => i as u16,
            None => Realm::to_int32(rt.to_number(a)?) as u16,
        });
    }
    Ok(rt.make_units(&u))
}

fn char_at(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "charAt")?;
    let i = rt.to_number(arg(args, 0))?;
    let i = if i.is_nan() { 0.0 } else { i.trunc() };
    let s = rt.flat(s);
    match if i >= 0.0 && i < s.len() as f64 { s.unit_at(i as usize) } else { None } {
        Some(u) => Ok(rt.make_units(&[u])),
        None => Ok(rt.string("")),
    }
}

fn char_code_at(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "charCodeAt")?;
    let i = rt.to_number(arg(args, 0))?;
    let i = if i.is_nan() { 0.0 } else { i.trunc() };
    let s = rt.flat(s);
    Ok(match if i >= 0.0 && i < s.len() as f64 { s.unit_at(i as usize) } else { None } {
        Some(u) => Value::int(u as i32),
        None => Value::number(f64::NAN),
    })
}

fn code_point_at(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "codePointAt")?;
    let i = rt.to_number(arg(args, 0))?;
    let i = if i.is_nan() { 0.0 } else { i.trunc() };
    if i < 0.0 || i >= s.len() as f64 {
        return Ok(Value::UNDEFINED);
    }
    let i = i as usize;
    let s = rt.flat(s);
    let point = match s.chars().expect("flat string") {
        Chars::One(c) => c[i] as i32,
        Chars::Two(c) => match char::decode_utf16(c[i..].iter().copied()).next() {
            Some(Ok(point)) => point as i32,
            _ => c[i] as i32,
        },
    };
    Ok(Value::int(point))
}

fn at(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "at")?;
    let i = rt.to_number(arg(args, 0))?;
    let i = if i.is_nan() { 0.0 } else { i.trunc() };
    let s = rt.flat(s);
    let k = if i < 0.0 { s.len() as f64 + i } else { i };
    match if k >= 0.0 && k < s.len() as f64 { s.unit_at(k as usize) } else { None } {
        Some(u) => Ok(rt.make_units(&[u])),
        None => Ok(Value::UNDEFINED),
    }
}

pub(crate) fn pattern(rt: &mut Realm, v: Value) -> R<Vec<u16>> {
    let s = rt.to_str(v)?;
    Ok(rt.units(s))
}

/// What to look for in a text, with the position already clamped to `0..=len`.
#[derive(Clone, Copy)]
enum Probe {
    /// The first match at or after the position.
    First(usize),
    /// The last match that starts at or before the position.
    Last(usize),
    /// A match at the position.
    At(usize),
    /// A match that ends at the position.
    EndsAt(usize),
}

fn probe<T: Copy + PartialEq>(h: &[T], n: &[T], op: Probe) -> Option<usize> {
    let (len, m) = (h.len(), n.len());
    match op {
        Probe::First(from) => {
            if m > len - from {
                return None;
            }
            let (mut i, last) = (from, len - m);
            let Some(&first) = n.first() else { return Some(from) };
            while i <= last {
                i += h[i..=last].iter().position(|&c| c == first)?;
                if h[i..i + m] == *n {
                    return Some(i);
                }
                i += 1;
            }
            None
        }
        Probe::Last(start) => {
            if m > len {
                return None;
            }
            (0..=start.min(len - m)).rev().find(|&i| h[i..i + m] == *n)
        }
        Probe::At(from) => h[from..].starts_with(n).then_some(from),
        Probe::EndsAt(end) => h[..end].ends_with(n).then_some(end - m.min(end)),
    }
}

/// `probe` on two flat strings of any forms, without a copy of the text. A wide needle with a unit above 0xFF is not in a narrow text.
fn probe_str(h: Str, n: Str, op: Probe) -> Option<usize> {
    let (h, n) = (h.chars().unwrap_or(Chars::One(&[])), n.chars().unwrap_or(Chars::One(&[])));
    match (h, n) {
        (Chars::One(h), Chars::One(n)) => probe(h, n, op),
        (Chars::Two(h), Chars::Two(n)) => probe(h, n, op),
        (Chars::Two(h), Chars::One(n)) => probe(h, &n.iter().map(|&c| c as u16).collect::<Vec<_>>(), op),
        (Chars::One(h), Chars::Two(n)) => probe(h, &n.iter().map(|&c| u8::try_from(c).ok()).collect::<Option<Vec<_>>>()?, op),
    }
}

/// The places of the flat string `n` in the flat string `h` from left to right, at most `max`. Two places do not overlap, and an empty `n`
/// is at each place.
pub(crate) fn places(h: Str, n: Str, max: usize) -> Vec<u32> {
    fn all<T: Copy + PartialEq>(h: &[T], n: &[T], max: usize) -> Vec<u32> {
        let mut from = 0;
        let next = || {
            let i = (from <= h.len()).then(|| probe(h, n, Probe::First(from)))??;
            from = i + n.len().max(1);
            Some(i as u32)
        };
        std::iter::from_fn(next).take(max).collect()
    }
    let (h, n) = (h.chars().unwrap_or(Chars::One(&[])), n.chars().unwrap_or(Chars::One(&[])));
    match (h, n) {
        (Chars::One(h), Chars::One(n)) => all(h, n, max),
        (Chars::Two(h), n) => all(h, &n.to_units(), max),
        // A wide string has a unit above 0xFF.
        (Chars::One(_), Chars::Two(_)) => Vec::new(),
    }
}

/// The text and the needle as flat strings. Flatten here, after every argument is converted: nothing allocates in the probe.
fn flat_pair(rt: &mut Realm, s: Str, n: Str) -> (Str, Str) {
    (rt.flat(s), rt.flat(n))
}

fn index_of(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "indexOf")?;
    let n = rt.to_str(arg(args, 0))?;
    let from = rel_index(rt, arg(args, 1), 0.0, s.len() as f64, false)?;
    let (h, n) = flat_pair(rt, s, n);
    Ok(Value::int(probe_str(h, n, Probe::First(from)).map_or(-1, |i| i as i32)))
}

fn last_index_of(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "lastIndexOf")?;
    let n = rt.to_str(arg(args, 0))?;
    let p = rt.to_number(arg(args, 1))?;
    let len = s.len();
    let start = if p.is_nan() { len } else { p.max(0.0).min(len as f64) as usize };
    let (h, n) = flat_pair(rt, s, n);
    Ok(Value::int(probe_str(h, n, Probe::Last(start)).map_or(-1, |i| i as i32)))
}

/// `ToString` of the search value of `includes`, `startsWith` and `endsWith`: a RegExp throws.
fn search_str(rt: &mut Realm, search: Value) -> R<Str> {
    if rt.is_regexp(search)? {
        return rt.type_error("the search value is a regular expression");
    }
    rt.to_str(search)
}

fn includes(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "includes")?;
    let n = search_str(rt, arg(args, 0))?;
    let from = rel_index(rt, arg(args, 1), 0.0, s.len() as f64, false)?;
    let (h, n) = flat_pair(rt, s, n);
    Ok(Value::bool(probe_str(h, n, Probe::First(from)).is_some()))
}

fn starts_with(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "startsWith")?;
    let n = search_str(rt, arg(args, 0))?;
    let from = rel_index(rt, arg(args, 1), 0.0, s.len() as f64, false)?;
    let (h, n) = flat_pair(rt, s, n);
    Ok(Value::bool(probe_str(h, n, Probe::At(from)).is_some()))
}

fn ends_with(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "endsWith")?;
    let n = search_str(rt, arg(args, 0))?;
    let len = s.len();
    let end = if arg(args, 1).is_undefined() { len } else { rel_index(rt, arg(args, 1), 0.0, len as f64, false)? };
    let (h, n) = flat_pair(rt, s, n);
    Ok(Value::bool(probe_str(h, n, Probe::EndsAt(end)).is_some()))
}

fn string_range(rt: &mut Realm, s: Str, start: usize, end: usize) -> Value {
    if start == 0 && end == s.len() {
        return s.value();
    }
    if start >= end {
        return rt.string("");
    }
    let s = rt.flat(s);
    rt.substring(s, start, end)
}

// Argument coercions can reenter JS. Realm::call_function holds the collector during reentry,
// so the string from this_str stays live until the range is copied.
fn slice(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "slice")?;
    let len = s.len() as f64;
    let a = rel_index(rt, arg(args, 0), 0.0, len, true)?;
    let b = rel_index(rt, arg(args, 1), len, len, true)?;
    Ok(string_range(rt, s, a, b))
}

fn substring(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "substring")?;
    let len = s.len() as f64;
    let a = rel_index(rt, arg(args, 0), 0.0, len, false)?;
    let b = rel_index(rt, arg(args, 1), len, len, false)?;
    let (a, b) = (a.min(b), a.max(b));
    Ok(string_range(rt, s, a, b))
}

fn substr(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "substr")?;
    let len = s.len() as f64;
    let a = rel_index(rt, arg(args, 0), 0.0, len, true)?;
    let n = if arg(args, 1).is_undefined() { len } else { rt.to_number(arg(args, 1))? };
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    let b = (a as f64 + n.max(0.0)).min(len) as usize;
    Ok(string_range(rt, s, a, b))
}

fn split(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (sep, limit) = (arg(args, 0), arg(args, 1));
    use crate::regexp_rt::protocol::{split_limit, string_hook};
    if Realm::obj(sep).is_some()
        && let Some(value) = string_hook(rt, this, sep, crate::bi_symbol::SPLIT, &[this, limit])?
    {
        return Ok(value);
    }
    let s = rt.this_str(this, "split")?;
    let limit = split_limit(rt, limit)? as usize;
    let mut out: Vec<Value> = Vec::new();
    if sep.is_undefined() {
        out.push(s.value());
    } else {
        let p = rt.to_str(sep)?;
        let (s, p) = flat_pair(rt, s, p);
        if p.is_empty() {
            out.extend((0..s.len().min(limit)).map(|i| rt.substring(s, i, i + 1)));
        } else {
            let mut at = 0;
            for i in places(s, p, limit) {
                out.push(rt.substring(s, at, i as usize));
                at = i as usize + p.len();
            }
            out.push(rt.substring(s, at, s.len()));
        }
    }
    out.truncate(limit);
    Ok(rt.new_array(&out))
}

/// `s` in upper or lower case. A string that has the case already is the result itself.
pub(crate) fn to_case(rt: &mut Realm, s: Str, upper: bool) -> Value {
    let s = rt.flat(s);
    // The bit 0x20 when `c` is a letter of the other case. No branch, so that a loop takes many characters in one step.
    let (a, latin, not) = if upper { (b'a', 0xE0, 0xF7) } else { (b'A', 0xC0, 0xD7) };
    let flip = |c: u8| u8::from((c.wrapping_sub(a) < 26) | ((c.wrapping_sub(latin) < 31) & (c != not))) << 5;
    let u = match s.chars().expect("a flat string") {
        // The upper case of three characters is not one Latin-1 character.
        Chars::One(b) if !upper || !b.iter().fold(false, |any, &c| any | (c == 0xB5) | (c == 0xDF) | (c == 0xFF)) => {
            if b.iter().fold(0, |any, &c| any | flip(c)) == 0 {
                return s.value();
            }
            let out: Vec<u8> = b.iter().map(|&c| c ^ flip(c)).collect();
            return Str::new(&mut rt.heap, Chars::One(&out)).expect("memory").value();
        }
        c => c.to_units(),
    };
    // A lone surrogate has no case: map each well-formed run, keep the others.
    let mut out: Vec<u16> = Vec::with_capacity(u.len());
    let mut run = String::new();
    let mut end = |run: &mut String, out: &mut Vec<u16>| {
        out.extend(if upper { run.to_uppercase() } else { run.to_lowercase() }.encode_utf16());
        run.clear();
    };
    for r in char::decode_utf16(u) {
        match r {
            Ok(c) => run.push(c),
            Err(e) => {
                end(&mut run, &mut out);
                out.push(e.unpaired_surrogate());
            }
        }
    }
    end(&mut run, &mut out);
    rt.make_units(&out)
}

fn to_upper(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "toUpperCase")?;
    Ok(to_case(rt, s, true))
}

fn to_lower(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "toLowerCase")?;
    Ok(to_case(rt, s, false))
}

/// ECMAScript WhiteSpace and LineTerminator code units.
pub(crate) fn is_space(c: u16) -> bool {
    matches!(c, 9..=13 | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF)
}

fn trim_with(rt: &mut Realm, this: Value, name: &str, start: bool, end: bool) -> R<Value> {
    let s = rt.this_str(this, name)?;
    let s = rt.flat(s);
    let c = s.chars().unwrap_or(Chars::One(&[]));
    let n = c.len();
    let bounds = |at: &dyn Fn(usize) -> u16| {
        let a = if start { (0..n).find(|&i| !is_space(at(i))).unwrap_or(n) } else { 0 };
        let b = if end { (a..n).rev().find(|&i| !is_space(at(i))).map_or(a, |i| i + 1) } else { n };
        (a, b)
    };
    let (a, b) = match c {
        Chars::One(x) => bounds(&|i| x[i] as u16),
        Chars::Two(x) => bounds(&|i| x[i]),
    };
    if a == 0 && b == n {
        return Ok(s.value());
    }
    if a >= b {
        return Ok(rt.string(""));
    }
    Ok(rt.substring(s, a, b))
}

fn trim(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    trim_with(rt, this, "trim", true, true)
}

fn trim_start(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    trim_with(rt, this, "trimStart", true, false)
}

fn trim_end(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    trim_with(rt, this, "trimEnd", false, true)
}

fn concat(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let mut acc = rt.this_str(this, "concat")?;
    for &a in args {
        let s = rt.to_str(a)?;
        acc = Str::concat(&mut rt.heap, acc, s).expect("memory");
    }
    Ok(acc.value())
}

fn repeat(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let s = rt.this_str(this, "repeat")?;
    let n = rt.to_number(arg(args, 0))?;
    let n = if n.is_nan() { 0.0 } else { n.trunc() };
    let u = rt.units(s);
    if n < 0.0 || n.is_infinite() || n * u.len() as f64 > crate::string::MAX_LEN as f64 {
        return Err(rt.error(ErrKind::Range, "invalid count value"));
    }
    let mut out = Vec::with_capacity(u.len() * n as usize);
    for _ in 0..n as usize {
        out.extend(&u);
    }
    Ok(rt.make_units(&out))
}

fn pad(rt: &mut Realm, this: Value, args: &[Value], start: bool) -> R<Value> {
    let s = rt.this_str(this, if start { "padStart" } else { "padEnd" })?;
    let n = rt.to_number(arg(args, 0))?;
    let target = if n.is_nan() { 0.0 } else { n.trunc() };
    let u = rt.units(s);
    let filler = if arg(args, 1).is_undefined() { vec![b' ' as u16] } else { pattern(rt, arg(args, 1))? };
    if target <= u.len() as f64 || filler.is_empty() {
        return Ok(s.value());
    }
    if target > crate::string::MAX_LEN as f64 {
        return Err(rt.error(ErrKind::Range, "invalid string length"));
    }
    let need = target as usize - u.len();
    let fill: Vec<u16> = filler.iter().copied().cycle().take(need).collect();
    let out = if start { [fill, u].concat() } else { [u, fill].concat() };
    Ok(rt.make_units(&out))
}

fn pad_start(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    pad(rt, this, args, true)
}

fn pad_end(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    pad(rt, this, args, false)
}

fn to_string(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    match Realm::str_of(this).or_else(|| rt.prim_of(this).and_then(Realm::str_of)) {
        Some(s) => Ok(s.value()),
        None => rt.type_error("String.prototype.toString requires that 'this' be a String"),
    }
}

#[cfg(test)]
#[path = "bi_string_range_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bi_string_search_tests.rs"]
mod search_tests;
