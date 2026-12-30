//! `JSON.parse` reads flat Latin-1 or UTF-16 input. `JSON.stringify` writes Latin-1 until it needs UTF-16. Both preserve lone surrogates and NULs.
//! Parsing defines own data properties, including `__proto__`. A repeated key keeps the last value. Nesting is limited to
//! [`MAX_DEPTH`] (a `RangeError`).
//!
//! The parser visits children before it calls the reviver. The writer calls `toJSON` before the replacer.
//! A BigInt or BigInt wrapper left after those calls throws a `TypeError`.
use crate::lazy::{Ent, m};
use crate::bi_array::{get_at, len_of};
use crate::bi_object::Desc;
use crate::builtins::arg;
use crate::interp::STOP;
use crate::interp_rt::{ErrKind, Key, R, Realm};
use crate::object::{F_ARGS, F_CALLABLE, F_HOST, F_LAZY, F_LAZYM, F_LAZYTAB, F_PROTO, F_SLOWIDX, K_NONE, Obj};
use crate::shapes::{A_ACC, A_E, ShapeId};
use crate::string::{Chars, MAX_LEN, Str, int_text};
use crate::value::Value;
use std::rc::Rc;

/// The deepest nesting of arrays and objects that `parse` and `stringify` take.
const MAX_DEPTH: usize = 1000;
const INDEX_CACHE_LEN: usize = 128;

impl Realm {
    pub(crate) fn install_json(&mut self) {
        let j = Obj::new_plain(self);
        let g = self.global;
        self.hidden(g, "JSON", j.value());
        let tag = self.string("JSON");
        self.define_attrs(j, Key::Name(self.wk[crate::bi_symbol::TO_STRING_TAG]), crate::shapes::A_C, tag).expect("define");
        static JSON_METHODS: &[Ent] = &[m("parse", 2, parse), m("stringify", 3, stringify)];
        self.lazy_table(j, JSON_METHODS);
    }

    fn json_syntax(&mut self, msg: &str, at: usize) -> Value {
        self.error(ErrKind::Syntax, &format!("{msg} in JSON at position {at}"))
    }
}

fn callable(v: Value) -> bool {
    Realm::obj(v).is_some_and(|o| o.is_callable())
}

// ---- parse ----

trait Unit: Copy + Into<u16> {
    fn chars(span: &[Self]) -> Chars<'_>;
    fn number(span: &[Self]) -> f64;
}

impl Unit for u8 {
    fn chars(span: &[Self]) -> Chars<'_> {
        Chars::One(span)
    }

    fn number(span: &[Self]) -> f64 {
        std::str::from_utf8(span).expect("ASCII number").parse().unwrap_or(f64::NAN)
    }
}

impl Unit for u16 {
    fn chars(span: &[Self]) -> Chars<'_> {
        Chars::Two(span)
    }

    fn number(span: &[Self]) -> f64 {
        let text: String = span.iter().map(|&c| c as u8 as char).collect();
        text.parse().unwrap_or(f64::NAN)
    }
}

/// An index has canonical decimal spelling and is below 2^32 - 1.
fn decimal_index<U: Unit>(s: &[U]) -> Option<u32> {
    let (&first, rest) = s.split_first()?;
    let mut n = u32::from(first.into()).wrapping_sub(0x30);
    if n > 9 || rest.len() >= 10 || (n == 0 && !rest.is_empty()) {
        return None;
    }
    for &c in rest {
        let digit = u32::from(c.into()).wrapping_sub(0x30);
        if digit > 9 {
            return None;
        }
        n = n.checked_mul(10)?.checked_add(digit)?;
    }
    (n != u32::MAX).then_some(n)
}

struct Parser<'a, U> {
    s: &'a [U],
    i: usize,
    scratch: Vec<u16>,
    /// Plain objects store an index under its decimal atom. Keep recent indices with their atoms for this parse.
    indices: [Option<(u32, Str)>; INDEX_CACHE_LEN],
}

