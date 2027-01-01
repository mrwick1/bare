//! Own properties and `Object` (plan step S2.7, follow-up): property descriptors, `[[DefineOwnProperty]]`, extensibility, `freeze`,
//! `seal`, the order of the own keys, and the functions of `Object` and `Object.prototype`. Safe code over [`Realm`].
//!
//! **Where a property lives.** A named property is in the shape of the object (`shapes.rs`) with its attributes. An element of an array
//! is in the elements record and has the attributes writable, enumerable and configurable, except that three header flags can take
//! away `writable` from all elements (`F_ELEMS_RO`) or `configurable` from all (`F_ELEMS_FIXED`), or `writable` from `length`
//! (`F_LEN_RO`): `freeze` and `seal` of an array need no per-element work. An element with other attributes, or an accessor, moves the
//! whole array to the slow form (`F_SLOWIDX`): every index property is then in the shape under the name `"0"`, `"1"`, ... and the
//! elements record is empty. Only an array that a script gives such an element goes there.
//!
//! **A native does not call a script function** (`builtins.rs`). A built-in that meets an accessor (a getter of a descriptor, a setter
//! of the target of `Object.assign`) hands the work to a JavaScript helper of `prelude.js` through the tail channel (`Realm::helper`).
//! The common case, data properties, stays in Rust.
use crate::lazy::{Ent, m, script};
use crate::builtins::arg;
use crate::cell::Layout;
use crate::interp_rt::{ErrKind, Key, ProtoHit, R, Realm, Slot};
use crate::object::K_PROXY;
use crate::object::{F_ARGS, F_CALLABLE, F_ELEMS_FIXED, F_ELEMS_RO, F_HOST, F_KIND, F_LAZYM, F_LAZYTAB, F_LEN_RO, F_SLOWIDX, Obj};
use crate::shapes::{A_ACC, A_C, A_E, A_W, ShapeId};
use crate::string::{Chars, Str};
use crate::value::Value;
use std::collections::HashSet;

/// A property descriptor as a script gives it: each field may be missing.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Desc {
    pub value: Option<Value>,
    pub get: Option<Value>,
    pub set: Option<Value>,
    pub w: Option<bool>,
    pub e: Option<bool>,
    pub c: Option<bool>,
}

impl Desc {
    pub(crate) fn is_accessor(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }

    fn is_data(&self) -> bool {
        self.value.is_some() || self.w.is_some()
    }
}

/// An own property: a data value or a getter and a setter, with the attribute bits (`A_ACC` is set for an accessor).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Own {
    Data(Value, u8),
    Acc(Value, Value, u8),
}

impl Own {
    pub(crate) fn attrs(&self) -> u8 {
        match *self {
            Own::Data(_, a) | Own::Acc(_, _, a) => a,
        }
    }
}

/// The helpers of `prelude.js` that a native tail-calls (the first slots of `Realm::pre`).
pub(crate) const H_DEFINE: usize = 0;
pub(crate) const H_DEFINE_ALL: usize = 1;
pub(crate) const H_ASSIGN: usize = 2;
pub(crate) const H_SEARCH: usize = 3;
pub(crate) const H_SPREAD: usize = 4;
pub(crate) const H_REST: usize = 5;
pub(crate) const H_PAIRS: usize = 6;

const FOR_IN_EXOTIC: u32 = F_CALLABLE | F_HOST | F_KIND | F_LAZYTAB;

/// The array index that the text of the atom `k` is, if it is one (a canonical decimal below 2^32 - 1).
pub(crate) fn atom_index(k: Str) -> Option<u32> {
    if k.is_symbol() {
        return None;
    }
    let s = k.resolve();
    let Some(Chars::One(b)) = s.chars() else { return None };
    if b.is_empty() || b.len() > 10 || !b[0].is_ascii_digit() || (b[0] == b'0' && b.len() > 1) || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n: u32 = std::str::from_utf8(b).ok()?.parse().ok()?;
    (n != u32::MAX).then_some(n)
}

impl Realm {
    // ---- helpers written in JavaScript ----

    /// Ask the interpreter to call the helper `h` of the prelude with `args` (the tail channel): the result of the native is its result.
    pub(crate) fn helper(&mut self, h: usize, args: &[Value]) -> R<Value> {
        let f = match self.pre[h] {
            v if v.is_undefined() => self.pre_make(h)?,
            v => v,
        };
        self.tail_args.clear();
        self.tail_args.extend_from_slice(args);
        self.tail = Some((f, Value::UNDEFINED));
        Ok(Value::UNDEFINED)
    }

    /// Set the arguments of a helper that an op calls (the op reads `tail_args`).
    pub(crate) fn helper_args(&mut self, args: &[Value]) {
        self.tail_args.clear();
        self.tail_args.extend_from_slice(args);
    }

    // ---- comparison ----

    /// `SameValue`.
    pub(crate) fn same_value(&mut self, x: Value, y: Value) -> bool {
        if let (Some(a), Some(b)) = (x.as_f64(), y.as_f64()) {
            return if a.is_nan() { b.is_nan() } else { a == b && a.is_sign_negative() == b.is_sign_negative() };
        }
        self.strict_eq(x, y)
    }

    // ---- reading own properties ----

    /// The attributes of the virtual length property of an array.
    fn array_like_length(&self, o: Obj) -> Option<u8> {
        self.is_array(o).then(|| if o.has_flag(F_LEN_RO) { 0 } else { A_W })
    }

    /// The ordinary own property `key` of `o`. Use `get_own_h` for typed array indices.
    pub(crate) fn get_own(&mut self, o: Obj, key: Key) -> Option<Own> {
        if let Some(s) = self.string_wrapper(o)
            && let Some(v) = self.string_own(s, key)
        {
            return Some(Own::Data(v, if matches!(key, Key::Idx(_)) { A_E } else { 0 }));
        }
        let k = match key {
            Key::Idx(i) => {
                if o.is_indexed()
                    && let Some(v) = o.get_element(i)
                {
                    let mut at = A_E;
                    if !o.has_flag(F_ELEMS_RO) {
                        at |= A_W;
                    }
                    if !o.has_flag(F_ELEMS_FIXED) {
                        at |= A_C;
                    }
                    return Some(Own::Data(v, at));
                }
                self.find_index_name(o, i)?
            }
            Key::Name(k) => {
                if k == self.k_length
                    && let Some(at) = self.array_like_length(o)
                {
                    return Some(Own::Data(Realm::num(o.len() as f64), at));
                }
                self.fn_prep(o, k);
                k
            }
        };
        let e = self.shapes.find(o.shape(&self.shapes), k)?;
        Some(if e.attrs() & A_ACC != 0 {
            Own::Acc(o.slot(&self.shapes, e.slot()), o.slot(&self.shapes, e.slot() + 1), e.attrs())
        } else {
            Own::Data(o.slot(&self.shapes, e.slot()), e.attrs())
        })
    }

    /// The own property `key` of any value (`ToObject` for a string: its characters and `length`).
    fn get_own_of(&mut self, v: Value, key: Key) -> R<Option<Own>> {
        if let Some(o) = Realm::obj(v) {
            return self.get_own_h(o, key);
        }
        if let Some(s) = Realm::str_of(v) {
            if matches!(key, Key::Name(k) if k == self.k_length) {
                return Ok(Some(Own::Data(Realm::num(s.len() as f64), 0)));
            }
            let s = self.flat(s);
            return Ok(match key {
                Key::Idx(i) => s.unit_at(i as usize).map(|u| {
                    let c = self.string(&String::from_utf16_lossy(&[u]));
                    Own::Data(c, A_E)
                }),
                Key::Name(_) => None,
            });
        }
        if v.is_undefined() || v.is_null() {
            return self.type_error("cannot convert undefined or null to an object");
        }
        Ok(None)
    }

    /// `get_own_of` for a check by a script. The host keeps the lazy names of a prototype at the end of its chain, so a miss asks there too:
    /// `hasOwnProperty.call(Element.prototype, 'animate')` finds the name before the first read of it.
    fn get_own_asked(&mut self, v: Value, key: Key) -> R<Option<Own>> {
        let own = self.get_own_of(v, key)?;
        let Some(o) = Realm::obj(v).filter(|o| own.is_none() && self.api.hs.active && !o.is_kind(K_PROXY)) else { return Ok(own) };
        let mut c = self.proto_of(o);
        while let Some(x) = c.filter(|x| !x.is_kind(K_PROXY)) {
            if x.has_flag(F_LAZYM) {
                return if self.hs_lazy(x, Some(key))? { self.get_own_of(v, key) } else { Ok(None) };
            }
            c = self.proto_of(x);
        }
        Ok(None)
    }