impl<'a, U: Unit> Parser<'a, U> {
    fn peek(&self) -> Option<u16> {
        self.s.get(self.i).copied().map(Into::into)
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0a | 0x0d)) {
            self.i += 1;
        }
    }

    fn fail<T>(&self, rt: &mut Realm) -> R<T> {
        Err(match self.peek() {
            None => rt.error(ErrKind::Syntax, "Unexpected end of JSON input"),
            Some(c) => rt.json_syntax(&format!("Unexpected token {}", char::from_u32(c as u32).unwrap_or('\u{fffd}')), self.i),
        })
    }

    fn lit(&mut self, rt: &mut Realm, word: &str, v: Value) -> R<Value> {
        for b in word.bytes() {
            if self.peek() != Some(b as u16) {
                return self.fail(rt);
            }
            self.i += 1;
        }
        Ok(v)
    }

    fn value(&mut self, rt: &mut Realm, depth: usize) -> R<Value> {
        self.ws();
        match self.peek() {
            Some(0x7b) => self.object(rt, depth),
            Some(0x5b) => self.array(rt, depth),
            Some(0x22) => {
                let text = self.string(rt)?.map_or_else(|| Chars::Two(&self.scratch), U::chars);
                Ok(rt.value_str(text))
            }
            Some(0x74) => self.lit(rt, "true", Value::TRUE),
            Some(0x66) => self.lit(rt, "false", Value::FALSE),
            Some(0x6e) => self.lit(rt, "null", Value::NULL),
            Some(0x2d | 0x30..=0x39) => self.number(rt),
            _ => self.fail(rt),
        }
    }

    fn number(&mut self, rt: &mut Realm) -> R<Value> {
        let start = self.i;
        if self.peek() == Some(0x2d) {
            self.i += 1;
        }
        let digits = |p: &mut Self| {
            let s = p.i;
            while matches!(p.peek(), Some(0x30..=0x39)) {
                p.i += 1;
            }
            p.i - s
        };
        match self.peek() {
            Some(0x30) => self.i += 1,
            Some(0x31..=0x39) => {
                digits(self);
            }
            _ => return self.fail(rt),
        }
        if self.peek() == Some(0x2e) {
            self.i += 1;
            if digits(self) == 0 {
                return self.fail(rt);
            }
        }
        if matches!(self.peek(), Some(0x65 | 0x45)) {
            self.i += 1;
            if matches!(self.peek(), Some(0x2b | 0x2d)) {
                self.i += 1;
            }
            if digits(self) == 0 {
                return self.fail(rt);
            }
        }
        Ok(Realm::num(U::number(&self.s[start..self.i])))
    }

    /// Scan a quoted string. Return its source span, or leave decoded units in scratch if escaped.
    fn string(&mut self, rt: &mut Realm) -> R<Option<&'a [U]>> {
        self.i += 1;
        let start = self.i;
        loop {
            match self.peek() {
                Some(0x22) => {
                    let span = &self.s[start..self.i];
                    self.i += 1;
                    return Ok(Some(span));
                }
                Some(0x5c) => {
                    self.scratch.clear();
                    self.scratch.extend(self.s[start..self.i].iter().copied().map(Into::into));
                    self.escaped(rt)?;
                    return Ok(None);
                }
                Some(0..=0x1f) | None => return self.fail(rt),
                _ => self.i += 1,
            }
        }
    }

    #[cold]
    fn escaped(&mut self, rt: &mut Realm) -> R<()> {
        loop {
            let unit = match self.peek() {
                Some(0x22) => {
                    self.i += 1;
                    return Ok(());
                }
                Some(0x5c) => {
                    self.i += 1;
                    match self.peek() {
                        Some(e @ (0x22 | 0x5c | 0x2f)) => e,
                        Some(0x62) => 8,
                        Some(0x66) => 12,
                        Some(0x6e) => 10,
                        Some(0x72) => 13,
                        Some(0x74) => 9,
                        Some(0x75) => {
                            let mut n = 0u16;
                            for _ in 0..4 {
                                self.i += 1;
                                let Some(d) = self.peek().and_then(|h| char::from_u32(h as u32)).and_then(|h| h.to_digit(16)) else {
                                    return self.fail(rt);
                                };
                                n = n * 16 + d as u16;
                            }
                            n
                        }
                        _ => return self.fail(rt),
                    }
                }
                Some(0..=0x1f) | None => return self.fail(rt),
                Some(c) => c,
            };
            self.scratch.push(unit);
            self.i += 1;
        }
    }

    fn key(&mut self, rt: &mut Realm) -> R<Str> {
        let (text, index) = match self.string(rt)? {
            Some(span) => (U::chars(span), decimal_index(span)),
            None => (Chars::Two(&self.scratch), decimal_index(&self.scratch)),
        };
        let Some(index) = index else {
            return Ok(rt.atoms.intern(&mut rt.heap, text).expect("memory"));
        };
        let slot = &mut self.indices[index as usize % INDEX_CACHE_LEN];
        if let Some((cached, atom)) = *slot
            && cached == index
        {
            return Ok(atom);
        }
        let atom = rt.atoms.intern(&mut rt.heap, text).expect("memory");
        *slot = Some((index, atom));
        Ok(atom)
    }

    fn array(&mut self, rt: &mut Realm, depth: usize) -> R<Value> {
        if depth >= MAX_DEPTH {
            return Err(rt.error(ErrKind::Range, "JSON is nested too deeply"));
        }
        self.i += 1;
        let a = Obj::array(&mut rt.heap, &rt.shapes, rt.state.s_array, &[]).expect("memory");
        self.ws();
        if self.peek() == Some(0x5d) {
            self.i += 1;
            return Ok(a.value());
        }
        loop {
            let v = self.value(rt, depth + 1)?;
            a.append_dense(&mut rt.heap, v).expect("memory");
            self.ws();
            match self.peek() {
                Some(0x2c) => self.i += 1,
                Some(0x5d) => {
                    self.i += 1;
                    return Ok(a.value());
                }
                _ => return self.fail(rt),
            }
        }
    }

    fn object(&mut self, rt: &mut Realm, depth: usize) -> R<Value> {
        if depth >= MAX_DEPTH {
            return Err(rt.error(ErrKind::Range, "JSON is nested too deeply"));
        }
        self.i += 1;
        let o = Obj::new_plain(rt);
        self.ws();
        if self.peek() == Some(0x7d) {
            self.i += 1;
            return Ok(o.value());
        }
        loop {
            self.ws();
            if self.peek() != Some(0x22) {
                return self.fail(rt);
            }
            let k = self.key(rt)?;
            self.ws();
            if self.peek() != Some(0x3a) {
                return self.fail(rt);
            }
            self.i += 1;
            let v = self.value(rt, depth + 1)?;
            // This object stays private to the parser. Every existing property is an own data property.
            if let Some(entry) = rt.shapes.find(o.shape(&rt.shapes), k) {
                o.set_slot(&rt.shapes, entry.slot(), v);
            } else {
                rt.add_named(o, k, v)?;
            }
            self.ws();
            match self.peek() {
                Some(0x2c) => self.i += 1,
                Some(0x7d) => {
                    self.i += 1;
                    return Ok(o.value());
                }
                _ => return self.fail(rt),
            }
        }
    }
}

fn parse_units<U: Unit>(rt: &mut Realm, s: &[U]) -> R<Value> {
    // Parsing does not call JavaScript or reach a GC safepoint. The source and cached atoms stay live here.
    let mut p = Parser { s, i: 0, scratch: Vec::new(), indices: [None; INDEX_CACHE_LEN] };
    let v = p.value(rt, 0)?;
    p.ws();
    if p.i < s.len() {
        return p.fail(rt);
    }
    Ok(v)
}

fn parse(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let t = rt.to_str(arg(args, 0))?;
    let t = rt.flat(t);
    let v = match t.chars().expect("flat") {
        Chars::One(s) => parse_units(rt, s),
        Chars::Two(s) => parse_units(rt, s),
    }?;
    let reviver = arg(args, 1);
    if callable(reviver) {
        let root = Obj::new_plain(rt);
        let key = Key::Name(rt.intern(""));
        rt.define(root, key, v)?;
        return revive(rt, root, key, reviver, 0);
    }
    Ok(v)
}

/// Internalize one property and pass its holder to the reviver.
fn revive(rt: &mut Realm, holder: Obj, key: Key, callback: Value, depth: usize) -> R<Value> {
    rt.fuel = rt.fuel.checked_sub(1).ok_or(STOP)?;
    let value = rt.get_prop(holder.value(), key)?;
    if let Some(o) = Realm::obj(value) {
        if depth >= MAX_DEPTH || (depth >= 32 && depth % 16 == 0 && stacker::remaining_stack().is_some_and(|n| n < 128 << 10)) {
            return Err(rt.error(ErrKind::Range, "JSON is nested too deeply"));
        }
        if rt.is_array_value(value)? {
            for i in 0..len_of(rt, value)? as u32 {
                revive_child(rt, o, Key::Idx(i), callback, depth + 1)?;
            }
        } else {
            for name in rt.own_key_list_h(o, true)? {
                let key = rt.key_of(name)?;
                revive_child(rt, o, key, callback, depth + 1)?;
            }
        }
    }
    let name = match key {
        Key::Idx(i) => rt.idx_atom(i),
        Key::Name(s) => s,
    };
    rt.call_function(callback, holder.value(), &[name.value(), value])
}