    /// The attributes of the own property `key` of an object whose properties are all in its shape, with no atom and no descriptor made for the
    /// question. `Some(None)`: it has no such property, and no prototype has names that the host gives late. None: the caller takes all the steps.
    pub(crate) fn own_attrs_quick(&self, o: Value, key: Value) -> Option<Option<u8>> {
        let o = Realm::obj(o).filter(|o| o.has_only_named() && !o.has_flag(F_LAZYTAB))?;
        let k = Realm::str_of(key)?.resolve();
        let text = k.chars()?;
        // An index has another path.
        if matches!(text, Chars::One([] | [b'0'..=b'9', ..])) {
            return None;
        }
        // No atom has this text: no shape has the name.
        let atom = match k {
            k if k.is_shared() => Some(self.atoms.adopt(k)),
            k if k.is_atom() => Some(k),
            _ => self.atoms.find(&text),
        };
        if let Some(e) = atom.and_then(|k| self.shapes.find(o.shape(&self.shapes), k)) {
            return Some(Some(e.attrs()));
        }
        let mut c = self.proto_of(o);
        while let Some(x) = c {
            if x.has_flag(F_LAZYM) || x.is_kind(K_PROXY) {
                return None;
            }
            c = self.proto_of(x);
        }
        Some(None)
    }

    /// The own string keys of an object in the order of the specification: array indexes ascending, then the names as they were added.
    /// `enumerable` leaves out the properties that are not enumerable (and `length` of an array).
    pub(crate) fn own_key_list(&mut self, o: Obj, enumerable: bool) -> Vec<Value> {
        if !enumerable {
            self.fn_prep_all(o);
        }
        let id = o.shape(&self.shapes);
        if enumerable && o.is_object_layout() && !o.is_kind(crate::object::K_TYPED) && !o.is_kind(crate::object::K_WRAP) && !self.shapes.may_have_indexed_name(id) {
            let mut out = Vec::with_capacity(self.shapes.get(id).slots as usize);
            out.extend(self.shapes.entries(id).filter(|e| e.attrs() & A_E != 0 && !e.key().is_symbol() && !self.is_hidden_key(e.key())).map(|e| e.key().value()));
            return out;
        }
        let mut idx: Vec<(u32, Value)> = Vec::new();
        let mut names: Vec<Value> = Vec::new();
        for e in self.shapes.entries(id) {
            if enumerable && e.attrs() & A_E == 0 {
                continue;
            }
            let k = e.key();
            if k.is_symbol() {
                continue;
            }
            match atom_index(k) {
                Some(i) => idx.push((i, k.value())),
                None if self.is_hidden_key(k) => {}
                None => names.push(k.value()),
            }
        }
        let elems = if o.is_indexed() {
            o.indices()
        } else if o.is_kind(crate::object::K_TYPED) {
            (0..self.typed_len(o) as u32).collect()
        } else {
            Vec::new()
        };
        let mut out = Vec::with_capacity(elems.len() + idx.len() + names.len() + 1);
        if idx.is_empty() {
            for i in elems {
                out.push(self.string(&i.to_string()));
            }
        } else {
            for i in elems {
                idx.push((i, Value::UNDEFINED));
            }
            idx.sort_by_key(|p| p.0);
            for (i, v) in idx {
                out.push(if v.is_undefined() { self.string(&i.to_string()) } else { v });
            }
        }
        // A `String` wrapper has the units of its string (and `length`) before its other properties; they are not in its shape.
        let wrapped = self.string_wrapper(o);
        if let Some(s) = wrapped {
            let units: Vec<Value> = (0..s.len()).map(|i| self.string(&i.to_string())).collect();
            out.splice(0..0, units);
        }
        if !enumerable && (self.is_array(o) || wrapped.is_some()) {
            out.push(self.k_length.value());
        }
        out.extend(names);
        out
    }

    /// The own symbol keys of an object in the order they were added (`Object.getOwnPropertySymbols`, and the symbols that `Object.assign`
    /// copies). `enumerable` leaves out the properties that are not enumerable.
    pub(crate) fn own_symbol_list(&mut self, o: Obj, enumerable: bool) -> Vec<Value> {
        self.fn_prep_all(o);
        self.shapes.entries(o.shape(&self.shapes)).filter(|e| e.key().is_symbol() && (!enumerable || e.attrs() & A_E != 0)).map(|e| e.key().key_value()).collect()
    }

    /// Is `k` the name of an internal slot (`\0code`, a private name)?
    pub(crate) fn is_hidden_key(&self, k: Str) -> bool {
        matches!(k.resolve().chars(), Some(Chars::One(b)) if b.first() == Some(&0)) || matches!(k.resolve().chars(), Some(Chars::Two(u)) if u.first() == Some(&0))
    }

    /// Keep the immutable opening shape if every enumerable string key comes from it.
    pub(crate) fn for_in_open(&mut self, recv: Value) -> R<(Value, Value)> {
        if let Some(id) = self.for_in_open_shape(recv) {
            return Ok((recv, Value::for_in_shape(id)));
        }
        self.for_in_snapshot(recv)
    }

    pub(crate) fn for_in_open_shape(&self, recv: Value) -> Option<ShapeId> {
        let o = Realm::obj(recv)?;
        let id = o.shape(&self.shapes);
        if o.is_indexed() || o.has_flag(FOR_IN_EXOTIC | F_LAZYM) || !self.shapes.cacheable(id) || self.shapes.has_indexed_name(id) {
            return None;
        }
        let mut cur = self.proto_of(o);
        while let Some(p) = cur {
            // A pending Lazy::All can run the host and change the enumeration. Use the snapshot path until it has run.
            if p.is_indexed() || p.has_flag(FOR_IN_EXOTIC)
                || (p.has_flag(F_LAZYM) && !self.hs_all_asked(p))
                || self.shapes.may_have_enumerable(p.shape(&self.shapes))
            {
                return None;
            }
            cur = self.proto_of(p);
        }
        Some(id)
    }

    /// Snapshot enumerable string keys in receiver and prototype order. Non-enumerable own keys still shadow inherited keys.
    #[cold]
    fn for_in_snapshot(&mut self, recv: Value) -> R<(Value, Value)> {
        if recv.is_undefined() || recv.is_null() {
            return Ok((Value::UNDEFINED, self.new_array(&[])));
        }
        let obj = self.to_object(recv)?;
        let keys = self.for_in_ordinary_snapshot(obj).map_or_else(|| self.for_in_exotic_snapshot(obj), Ok)?;
        Ok((obj.value(), self.new_array(&keys)))
    }

    /// Prove that descriptor reads need no host calls or traps before bypassing them.
    fn for_in_ordinary_snapshot(&self, obj: Obj) -> Option<Vec<Value>> {
        if obj.has_flag(FOR_IN_EXOTIC | F_ARGS | F_LAZYM) {
            return None;
        }
        let mut inherited = false;
        let mut cur = self.proto_of(obj);
        while let Some(p) = cur {
            if p.has_flag(FOR_IN_EXOTIC | F_ARGS) || (p.has_flag(F_LAZYM) && !self.hs_all_asked(p)) {
                return None;
            }
            if !inherited {
                let id = p.shape(&self.shapes);
                inherited = (p.is_indexed() && !p.is_empty() && !p.indices().is_empty())
                    || (self.shapes.may_have_enumerable(id) && self.shapes.entries(id)
                        .any(|e| e.attrs() & A_E != 0 && !e.key().is_symbol() && !self.is_hidden_key(e.key())));
            }
            cur = self.proto_of(p);
        }
        let mut keys = Vec::new();
        if inherited {
            let mut seen = HashSet::new();
            let mut cur = Some(obj);
            while let Some(o) = cur {
                self.for_in_ordinary_keys(o, &mut keys, Some(&mut seen));
                cur = self.proto_of(o);
            }
        } else {
            self.for_in_ordinary_keys(obj, &mut keys, None);
        }
        Some(keys)
    }

    fn for_in_ordinary_keys(&self, o: Obj, keys: &mut Vec<Value>, mut seen: Option<&mut HashSet<u64>>) {
        let start = keys.len();
        let mut indices = if o.is_indexed() { o.indices() } else { Vec::new() };
        if let Some(seen) = seen.as_deref_mut() {
            indices.retain(|&i| seen.insert(Key::Idx(i).as_value().bits()));
            if self.is_array(o) {
                seen.insert(self.k_length.value().bits());
            }
        }
        let ordered = indices.len();
        for e in self.shapes.entries(o.shape(&self.shapes)) {
            let enumerable = e.attrs() & A_E != 0;
            if !enumerable && seen.is_none() {
                continue;
            }
            let k = e.key();
            if k.is_symbol() || self.is_hidden_key(k) {
                continue;
            }
            let index = atom_index(k);
            let key = index.map_or(Key::Name(k), Key::Idx).as_value();
            if seen.as_deref_mut().is_some_and(|seen| !seen.insert(key.bits())) || !enumerable {
                continue;
            }
            if let Some(i) = index {
                indices.push(i);
            } else {
                keys.push(key);
            }
        }
        if indices.len() > ordered {
            indices.sort_unstable();
        }
        if keys.len() == start {
            keys.extend(indices.into_iter().map(|i| Key::Idx(i).as_value()));
        } else if !indices.is_empty() {
            keys.splice(start..start, indices.into_iter().map(|i| Key::Idx(i).as_value()));
        }
    }

    fn for_in_exotic_snapshot(&mut self, obj: Obj) -> R<Vec<Value>> {
        let mut keys = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = Some(obj);
        while let Some(o) = cur {
            for name in self.own_key_list_h(o, false)? {
                let key = self.key_of(name)?;
                if seen.insert(key.as_value().bits()) && self.get_own_h(o, key)?.is_some_and(|p| p.attrs() & A_E != 0) {
                    keys.push(name);
                }
            }
            cur = self.proto_of(o);
        }
        Ok(keys)
    }

    /// [`Realm::for_in_next`] while the object keeps its opening shape: no code of the page runs. `None`: take all the steps.
    #[inline(never)]
    pub(crate) fn for_in_quick(&self, keys: Value, source: Value, cursor: Value) -> Option<Option<(Value, i32)>> {
        let (id, mut cursor) = (keys.as_for_in_shape()?, cursor.as_int()?);
        let o = Realm::obj(source)?;
        if cursor < 0 || o.shape(&self.shapes) != id || o.has_flag(F_HOST | F_LAZYM | F_LAZYTAB) {
            return None;
        }
        while let Some(e) = self.shapes.tree_entries(id).get(cursor as usize) {
            cursor += 1;
            let k = e.key();
            if e.attrs() & A_E != 0 && !k.is_symbol() && !self.is_hidden_key(k) {
                return Some(Some((k.value(), cursor)));
            }
        }
        Some(None)
    }

    /// Advance to an opening key. After a shape change, a complemented cursor keeps the loop in descriptor-checking mode.
    pub(crate) fn for_in_next(&mut self, keys: Value, source: Value, mut cursor: i32) -> R<Option<(Value, i32)>> {
        let source = Realm::obj(source);
        if let Some(id) = keys.as_for_in_shape() {
            let o = source.expect("shaped for-in source");
            // The opening keys are all own keys. Changes elsewhere in the prototype chain cannot hide an unchanged own key.
            let guarded = cursor >= 0 && o.shape(&self.shapes) == id && !o.has_flag(F_HOST | F_LAZYM | F_LAZYTAB);
            if cursor < 0 {
                cursor = !cursor;
            }
            while let Some(e) = self.shapes.tree_entries(id).get(cursor as usize).copied() {
                cursor += 1;
                let k = e.key();
                if e.attrs() & A_E == 0 || k.is_symbol() || self.is_hidden_key(k) {
                    continue;
                }
                if guarded || self.for_in_has(source, Key::Name(k))? {
                    return Ok(Some((k.value(), if guarded { cursor } else { !cursor })));
                }
            }
        } else {
            let keys = Realm::obj(keys).expect("for-in keys");
            while let Some(name) = keys.get_element(cursor as u32) {
                cursor += 1;
                let index = name.as_f64().map(|i| i as u32);
                let key = match index {
                    Some(i) => Key::Idx(i),
                    None => self.key_of(name)?,
                };
                if self.for_in_has(source, key)? {
                    let name = match index {
                        Some(i) => self.string(&i.to_string()),
                        None => name,
                    };
                    return Ok(Some((name, cursor)));
                }
            }
        }
        Ok(None)
    }

    /// A key deleted before its turn is skipped.
    fn for_in_has(&mut self, mut cur: Option<Obj>, key: Key) -> R<bool> {
        while let Some(o) = cur {
            if let Some(own) = self.get_own_h(o, key)? {
                return Ok(own.attrs() & A_E != 0);
            }
            cur = self.proto_of(o);
        }
        Ok(false)
    }

    // ---- extensibility, seal, freeze ----

    /// `seal` (`freeze` false) or `freeze`: no new property, no property configurable, and for `freeze` no data property writable.
    pub(crate) fn lock(&mut self, o: Obj, freeze: bool) -> R<()> {
        if o.is_kind(K_PROXY) {
            if !self.prevent_extensions_internal(o)? {
                return self.type_error("cannot prevent extensions");
            }
            for v in self.proxy_keys(o)? {
                let key = self.key_of(v)?;
                let w = if freeze {
                    let Some(d) = self.get_own_h(o, key)? else { continue };
                    matches!(d, Own::Data(..)).then_some(false)
                } else {
                    None
                };
                if !self.define_own(o, key, &Desc { c: Some(false), w, ..Desc::default() })? {
                    return self.type_error("cannot lock property");
                }
            }
            return Ok(());
        }
        self.fn_prep_all(o);
        if !self.prevent_extensions_internal(o)? {
            return self.type_error("cannot prevent extensions on a resizable typed array");
        }
        if freeze && o.is_kind(crate::object::K_TYPED) && !self.typed_immutable(o) && self.typed_len(o) != 0 {
            return self.type_error("cannot freeze a typed array with elements");
        }
        if o.is_indexed() {
            o.set_flag(F_ELEMS_FIXED | if freeze { F_ELEMS_RO | F_LEN_RO } else { 0 });
        }
        let entries: Vec<_> = self.shapes.entries(o.shape(&self.shapes)).collect();
        for e in entries {
            // A private field and an internal slot stay writable: they are not properties.
            if self.is_hidden_key(e.key()) && !e.key().is_symbol() {
                continue;
            }
            let at = e.attrs();
            let new = if at & A_ACC != 0 { at & !A_C } else if freeze { at & !(A_W | A_C) } else { at & !A_C };
            if new != at {
                let vals: Vec<Value> = (0..e.width()).map(|j| o.slot(&self.shapes, e.slot() + j)).collect();
                self.reconfigure(o, e.key(), new, &vals)?;
            }
        }
        Ok(())
    }