fn revive_child(rt: &mut Realm, holder: Obj, key: Key, callback: Value, depth: usize) -> R<()> {
    let v = revive(rt, holder, key, callback, depth)?;
    if v.is_undefined() {
        rt.delete_prop(holder.value(), key)?;
    } else {
        let d = Desc { value: Some(v), w: Some(true), e: Some(true), c: Some(true), ..Desc::default() };
        rt.define_own(holder, key, &d)?;
    }
    Ok(())
}

// ---- stringify ----

/// The text that `stringify` writes: one byte for each unit until the first unit above 0xFF.
struct Out {
    narrow: Vec<u8>,
    /// `Some`: the whole text.
    wide: Option<Vec<u16>>,
}

/// How many units at the start of `b` stand in a JSON string as they are.
fn plain(b: &[u8]) -> usize {
    let odd = |c: u8| (c < 0x20) | (c == b'"') | (c == b'\\');
    let whole = b.chunks_exact(32).take_while(|c| !c.iter().fold(false, |any, &c| any | odd(c))).count() * 32;
    whole + b[whole..].iter().position(|&c| odd(c)).unwrap_or(b.len() - whole)
}

impl Out {
    fn len(&self) -> usize {
        self.wide.as_ref().map_or(self.narrow.len(), Vec::len)
    }

    fn truncate(&mut self, n: usize) {
        match &mut self.wide {
            Some(w) => w.truncate(n),
            None => self.narrow.truncate(n),
        }
    }

    fn bytes(&mut self, b: &[u8]) {
        match &mut self.wide {
            Some(w) => w.extend(b.iter().map(|&c| c as u16)),
            None => self.narrow.extend_from_slice(b),
        }
    }

    fn units(&mut self, u: &[u16]) {
        let narrow = &mut self.narrow;
        self.wide.get_or_insert_with(|| std::mem::take(narrow).into_iter().map(u16::from).collect()).extend_from_slice(u);
    }

    /// Write the unit `c`, which cannot stand in a string.
    fn escape(&mut self, c: u16) {
        match c {
            0x22 => self.bytes(b"\\\""),
            0x5c => self.bytes(b"\\\\"),
            8 => self.bytes(b"\\b"),
            12 => self.bytes(b"\\f"),
            10 => self.bytes(b"\\n"),
            13 => self.bytes(b"\\r"),
            9 => self.bytes(b"\\t"),
            _ => self.bytes(format!("\\u{c:04x}").as_bytes()),
        }
    }

    /// `QuoteJSONString`: the units of `c` in quotes, with the escapes of the specification. A lone surrogate becomes `\udXXX`.
    fn quote(&mut self, c: Chars) {
        self.bytes(b"\"");
        match c {
            Chars::One(mut b) => loop {
                let n = plain(b);
                self.bytes(&b[..n]);
                let Some(&c) = b.get(n) else { break };
                self.escape(c as u16);
                b = &b[n + 1..];
            },
            Chars::Two(u) => {
                let (mut from, mut i) = (0, 0);
                while i < u.len() {
                    match u[i] {
                        0xd800..=0xdbff if matches!(u.get(i + 1), Some(0xdc00..=0xdfff)) => i += 1,
                        c @ (0..=0x1f | 0x22 | 0x5c | 0xd800..=0xdfff) => {
                            self.units(&u[from..i]);
                            self.escape(c);
                            from = i + 1;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                self.units(&u[from..]);
            }
        }
        self.bytes(b"\"");
    }
}

/// The keys that a plain object of one shape writes, in order, with the slot of each value (`None`: an accessor).
struct Fields {
    shape: ShapeId,
    /// `Shapes::epoch`: when it changes, the ID can be of another shape.
    epoch: u32,
    /// The `Shapes::proto_epoch` at which the objects of the shape had no `toJSON`.
    no_json: Option<u64>,
    list: Rc<[(Str, Option<u32>)]>,
}

/// How many shapes a `stringify` call remembers (a power of two).
const SHAPES: usize = 32;

struct Writer {
    out: Out,
    gap: Vec<u16>,
    /// The `replacer` array: the keys to write, in order. `None` writes every own enumerable key.
    keys: Option<Vec<Value>>,
    replacer: Value,
    /// The objects that are being written (to find a cycle).
    stack: Vec<Obj>,
    shapes: [Option<Fields>; SHAPES],
    /// The `Shapes::proto_epoch` at which `Array.prototype` gave no `toJSON`.
    array_no_json: Option<u64>,
    to_json: Str,
}

impl Writer {
    fn newline(&mut self, depth: usize) {
        if !self.gap.is_empty() {
            self.out.bytes(b"\n");
            for &c in std::iter::repeat_n(&self.gap, depth).flatten() {
                if c < 256 { self.out.bytes(&[c as u8]) } else { self.out.units(&[c]) }
            }
        }
    }

    /// The fields of `o` when it is a plain object: its own data and nothing that a host or a script answers.
    fn fields(&mut self, rt: &mut Realm, o: Obj) -> Option<&Fields> {
        const ODD: u32 = F_HOST | F_LAZYM | F_LAZYTAB | F_LAZY | F_ARGS | F_SLOWIDX | F_CALLABLE;
        let (shape, epoch) = (o.shape(&rt.shapes), rt.shapes.epoch());
        if !o.is_kind(K_NONE) || !o.is_object_layout() || o.has_flag(ODD) {
            return None;
        }
        let at = shape.raw() as usize % SHAPES;
        if self.shapes[at].as_ref().is_none_or(|f| f.shape != shape || f.epoch != epoch) {
            if !rt.shapes.cacheable(shape) || rt.shapes.has_indexed_name(shape) {
                return None;
            }
            let entries = rt.shapes.tree_entries(shape);
            let own_json = entries.iter().any(|e| e.key() == self.to_json);
            let list = entries.iter().filter(|e| e.attrs() & A_E != 0 && !e.key().is_symbol() && !rt.is_hidden_key(e.key()));
            let list = list.map(|e| (e.key(), (e.attrs() & A_ACC == 0).then(|| e.slot()))).collect();
            let no_json = if own_json { None } else { rt.chain_lacks(o, self.to_json) };
            self.shapes[at] = Some(Fields { shape, epoch, no_json, list });
        }
        self.shapes[at].as_ref()
    }

    /// Is `o` an array with no `toJSON`?
    fn is_plain_array(&mut self, rt: &mut Realm, o: Obj) -> bool {
        if !rt.is_array(o) || o.has_flag(F_HOST | F_LAZYM) || o.proto(&rt.shapes) != Some(rt.array_proto.cell()) || rt.shapes.find(o.shape(&rt.shapes), self.to_json).is_some() {
            return false;
        }
        if self.array_no_json != Some(rt.shapes.proto_epoch()) {
            self.array_no_json = rt.chain_lacks(o, self.to_json);
        }
        self.array_no_json.is_some()
    }

    /// `SerializeJSONProperty` for the value `v` read from `holder[key]`. Returns false when nothing was written.
    fn value(&mut self, rt: &mut Realm, mut v: Value, holder: Value, key: Value) -> R<bool> {
        let mut list = None;
        if let Some(o) = Realm::obj(v)
            && let Some(f) = self.fields(rt, o)
            && f.no_json == Some(rt.shapes.proto_epoch())
        {
            list = Some(f.list.clone());
        } else if Realm::obj(v).is_some_and(|o| self.is_plain_array(rt, o)) {
        } else if v.is_bigint() || Realm::obj(v).is_some() {
            let to_json = rt.get_prop(v, Key::Name(self.to_json))?;
            if callable(to_json) {
                let k = rt.to_str(key)?.value();
                v = rt.call_function(to_json, v, &[k])?;
            }
        }
        if !self.replacer.is_undefined() {
            list = None;
            let k = rt.to_str(key)?.value();
            v = rt.call_function(self.replacer, holder, &[k, v])?;
        }
        if let (Some(list), Some(o), None) = (list, Realm::obj(v), &self.keys) {
            return self.plain_object(rt, o, &list).map(|()| true);
        }
        if let Some(p) = rt.prim_of(v) {
            if p.is_number() {
                v = Realm::num(rt.to_number(v)?);
            } else if Realm::str_of(p).is_some() {
                v = rt.to_str(v)?.value();
            } else if p.is_bigint() || p.as_bool().is_some() {
                v = p;
            }
        }
        if v.is_bigint() {
            return rt.type_error("cannot serialize a BigInt");
        }
        if let Some(o) = Realm::obj(v) {
            if o.is_callable() {
                return Ok(false);
            }
            return if rt.is_array_value(v)? { self.array(rt, o) } else { self.object(rt, o) }.map(|()| true);
        }
        if v.is_null() {
            self.out.bytes(b"null");
        } else if let Some(b) = v.as_bool() {
            self.out.bytes(if b { b"true" } else { b"false" });
        } else if let Some(s) = Realm::str_of(v) {
            let s = rt.flat(s);
            self.out.quote(s.chars().expect("a flat string"));
        } else if let Some(i) = v.as_int() {
            self.out.bytes(int_text(i, &mut [0; 11]));
        } else if let Some(f) = v.as_f64() {
            self.out.bytes(if f.is_finite() { Realm::num_to_string(f) } else { "null".to_string() }.as_bytes());
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn enter(&mut self, rt: &mut Realm, o: Obj) -> R<()> {
        if self.stack.iter().any(|p| p.cell() == o.cell()) {
            return rt.type_error("converting circular structure to JSON");
        }
        if self.stack.len() >= MAX_DEPTH {
            return Err(rt.error(ErrKind::Range, "JSON is nested too deeply"));
        }
        self.stack.push(o);
        Ok(())
    }

    fn array(&mut self, rt: &mut Realm, o: Obj) -> R<()> {
        self.enter(rt, o)?;
        let len = len_of(rt, o.value())?;
        self.out.bytes(b"[");
        let mut i = 0.0;
        while i < len {
            if i > 0.0 {
                self.out.bytes(b",");
            }
            self.newline(self.stack.len());
            let v = get_at(rt, o.value(), i)?;
            if !self.value(rt, v, o.value(), Realm::num(i))? {
                self.out.bytes(b"null");
            }
            i += 1.0;
        }
        self.end(len > 0.0, b"]");
        Ok(())
    }

    /// Close the object or the array on the top of the stack.
    fn end(&mut self, any: bool, close: &[u8]) {
        self.stack.pop();
        if any {
            self.newline(self.stack.len());
        }
        self.out.bytes(close);
    }

    /// The key and then the value `v` of one property. `any`: another property is before it. True when it was written.
    fn property(&mut self, rt: &mut Realm, o: Obj, k: Str, v: Value, any: bool) -> R<bool> {
        let mark = self.out.len();
        if any {
            self.out.bytes(b",");
        }
        self.newline(self.stack.len());
        let text = rt.flat(k);
        self.out.quote(text.chars().expect("a flat string"));
        self.out.bytes(if self.gap.is_empty() { b":" } else { b": " });
        let written = self.value(rt, v, o.value(), k.value())?;
        if !written {
            self.out.truncate(mark);
        }
        Ok(written)
    }

    /// An object whose keys are known. A `toJSON` or a getter of a value can change the object, so each read looks at the shape again.
    fn plain_object(&mut self, rt: &mut Realm, o: Obj, list: &[(Str, Option<u32>)]) -> R<()> {
        self.enter(rt, o)?;
        let shape = o.shape(&rt.shapes);
        self.out.bytes(b"{");
        let mut any = false;
        for &(k, slot) in list {
            let v = match slot {
                Some(slot) if o.shape(&rt.shapes) == shape => o.slot(&rt.shapes, slot),
                _ => rt.get_prop(o.value(), Key::Name(k))?,
            };
            any |= self.property(rt, o, k, v, any)?;
        }
        self.end(any, b"}");
        Ok(())
    }

    fn object(&mut self, rt: &mut Realm, o: Obj) -> R<()> {
        self.enter(rt, o)?;
        let keys = match &self.keys {
            Some(k) => k.clone(),
            None => rt.own_key_list_h(o, true)?,
        };
        self.out.bytes(b"{");
        let mut any = false;
        for k in keys {
            let key = rt.key_of(k)?;
            let v = rt.get_prop(o.value(), key)?;
            let k = rt.to_str(k)?;
            any |= self.property(rt, o, k, v, any)?;
        }
        self.end(any, b"}");
        Ok(())
    }
}

impl Realm {
    /// The current `Shapes::proto_epoch` when no prototype of `o` has `key` and each is an ordinary object. While the epoch stays, none gets
    /// it: the flag makes each shape change of a prototype a new epoch.
    fn chain_lacks(&mut self, o: Obj, key: Str) -> Option<u64> {
        let first = self.proto_of(o);
        if let Some(p) = first
            && self.lookup_g(p, key).is_some()
        {
            return None;
        }
        let mut next = first;
        while let Some(p) = next {
            if !(p.is_kind(K_NONE) || self.is_array(p)) || p.has_flag(F_HOST | F_LAZYM) {
                return None;
            }
            p.set_flag(F_PROTO);
            next = self.proto_of(p);
        }
        Some(self.shapes.proto_epoch())
    }
}

fn stringify(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let (replacer, mut space) = (arg(args, 1), arg(args, 2));
    let mut keys = None;
    if let Some(r) = Realm::obj(replacer).filter(|r| !r.is_callable())
        && rt.is_array_value(replacer)?
    {
        let n = len_of(rt, r.value())?;
        let mut list: Vec<Value> = Vec::new();
        let mut i = 0.0;
        while i < n {
            let e = get_at(rt, r.value(), i)?;
            let p = rt.prim_of(e).unwrap_or(e);
            let item = if Realm::str_of(e).is_some() {
                Some(e)
            } else if p.is_number() || Realm::str_of(p).is_some() {
                Some(rt.to_str(e)?.value())
            } else {
                None
            };
            if let Some(it) = item {
                let (a, b) = (Realm::str_of(it).expect("a string"), it);
                let au = rt.units(a);
                let mut dup = false;
                for &x in &list {
                    let xs = Realm::str_of(x).expect("a string");
                    if rt.units(xs) == au {
                        dup = true;
                        break;
                    }
                }
                if !dup {
                    list.push(b);
                }
            }
            i += 1.0;
        }
        keys = Some(list);
    }
    if let Some(p) = rt.prim_of(space) {
        if p.is_number() {
            space = Realm::num(rt.to_number(space)?);
        } else if Realm::str_of(p).is_some() {
            space = rt.to_str(space)?.value();
        }
    }
    let gap: Vec<u16> = if let Some(n) = space.as_f64() {
        let n = if n.is_nan() { 0.0 } else { n.trunc().min(10.0) };
        vec![0x20; n.max(0.0) as usize]
    } else if let Some(s) = Realm::str_of(space) {
        rt.units(s).into_iter().take(10).collect()
    } else {
        Vec::new()
    };
    let replacer = if callable(replacer) { replacer } else { Value::UNDEFINED };
    let to_json = rt.intern("toJSON");
    let mut w = Writer { out: Out { narrow: Vec::with_capacity(256), wide: None }, gap, keys, replacer, stack: Vec::new(), shapes: [const { None }; SHAPES], array_no_json: None, to_json };
    let key = rt.intern("");
    let value = arg(args, 0);
    let holder = if replacer.is_undefined() {
        Value::UNDEFINED
    } else {
        let o = Obj::new_plain(rt);
        rt.define(o, Key::Name(key), value)?;
        o.value()
    };
    if !w.value(rt, value, holder, key.value())? {
        return Ok(Value::UNDEFINED);
    }
    if w.out.len() > MAX_LEN {
        return Err(rt.error(ErrKind::Range, "invalid string length"));
    }
    let text = w.out.wide.as_deref().map_or(Chars::One(&w.out.narrow), Chars::Two);
    Ok(Str::new(&mut rt.heap, text).expect("memory").value())
}

#[cfg(test)]
#[path = "bi_json_keys_tests.rs"]
mod keys_tests;
#[cfg(test)]
#[path = "bi_json_value_cache_tests.rs"]
mod value_cache_tests;
#[cfg(test)]
#[path = "bi_json_value_cache_gc_tests.rs"]
mod value_cache_gc_tests;
#[cfg(test)]
#[path = "bi_json_write_tests.rs"]
mod write_tests;