    /// Is `o` sealed (`frozen` false) or frozen?
    fn is_locked_internal(&mut self, o: Obj, frozen: bool) -> R<bool> {
        if !o.is_kind(K_PROXY) {
            return Ok(self.is_locked(o, frozen));
        }
        if self.is_extensible_internal(o)? {
            return Ok(false);
        }
        for v in self.proxy_keys(o)? {
            let k = self.key_of(v)?;
            if let Some(d) = self.get_own_h(o, k)?
                && (d.attrs() & A_C != 0 || frozen && matches!(d, Own::Data(_, at) if at & A_W != 0))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn is_locked(&mut self, o: Obj, frozen: bool) -> bool {
        if o.extensible() {
            return false;
        }
        self.fn_prep_all(o);
        if frozen && o.is_kind(crate::object::K_TYPED) && !self.typed_immutable(o) && self.typed_len(o) != 0 {
            return false;
        }
        if o.is_indexed() {
            let has = !o.is_empty() && !o.indices().is_empty();
            if has && (!o.has_flag(F_ELEMS_FIXED) || (frozen && !o.has_flag(F_ELEMS_RO))) {
                return false;
            }
            if frozen && !o.has_flag(F_LEN_RO) {
                return false;
            }
        }
        self.shapes.entries(o.shape(&self.shapes)).all(|e| {
            e.attrs() & A_C == 0 && (!frozen || e.attrs() & A_ACC != 0 || e.attrs() & A_W == 0) || self.is_hidden_key(e.key()) && !e.key().is_symbol()
        })
    }

    // ---- defining ----

    /// An index property of an array in the elements record, with the default attributes, becomes a named property of the shape.
    fn to_slow_index(&mut self, o: Obj) -> R<()> {
        if o.has_flag(F_SLOWIDX) {
            return Ok(());
        }
        let mut at = A_E;
        if !o.has_flag(F_ELEMS_RO) {
            at |= A_W;
        }
        if !o.has_flag(F_ELEMS_FIXED) {
            at |= A_C;
        }
        let len = o.len();
        let items: Vec<(u32, Value)> = o.indices().into_iter().map(|i| (i, o.get_element(i).unwrap_or(Value::UNDEFINED))).collect();
        for (i, v) in items {
            let k = self.idx_atom(i);
            self.add_checked(o, k, at, &[v])?;
        }
        o.set_len(&mut self.heap, 0).expect("memory");
        o.set_len(&mut self.heap, len).expect("memory");
        o.clear_flag(F_ELEMS_RO | F_ELEMS_FIXED);
        o.set_flag(F_SLOWIDX);
        Ok(())
    }

    /// `o.add` that ignores `F_NOEXT` (the caller has checked) and turns a failure into a `RangeError`.
    fn add_checked(&mut self, o: Obj, k: Str, attrs: u8, vals: &[Value]) -> R<()> {
        match o.add(&mut self.heap, &mut self.shapes, k, attrs, vals) {
            Some(_) => Ok(()),
            None => Err(self.error(ErrKind::Range, "out of memory")),
        }
    }

    /// `[[DefineOwnProperty]]` (`ValidateAndApplyPropertyDescriptor`): false when the specification says to refuse.
    pub(crate) fn define_own(&mut self, o: Obj, key: Key, d: &Desc) -> R<bool> {
        if o.is_kind(K_PROXY) {
            return self.proxy_define(o, key, d);
        }
        if o.is_kind(crate::object::K_TYPED)
            && let Some(i) = crate::bi_typed::numeric_key(key)
        {
            let Some(i) = i.filter(|&i| i < self.typed_len(o)) else { return Ok(false) };
            if self.typed_immutable(o) {
                if d.is_accessor() || d.c == Some(true) || d.e == Some(false) || d.w == Some(true) {
                    return Ok(false);
                }
                return Ok(match d.value {
                    None => true,
                    Some(value) => {
                        let current = self.typed_get(o, i)?.expect("in-bounds typed array element");
                        self.same_value(value, current)
                    }
                });
            }
            if d.is_accessor() || d.c == Some(false) || d.e == Some(false) || d.w == Some(false) {
                return Ok(false);
            }
            if let Some(v) = d.value {
                self.typed_set(o, Some(i), v)?;
            }
            return Ok(true);
        }
        self.prepare_own_prototype(o, key)?;
        if let Key::Name(k) = key
            && k == self.k_length
            && self.array_like_length(o).is_some()
            && self.is_array(o)
        {
            return self.define_length(o, d);
        }
        if self.api.hs.active && o.has_flag(crate::object::F_HOST) && let Some(ok) = self.hs_write(o, key, crate::api_host::HsWrite::Define(d))? {
            return Ok(ok);
        }
        let cur = self.get_own(o, key);
        let Some(cur) = cur else {
            if !o.extensible() {
                return Ok(false);
            }
            if let Key::Idx(i) = key
                && o.is_indexed()
                && i >= o.len()
                && o.has_flag(F_LEN_RO)
            {
                return Ok(false);
            }
            let (attrs, vals) = new_property(d);
            return self.create_own(o, key, attrs, &vals).map(|_| true);
        };
        if !self.compatible_property(cur, d) {
            return Ok(false);
        }
        // A compatible definition leaves a virtual, immutable string property as it is.
        if self.has_string_own(o, key) {
            return Ok(true);
        }
        let cat = cur.attrs();
        // The new attributes and values.
        let e_bit = d.e.map_or(cat & A_E, |b| if b { A_E } else { 0 });
        let c_bit = d.c.map_or(cat & A_C, |b| if b { A_C } else { 0 });
        let (attrs, vals): (u8, Vec<Value>) = match cur {
            Own::Data(..) if d.is_accessor() => (A_ACC | e_bit | c_bit, vec![d.get.unwrap_or(Value::UNDEFINED), d.set.unwrap_or(Value::UNDEFINED)]),
            Own::Data(v, _) => (d.w.map_or(cat & A_W, |b| if b { A_W } else { 0 }) | e_bit | c_bit, vec![d.value.unwrap_or(v)]),
            Own::Acc(..) if d.is_data() => (d.w.map_or(0, |b| if b { A_W } else { 0 }) | e_bit | c_bit, vec![d.value.unwrap_or(Value::UNDEFINED)]),
            Own::Acc(g, s, _) => (A_ACC | e_bit | c_bit, vec![d.get.unwrap_or(g), d.set.unwrap_or(s)]),
        };
        self.write_own(o, key, attrs, &vals).map(|_| true)
    }

    pub(crate) fn compatible_property(&mut self, cur: Own, d: &Desc) -> bool {
        let cat = cur.attrs();
        if cat & A_C == 0 {
            if d.c == Some(true) || d.e.is_some_and(|e| e != (cat & A_E != 0)) {
                return false;
            }
            if d.is_accessor() || d.is_data() {
                let cur_acc = matches!(cur, Own::Acc(..));
                if d.is_accessor() != cur_acc && (d.is_accessor() || d.is_data()) {
                    return false;
                }
                match cur {
                    Own::Acc(g, s, _) => {
                        if d.get.is_some_and(|x| !self.same_value(x, g)) || d.set.is_some_and(|x| !self.same_value(x, s)) {
                            return false;
                        }
                    }
                    Own::Data(v, _) => {
                        if cat & A_W == 0 && (d.w == Some(true) || d.value.is_some_and(|x| !self.same_value(x, v))) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// Make a property that the object does not have.
    fn create_own(&mut self, o: Obj, key: Key, attrs: u8, vals: &[Value]) -> R<()> {
        match key {
            Key::Idx(i) if o.is_indexed() && !o.has_flag(F_SLOWIDX) => {
                if attrs == A_W | A_E | A_C {
                    if o.set_element(&mut self.heap, i, vals[0]).is_none() {
                        return Err(self.error(ErrKind::Range, "invalid array length"));
                    }
                    return Ok(());
                }
                self.to_slow_index(o)?;
                self.create_own(o, key, attrs, vals)
            }
            Key::Idx(i) => {
                let k = self.idx_atom(i);
                self.add_checked(o, k, attrs, vals)?;
                if o.is_indexed() && i >= o.len() {
                    o.set_len(&mut self.heap, i + 1).expect("memory");
                }
                Ok(())
            }
            Key::Name(k) => self.add_checked(o, k, attrs, vals),
        }
    }

    /// Replace the attributes and values of a property that exists.
    fn write_own(&mut self, o: Obj, key: Key, attrs: u8, vals: &[Value]) -> R<()> {
        let k = match key {
            Key::Idx(i) if o.is_indexed() && !o.has_flag(F_SLOWIDX) => {
                let uniform = A_E | if o.has_flag(F_ELEMS_RO) { 0 } else { A_W } | if o.has_flag(F_ELEMS_FIXED) { 0 } else { A_C };
                if o.get_element(i).is_some() {
                    if attrs == uniform {
                        o.set_element(&mut self.heap, i, vals[0]).expect("memory");
                        return Ok(());
                    }
                    self.to_slow_index(o)?;
                    return self.write_own(o, key, attrs, vals);
                }
                self.idx_atom(i)
            }
            Key::Idx(i) => self.idx_atom(i),
            Key::Name(k) => k,
        };
        let e = self.shapes.find(o.shape(&self.shapes), k).expect("the property exists");
        if e.attrs() == attrs {
            for (j, &v) in vals.iter().enumerate() {
                o.set_slot(&self.shapes, e.slot() + j as u32, v);
            }
            Ok(())
        } else {
            self.reconfigure(o, k, attrs, vals)
        }
    }

    /// `ArraySetLength` for a descriptor of `length`.
    pub(crate) fn define_length(&mut self, o: Obj, d: &Desc) -> R<bool> {
        let n = if let Some(v) = d.value {
            let first = self.to_number(v)?;
            let n = Self::to_int32(first) as u32;
            // Two abstract conversions can call the object's conversion methods twice.
            let second = if Realm::obj(v).is_some() { self.to_number(v)? } else { first };
            if second != n as f64 {
                return Err(self.error(ErrKind::Range, "invalid array length"));
            }
            Some(n)
        } else {
            None
        };
        if d.c == Some(true) || d.e == Some(true) || d.is_accessor() {
            return Ok(false);
        }
        let ro = o.has_flag(F_LEN_RO);
        let Some(n) = n else {
            if d.w == Some(true) && ro {
                return Ok(false);
            }
            if d.w == Some(false) {
                o.set_flag(F_LEN_RO);
            }
            return Ok(true);
        };
        let ok = if n == o.len() {
            !(ro && d.w == Some(true))
        } else if ro {
            false
        } else {
            self.truncate(o, n)
        };
        if d.w == Some(false) {
            o.set_flag(F_LEN_RO);
        }
        Ok(ok)
    }

    /// Set the length of an array to `n`. A shorter length deletes the elements above it from the top; one that is not configurable stops
    /// the deletion (the length stays above it) and the result is false.
    pub(crate) fn truncate(&mut self, o: Obj, n: u32) -> bool {
        if n >= o.len() {
            o.set_len(&mut self.heap, n).expect("memory");
            return true;
        }
        if o.has_flag(F_SLOWIDX) {
            let mut names: Vec<(u32, Str, bool)> = Vec::new();
            for e in self.shapes.entries(o.shape(&self.shapes)) {
                if let Some(i) = atom_index(e.key())
                    && i >= n
                {
                    names.push((i, e.key(), e.attrs() & A_C != 0));
                }
            }
            names.sort_by_key(|p| std::cmp::Reverse(p.0));
            for (i, k, conf) in names {
                if !conf {
                    o.set_len(&mut self.heap, i + 1).expect("memory");
                    return false;
                }
                o.remove(&mut self.shapes, k);
            }
        } else if o.has_flag(F_ELEMS_FIXED) {
            if let Some(&top) = o.indices().iter().rev().find(|&&i| i >= n) {
                o.set_len(&mut self.heap, top + 1).expect("memory");
                return false;
            }
        }
        o.set_len(&mut self.heap, n).expect("memory");
        true
    }

    // ---- reading a descriptor object ----

    /// The descriptor that the object `d` describes. `Ok(None)` when a field is an accessor property of `d` (it needs a call): the
    /// caller uses a helper of the prelude.
    fn read_desc(&mut self, d: Value) -> R<Option<Desc>> {
        let Some(o) = Realm::obj(d) else { return self.type_error("property description must be an object") };
        let mut out = Desc::default();
        for (name, slot) in [("enumerable", 0), ("configurable", 1), ("value", 2), ("writable", 3), ("get", 4), ("set", 5)] {
            let k = self.intern(name);
            let v = match self.lookup_g(o, k) {
                None => continue,
                Some(Slot::Data(v)) => v,
                Some(Slot::Acc(..)) => return Ok(None),
                Some(Slot::Typed(..)) => continue, // No descriptor field is a numeric index.
                Some(Slot::Proxy(_)) => return crate::bi_reflect::to_desc(self, d).map(Some),
            };
            match slot {
                0 => out.e = Some(Realm::truthy(v)),
                1 => out.c = Some(Realm::truthy(v)),
                2 => out.value = Some(v),
                3 => out.w = Some(Realm::truthy(v)),
                4 => out.get = Some(v),
                _ => out.set = Some(v),
            }
        }
        for f in [out.get, out.set].into_iter().flatten() {
            if !f.is_undefined() && !Realm::obj(f).is_some_and(|f| f.is_callable()) {
                return self.type_error("getter and setter must be functions");
            }
        }
        if out.is_accessor() && out.is_data() {
            return self.type_error("invalid property descriptor: cannot both specify accessors and a value or writable");
        }
        Ok(Some(out))
    }

    /// The descriptor object of an own property.
    pub(crate) fn from_own(&mut self, p: Own) -> Value {
        let d = Obj::new(&mut self.heap, &self.shapes, self.state.s_object).expect("memory");
        let at = p.attrs();
        match p {
            Own::Data(v, _) => {
                self.set_own(d, "value", v);
                self.set_own(d, "writable", Value::bool(at & A_W != 0));
            }
            Own::Acc(g, s, _) => {
                self.set_own(d, "get", g);
                self.set_own(d, "set", s);
            }
        }
        self.set_own(d, "enumerable", Value::bool(at & A_E != 0));
        self.set_own(d, "configurable", Value::bool(at & A_C != 0));
        d.value()
    }

    /// `Set(o, key, v, true)`. When `last` is true, the built-in can tail-call a setter.
    pub(crate) fn set_checked(&mut self, recv: Value, key: Key, v: Value, last: bool) -> R<()> {
        match self.set_prop_g(recv, key, v)? {
            crate::interp_rt::Put::Done => Ok(()),
            crate::interp_rt::Put::Fail => self.type_error("cannot assign to the property"),
            crate::interp_rt::Put::Set(s) if last => {
                self.tail_args.clear();
                self.tail_args.push(v);
                self.tail = Some((s, recv));
                Ok(())
            }
            crate::interp_rt::Put::Set(s) => self.call_function(s, recv, &[v]).map(|_| ()),
        }
    }

    // ---- Object ----

    pub(crate) fn install_object(&mut self) {
        let proto = self.object_proto;
        let c = self.ctor("Object", 1, object_ctor, proto);
        static OBJECT_STATICS: &[Ent] = &[
            m("assign", 2, object_assign),
            m("getOwnPropertyDescriptor", 2, object_own_descriptor),
            m("getOwnPropertyDescriptors", 1, object_own_descriptors),
            m("getOwnPropertyNames", 1, object_own_names),
            m("getOwnPropertySymbols", 1, object_own_symbols),
            m("is", 2, object_is),
            m("preventExtensions", 1, object_prevent_extensions),
            m("seal", 1, object_seal),
            m("create", 2, object_create),
            m("defineProperties", 2, object_define_properties),
            m("defineProperty", 3, object_define_property),
            m("freeze", 1, object_freeze),
            m("getPrototypeOf", 1, object_get_prototype_of),
            m("setPrototypeOf", 2, object_set_prototype_of),
            m("isExtensible", 1, object_is_extensible),
            m("isFrozen", 1, object_is_frozen),
            m("isSealed", 1, object_is_sealed),
            m("keys", 1, object_keys),
            m("entries", 1, object_entries),
            m("fromEntries", 1, object_from_entries),
            script("groupBy", "object_groupBy"),
            m("values", 1, object_values),
            m("hasOwn", 2, object_has_own),
        ];
        self.lazy_table(c, OBJECT_STATICS);
        static OBJECT_PROTO: &[Ent] = &[
            crate::lazy::acc("__proto__", proto_get, proto_set),
            m("__defineGetter__", 2, define_getter),
            m("__defineSetter__", 2, define_setter),
            m("hasOwnProperty", 1, has_own),
            m("__lookupGetter__", 1, lookup_getter),
            m("__lookupSetter__", 1, lookup_setter),
            m("isPrototypeOf", 1, is_prototype_of),
            m("propertyIsEnumerable", 1, property_is_enumerable),
            m("toString", 0, object_to_string),
            m("valueOf", 0, object_value_of),
            m("toLocaleString", 0, to_locale_string),
        ];
        self.lazy_table(proto, OBJECT_PROTO);
    }
}

/// The attributes and values that a descriptor gives to a new property (a missing field is false or `undefined`).
pub(crate) fn new_property(d: &Desc) -> (u8, Vec<Value>) {
    let ec = d.e.map_or(0, |b| if b { A_E } else { 0 }) | d.c.map_or(0, |b| if b { A_C } else { 0 });
    if d.is_accessor() {
        (A_ACC | ec, vec![d.get.unwrap_or(Value::UNDEFINED), d.set.unwrap_or(Value::UNDEFINED)])
    } else {
        (d.w.map_or(0, |b| if b { A_W } else { 0 }) | ec, vec![d.value.unwrap_or(Value::UNDEFINED)])
    }
}

/// `ToObject` for the built-ins here: an object stays; a string, number or boolean has no own properties but a string's characters.
fn to_obj(rt: &mut Realm, v: Value) -> R<Value> {
    if v.is_undefined() || v.is_null() {
        return rt.type_error("cannot convert undefined or null to an object");
    }
    Ok(v)
}

fn object_ctor(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    // `new Object()` from `super()` of a class that extends it: the prototype comes from `new.target`, and the argument is not read.
    // `Object(v)` and `new Object(v)` give `ToObject(v)`: an object is itself, a primitive gets a wrapper.
    let a = arg(args, 0);
    if !a.is_undefined() && !a.is_null() && (Realm::obj(rt.nt).is_none() || rt.nt == rt.callee) {
        return Ok(rt.to_object(a)?.value());
    }
    if Realm::obj(rt.nt).is_none() && Realm::obj(a).is_some() {
        return Ok(a);
    }
    let proto = rt.new_proto()?;
    let shape = rt.shapes.root(Layout::Object, Some(proto.cell()), 4);
    Ok(Obj::new(&mut rt.heap, &rt.shapes, shape).expect("memory").value())
}

pub(crate) fn object_keys(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = to_obj(rt, arg(args, 0))?;
    rt.own_keys(v)
}

/// The own enumerable keys of `v` and the value of each. A getter is a call: `Err` through `Ok(None)` when one is met.
fn own_pairs(rt: &mut Realm, v: Value) -> R<Option<Vec<(Value, Value)>>> {
    let o = to_obj(rt, v)?;
    if let Some(p) = Realm::obj(o).filter(|o| o.is_kind(K_PROXY)) {
        return rt.proxy_pairs(p, false).map(Some);
    }
    let keys = rt.own_keys(o)?;
    let ko = Realm::obj(keys).expect("an array");
    let mut out = Vec::with_capacity(ko.len() as usize);
    for i in 0..ko.len() {
        let k = ko.get_element(i).expect("a key");
        let key = rt.key_of(k)?;
        match rt.get_own_of(v, key)? {
            Some(Own::Acc(..)) => return Ok(None),
            Some(Own::Data(x, _)) => out.push((k, x)),
            None => {}
        }
    }
    Ok(Some(out))
}

fn object_values(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let Some(p) = own_pairs(rt, arg(args, 0))? else { return rt.helper(H_PAIRS, &[Value::int(0), arg(args, 0)]) };
    let v: Vec<Value> = p.into_iter().map(|p| p.1).collect();
    Ok(rt.new_array(&v))
}

fn object_entries(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let Some(pairs) = own_pairs(rt, arg(args, 0))? else { return rt.helper(H_PAIRS, &[Value::int(1), arg(args, 0)]) };
    let v: Vec<Value> = pairs.into_iter().map(|p| rt.new_array(&[p.0, p.1])).collect();
    Ok(rt.new_array(&v))
}

/// Does any enumerable own property of `v` or any setter on the target path need a call? (Then `assign` uses the helper.)
fn has_accessor(rt: &mut Realm, v: Value) -> bool {
    let Some(o) = Realm::obj(v) else { return false };
    rt.shapes.entries(o.shape(&rt.shapes)).any(|e| e.attrs() & A_ACC != 0 && e.attrs() & A_E != 0)
}

fn object_assign(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let target = rt.to_object(arg(args, 0))?.value();
    if let Some(o) = Realm::obj(target).filter(|o| o.is_kind(K_PROXY)) {
        return assign_to_proxy(rt, o, &args[1..]);
    }
    let mut rest = args.get(1..).unwrap_or(&[]);
    while let [src, more @ ..] = rest
        && (src.is_undefined() || src.is_null() || Realm::obj(target).zip(Realm::obj(*src)).map_or(Ok(false), |(t, s)| rt.copy_plain(t, s, true))?)
    {
        rest = more;
    }
    if rest.is_empty() {
        return Ok(target);
    }
    let args = &[&[target], rest].concat()[..];
    let slow = args.iter().skip(1).any(|&s| has_accessor(rt, s)) || {
        // A setter on the target or its prototypes, or a getter on the keys, needs the helper.
        let mut chain = Realm::obj(target);
        let mut found = false;
        while let Some(c) = chain {
            if has_any_accessor(rt, c) {
                found = true;
                break;
            }
            chain = rt.proto_of(c);
        }
        found
    };
    if slow {
        return rt.helper(H_ASSIGN, args);
    }
    for &src in args.iter().skip(1) {
        if src.is_undefined() || src.is_null() {
            continue;
        }
        if let Some(p) = Realm::obj(src).filter(|o| o.is_kind(K_PROXY)) {
            rt.assign_proxy_source(target, p)?;
            continue;
        }
        let Some(pairs) = own_pairs(rt, src)? else { return rt.helper(H_ASSIGN, args) };
        for (k, v) in pairs {
            let key = rt.key_of(k)?;
            rt.set_checked(target, key, v, false)?;
        }
        for k in Realm::obj(src).map(|o| rt.own_symbol_list(o, true)).unwrap_or_default() {
            let key = rt.key_of(k)?;
            match rt.get_own_of(src, key)? {
                Some(Own::Data(v, _)) => rt.set_checked(target, key, v, false)?,
                _ => return rt.helper(H_ASSIGN, args),
            }
        }
    }
    Ok(target)
}

fn assign_to_proxy(rt: &mut Realm, target: Obj, sources: &[Value]) -> R<Value> {
    let recv = target.value();
    for &src in sources {
        if src.is_undefined() || src.is_null() {
            continue;
        }
        let o = rt.to_object(src)?;
        rt.assign_proxy_source(recv, o)?;
    }
    Ok(recv)
}

fn has_any_accessor(rt: &Realm, o: Obj) -> bool {
    rt.shapes.entries(o.shape(&rt.shapes)).any(|e| e.attrs() & A_ACC != 0)
}

fn object_create(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let p = arg(args, 0);
    let proto = match (Realm::obj(p), p.is_null()) {
        (Some(o), _) => Some(o.cell()),
        (None, true) => None,
        _ => return rt.type_error("object prototype may only be an object or null"),
    };
    let shape = rt.shapes.root(Layout::Object, proto, 4);
    let o = Obj::new(&mut rt.heap, &rt.shapes, shape).expect("memory");
    if !arg(args, 1).is_undefined() {
        // A tail call to the native or the helper would lose `o`: define here, and let the helper return `o` in the slow case.
        return define_all(rt, o, arg(args, 1));
    }
    Ok(o.value())
}

/// `ObjectDefineProperties(o, props)`. The result is `o` (a helper's result too).
fn define_all(rt: &mut Realm, o: Obj, props: Value) -> R<Value> {
    let props = to_obj(rt, props)?;
    let keys = rt.own_keys(props)?;
    let ko = Realm::obj(keys).expect("an array");
    let mut work: Vec<(Key, Desc)> = Vec::new();
    let syms = Realm::obj(props).map(|o| rt.own_symbol_list(o, true)).unwrap_or_default();
    for kv in (0..ko.len()).map(|i| ko.get_element(i).expect("a key")).chain(syms) {
        let key = rt.key_of(kv)?;
        let Some(Own::Data(dv, _)) = rt.get_own_of(props, key)? else { return rt.helper(H_DEFINE_ALL, &[o.value(), props]) };
        let Some(d) = rt.read_desc(dv)? else { return rt.helper(H_DEFINE_ALL, &[o.value(), props]) };
        work.push((key, d));
    }
    for (key, d) in work {
        if !rt.define_own(o, key, &d)? {
            return rt.type_error("cannot redefine property");
        }
    }
    Ok(o.value())
}

pub(crate) fn object_define_property(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let Some(o) = Realm::obj(arg(args, 0)) else { return rt.type_error("Object.defineProperty called on a non-object") };
    let key = rt.key_of(arg(args, 1))?;
    let Some(d) = rt.read_desc(arg(args, 2))? else { return rt.helper(H_DEFINE, args) };
    if !rt.define_own(o, key, &d)? {
        return rt.type_error("cannot redefine property");
    }
    Ok(o.value())
}

fn object_define_properties(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let Some(o) = Realm::obj(arg(args, 0)) else { return rt.type_error("Object.defineProperties called on a non-object") };
    define_all(rt, o, arg(args, 1))
}

fn object_own_symbols(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = to_obj(rt, arg(args, 0))?;
    let list = match Realm::obj(v) {
        Some(o) if o.is_kind(K_PROXY) => rt.proxy_keys(o)?.into_iter().filter(|v| Realm::sym_of(*v).is_some()).collect(),
        Some(o) => rt.own_symbol_list(o, false),
        None => Vec::new(),
    };
    Ok(rt.new_array(&list))
}

pub(crate) fn object_get_prototype_of(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = arg(args, 0);
    if let Some(o) = Realm::obj(v) {
        return Ok(rt.get_proto_internal(o)?.map_or(Value::NULL, |p| p.value()));
    }
    Ok(if Realm::str_of(v).is_some() {
        rt.string_proto.value()
    } else if v.is_number() {
        rt.number_proto.value()
    } else if v.as_bool().is_some() {
        rt.boolean_proto.value()
    } else if v.is_bigint() {
        rt.bigint_intrinsics().1.value()
    } else if Realm::sym_of(v).is_some() {
        rt.fn_props(rt.symbol_proto);
        rt.symbol_proto.value()
    } else {
        return rt.type_error("cannot convert undefined or null to an object");
    })
}

pub(crate) fn object_set_prototype_of(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let (v, p) = (arg(args, 0), arg(args, 1));
    if v.is_undefined() || v.is_null() {
        return rt.type_error("Object.setPrototypeOf called on null or undefined");
    }
    if Realm::obj(p).is_none() && !p.is_null() {
        return rt.type_error("object prototype may only be an object or null");
    }
    if let Some(o) = Realm::obj(v)
        && !rt.set_proto_checked(o, Realm::obj(p))?
    {
        return rt.type_error("cannot change the prototype of this object");
    }
    Ok(v)
}

impl Realm {
    /// `[[SetPrototypeOf]]`: false when the object is not extensible (and the prototype differs) or the change would make a cycle.
    pub(crate) fn set_proto_checked(&mut self, o: Obj, p: Option<Obj>) -> R<bool> {
        if o.is_kind(K_PROXY) {
            return self.proxy_set_proto(o, p);
        }
        if self.proto_of(o) == p {
            return Ok(true);
        }
        // `Object.prototype` is an immutable prototype exotic object.
        if !o.extensible() || o == self.object_proto {
            return Ok(false);
        }
        let mut c = p;
        while let Some(x) = c {
            if x == o {
                return Ok(false);
            }
            if x.is_kind(K_PROXY) {
                break;
            }
            c = self.proto_of(x);
        }
        o.set_proto(&mut self.shapes, p.map(|p| p.cell()));
        Ok(true)
    }
}

pub(crate) fn object_own_names(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = to_obj(rt, arg(args, 0))?;
    if let Some(s) = Realm::str_of(v) {
        let mut out: Vec<Value> = (0..s.len()).map(|i| rt.string(&i.to_string())).collect();
        out.push(rt.k_length.value());
        return Ok(rt.new_array(&out));
    }
    let Some(o) = Realm::obj(v) else { return Ok(rt.new_array(&[])) };
    let out = rt.own_key_list_h(o, false)?;
    Ok(rt.new_array(&out))
}

pub(crate) fn object_own_descriptor(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = to_obj(rt, arg(args, 0))?;
    let key = rt.key_of(arg(args, 1))?;
    Ok(match rt.get_own_asked(v, key)? {
        Some(p) => rt.from_own(p),
        None => Value::UNDEFINED,
    })
}

fn object_own_descriptors(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let o = rt.to_object(arg(args, 0))?;
    let out = Obj::new(&mut rt.heap, &rt.shapes, rt.state.s_object).expect("memory");
    let keys = rt.all_own_keys(o)?;
    for k in keys {
        let key = rt.key_of(k)?;
        if let Some(p) = rt.get_own_h(o, key)? {
            let d = rt.from_own(p);
            rt.define(out, key, d)?;
        }
    }
    Ok(out.value())
}

fn object_is(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    Ok(Value::bool(rt.same_value(arg(args, 0), arg(args, 1))))
}

fn object_prevent_extensions(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = arg(args, 0);
    if let Some(o) = Realm::obj(v) && !rt.prevent_extensions_internal(o)? {
        return rt.type_error(if o.is_kind(crate::object::K_TYPED) {
            "cannot prevent extensions on a resizable typed array"
        } else {
            "cannot prevent extensions"
        });
    }
    Ok(v)
}

fn object_is_extensible(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    Ok(Value::bool(match Realm::obj(arg(args, 0)) {
        Some(o) => rt.is_extensible_internal(o)?,
        None => false,
    }))
}

fn object_freeze(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = arg(args, 0);
    if let Some(o) = Realm::obj(v) {
        rt.lock(o, true)?;
    }
    Ok(v)
}

fn object_seal(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let v = arg(args, 0);
    if let Some(o) = Realm::obj(v) {
        rt.lock(o, false)?;
    }
    Ok(v)
}

fn object_is_frozen(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    Ok(Value::bool(match Realm::obj(arg(args, 0)) {
        Some(o) => rt.is_locked_internal(o, true)?,
        None => true,
    }))
}

fn object_is_sealed(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    Ok(Value::bool(match Realm::obj(arg(args, 0)) {
        Some(o) => rt.is_locked_internal(o, false)?,
        None => true,
    }))
}

fn object_has_own(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    if let Some(own) = rt.own_attrs_quick(arg(args, 0), arg(args, 1)) {
        return Ok(Value::bool(own.is_some()));
    }
    let v = to_obj(rt, arg(args, 0))?;
    let key = rt.key_of(arg(args, 1))?;
    Ok(Value::bool(rt.get_own_asked(v, key)?.is_some()))
}

fn object_from_entries(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let out = Obj::new(&mut rt.heap, &rt.shapes, rt.state.s_object).expect("memory");
    let (it, next) = rt.iter_open_generic(arg(args, 0))?;
    while let Some(entry) = rt.iter_step(it, next)? {
        rt.fuel = rt.fuel.checked_sub(1).ok_or(crate::interp::STOP)?;
        if let Err(e) = from_entry(rt, out, entry) {
            if e != crate::interp::STOP {
                rt.iter_close(it, next, true)?;
            }
            return Err(e);
        }
    }
    Ok(out.value())
}

fn from_entry(rt: &mut Realm, out: Obj, entry: Value) -> R<()> {
    if Realm::obj(entry).is_none() {
        return rt.type_error("an entry is not an object");
    }
    let key = rt.get_prop(entry, Key::Idx(0))?;
    let value = rt.get_prop(entry, Key::Idx(1))?;
    let key = rt.key_of(key)?;
    rt.define(out, key, value)
}

fn this_object(rt: &mut Realm, this: Value) -> R<Value> {
    to_obj(rt, this)
}

fn has_own(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    if let Some(own) = rt.own_attrs_quick(this, arg(args, 0)) {
        return Ok(Value::bool(own.is_some()));
    }
    let key = rt.key_of(arg(args, 0))?;
    let v = this_object(rt, this)?;
    Ok(Value::bool(rt.get_own_asked(v, key)?.is_some()))
}

fn property_is_enumerable(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    if let Some(own) = rt.own_attrs_quick(this, arg(args, 0)) {
        return Ok(Value::bool(own.is_some_and(|a| a & A_E != 0)));
    }
    let key = rt.key_of(arg(args, 0))?;
    let v = this_object(rt, this)?;
    Ok(Value::bool(rt.get_own_of(v, key)?.is_some_and(|p| p.attrs() & A_E != 0)))
}

fn define_accessor_method(rt: &mut Realm, this: Value, args: &[Value], setter: bool) -> R<Value> {
    let v = this_object(rt, this)?;
    let f = arg(args, 1);
    if !Realm::obj(f).is_some_and(|f| f.is_callable()) {
        return rt.type_error("the accessor is not a function");
    }
    let key = rt.key_of(arg(args, 0))?;
    if let Some(o) = Realm::obj(v) {
        let d = Desc { get: (!setter).then_some(f), set: setter.then_some(f), e: Some(true), c: Some(true), ..Desc::default() };
        if !rt.define_own(o, key, &d)? {
            return rt.type_error("cannot define the accessor");
        }
    }
    Ok(Value::UNDEFINED)
}

fn define_getter(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    define_accessor_method(rt, this, args, false)
}

fn define_setter(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    define_accessor_method(rt, this, args, true)
}

fn lookup_accessor(rt: &mut Realm, this: Value, args: &[Value], setter: bool) -> R<Value> {
    let v = this_object(rt, this)?;
    let key = rt.key_of(arg(args, 0))?;
    let mut c = Realm::obj(v);
    while let Some(o) = c {
        if o.is_kind(crate::object::K_TYPED) && let Some(i) = crate::bi_typed::numeric_key(key)
            && i.is_some_and(|i| i < rt.typed_len(o))
        {
            return Ok(Value::UNDEFINED);
        }
        match rt.get_own(o, key) {
            Some(Own::Acc(g, s, _)) => return Ok(if setter { s } else { g }),
            Some(Own::Data(..)) => return Ok(Value::UNDEFINED),
            None => {}
        }
        c = rt.proto_of(o);
    }
    Ok(Value::UNDEFINED)
}

fn lookup_getter(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    lookup_accessor(rt, this, args, false)
}

fn lookup_setter(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    lookup_accessor(rt, this, args, true)
}

/// An answer of `Object.prototype.toString` ([`Realm::tags`]): for a receiver with the shape id (or `K_STR`, `K_NUM`, `K_BOOL`) `key` and the
/// flag bits `bits`. `hit` is where the chain has `@@toStringTag`, and `tag` its value at that time. It is valid while the epoch is the
/// current one (`ProtoHit`) and the slot has the same value. A collection bumps the epoch, so no entry needs a mark.
pub(crate) struct TagHit {
    key: u32,
    bits: u32,
    hit: ProtoHit,
    tag: Value,
    out: Value,
}

/// Entries of [`Realm::tags`], a power of two.
const TAGS: usize = 256;

/// The header bits that, with the shape, choose the built-in tag and how the chain is read.
const TAG_BITS: u32 = F_KIND | F_CALLABLE | F_ARGS | F_HOST | F_LAZYM;

pub(crate) fn object_to_string(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    if this.is_undefined() || this.is_null() {
        return Ok(tag_text(rt, if this.is_null() { "Null" } else { "Undefined" }));
    }
    // The key of the answer, and the object where the chain starts. None: the answer depends on more than the shape and the flags.
    let place = match Realm::obj(this) {
        Some(o) => {
            let id = o.shape(&rt.shapes);
            let odd = o.is_kind(crate::object::K_WRAP) || o.is_kind(K_PROXY) || o.has_flag(F_HOST) && rt.hs_first(o) || !rt.shapes.cacheable(id);
            (!odd).then(|| (id.raw(), o.flags() & TAG_BITS))
        }
        None => rt.prim_key(this).map(|(key, _)| (key, 0)),
    };
    if let Some((key, bits)) = place
        && let Some(Some(h)) = rt.tags.get(key as usize % TAGS)
        && (h.key, h.bits) == (key, bits)
        && rt.proto_now(&h.hit) == Some(h.tag)
    {
        return Ok(h.out);
    }
    let builtin = builtin_tag(rt, this)?;
    let name = rt.wk[crate::bi_symbol::TO_STRING_TAG];
    if let Some((key, bits)) = place
        && let Some((hit, tag)) = chain_tag(rt, this, name)
    {
        let out = tag_of(rt, tag, builtin);
        if rt.tags.is_empty() {
            rt.tags.resize_with(TAGS, || None);
        }
        // The text was made after `hit`: a collection in between makes the entry stale.
        rt.tags[key as usize % TAGS] = Some(TagHit { key, bits, hit, tag, out });
        return Ok(out);
    }
    let tag = rt.get_prop(this, Key::Name(name))?;
    Ok(tag_of(rt, tag, builtin))
}

/// Where the chain of `this` has `@@toStringTag` and the value there. None: the value itself has it, it is a getter, or the host may answer.
fn chain_tag(rt: &mut Realm, this: Value, name: Str) -> Option<(ProtoHit, Value)> {
    let start = match Realm::obj(this) {
        Some(o) => {
            // Two objects of one shape can differ here: the prototype objects of the errors are no errors.
            if rt.shapes.find(o.shape(&rt.shapes), name).is_some() || rt.has_error_proto(o) {
                return None;
            }
            rt.proto_of(o)
        }
        None => rt.prim_key(this).map(|k| k.1),
    };
    let hit = rt.proto_target(start, name, false)?;
    if Realm::obj(this).is_some_and(|o| o.has_flag(F_HOST | F_LAZYM)) && rt.is_nothing(hit.holder) {
        return None;
    }
    rt.proto_now(&hit).map(|v| (hit, v))
}

/// The result for the value `tag` of `@@toStringTag`: a string replaces the built-in tag.
fn tag_of(rt: &mut Realm, tag: Value, builtin: &str) -> Value {
    let own = Realm::str_of(tag).map(|s| rt.text(s));
    tag_text(rt, own.as_deref().unwrap_or(builtin))
}

/// An atom, so that a script compares it with a literal by address.
fn tag_text(rt: &mut Realm, tag: &str) -> Value {
    rt.intern(&format!("[object {tag}]")).value()
}

fn builtin_tag(rt: &mut Realm, this: Value) -> R<&'static str> {
    Ok(if Realm::str_of(this).is_some() {
        "String"
    } else if this.is_number() {
        "Number"
    } else if this.as_bool().is_some() {
        "Boolean"
    } else if let Some(o) = Realm::obj(this) {
        if let Some(p) = rt.prim_of(this) {
            if Realm::str_of(p).is_some() {
                "String"
            } else if p.is_number() {
                "Number"
            } else if p.is_bigint() || Realm::sym_of(p).is_some() {
                "Object"
            } else {
                "Boolean"
            }
        } else if o.is_callable() {
            "Function"
        } else if rt.is_array_value(this)? {
            "Array"
        } else if rt.is_error(this) {
            "Error"
        } else if o.is_kind(crate::object::K_REGEXP) {
            "RegExp"
        } else if o.is_kind(crate::object::K_DATE) {
            "Date"
        } else if o.is_indexed() {
            "Arguments"
        } else {
            "Object"
        }
    } else {
        "Object"
    })
}

fn object_value_of(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    to_obj(rt, this)
}

/// `Object.prototype.toLocaleString`: `this.toString()`, through the tail channel.
fn to_locale_string(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    to_obj(rt, this)?;
    let f = rt.get_prop(this, Key::Name(rt.k_to_string))?;
    rt.tail_args.clear();
    rt.tail = Some((f, this));
    Ok(Value::UNDEFINED)
}

fn is_prototype_of(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let Some(mut o) = Realm::obj(arg(args, 0)) else { return Ok(Value::FALSE) };
    let Some(p) = Realm::obj(this_object(rt, this)?) else { return Ok(Value::FALSE) };
    while let Some(n) = rt.get_proto_internal(o)? {
        if n == p {
            return Ok(Value::TRUE);
        }
        o = n;
    }
    Ok(Value::FALSE)
}

/// The getter of `Object.prototype.__proto__`.
fn proto_get(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    if this.is_undefined() || this.is_null() {
        return rt.type_error("cannot convert undefined or null to an object");
    }
    object_get_prototype_of(rt, Value::UNDEFINED, &[this])
}

/// The setter of `Object.prototype.__proto__`: a value that is not an object or `null`, or a receiver that is not an object, changes nothing.
fn proto_set(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    if this.is_undefined() || this.is_null() {
        return rt.type_error("cannot convert undefined or null to an object");
    }
    let p = arg(args, 0);
    if Realm::obj(this).is_some() && (p.is_null() || Realm::obj(p).is_some()) {
        object_set_prototype_of(rt, Value::UNDEFINED, &[this, p])?;
    }
    Ok(Value::UNDEFINED)
}

/// `set(target, key, value)` for the helpers: `Set(target, key, value, true)`.
pub(crate) fn set_strict(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let key = rt.key_of(arg(args, 1))?;
    rt.set_checked(arg(args, 0), key, arg(args, 2), true)?;
    Ok(Value::UNDEFINED)
}

#[cfg(test)]
#[path = "bi_object_has_own_tests.rs"]
mod has_own_tests;

#[cfg(test)]
#[path = "bi_object_tag_tests.rs"]
mod tag_tests;
