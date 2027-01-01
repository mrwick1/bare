//! The numeric typed arrays. Indexed properties and methods use the same view
//! bounds and conversions as the host byte interface.
use crate::bi_buffer::{
    View, buffer_slot, construct, instance_proto, integer, make_ctor, native_param, plain_proto, quick_bytes, quick_bytes_mut, range,
    relative, species, species_ctor, to_index,
};
use crate::bi_symbol::{ITERATOR, SPECIES, TO_STRING_TAG};
use crate::builtins::arg;
use crate::interp_rt::{ErrKind, Key, R, Realm};
use crate::lazy::{getter, indexed, late_table, m, sym_getter, sym_same};
use crate::object::{K_ARRAY_ITER, K_BUFFER, K_TYPED, Obj};
use crate::string::Chars;
use crate::value::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum Element {
    I8,
    U8,
    U8C,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
    BI64,
    BU64,
    F16,
}

impl Element {
    pub(crate) fn from_id(id: i32) -> Self {
        use Element::*;
        [I8, U8, U8C, I16, U16, I32, U32, F32, F64, BI64, BU64, F16][id as usize]
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::I8 => "Int8Array",
            Self::U8 => "Uint8Array",
            Self::U8C => "Uint8ClampedArray",
            Self::I16 => "Int16Array",
            Self::U16 => "Uint16Array",
            Self::I32 => "Int32Array",
            Self::U32 => "Uint32Array",
            Self::F16 => "Float16Array",
            Self::F32 => "Float32Array",
            Self::F64 => "Float64Array",
            Self::BI64 => "BigInt64Array",
            Self::BU64 => "BigUint64Array",
        }
    }

    pub(crate) fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 | Self::U8C => 1,
            Self::I16 | Self::U16 | Self::F16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 | Self::BI64 | Self::BU64 => 8,
        }
    }

    pub(crate) fn is_big(self) -> bool {
        matches!(self, Self::BI64 | Self::BU64)
    }

    fn big_parts(self, bits: u64) -> (bool, u64) {
        if self == Self::BI64 && (bits as i64) < 0 {
            (true, bits.wrapping_neg())
        } else {
            (false, bits)
        }
    }

    pub(crate) fn value(self, rt: &mut Realm, bits: u64) -> R<Value> {
        if !self.is_big() {
            return Ok(Realm::num(f64::from_bits(bits)));
        }
        let (neg, mag) = self.big_parts(bits);
        let limb = [mag];
        rt.make_bigint(crate::bigint::Sv { neg, mag: &limb[..usize::from(mag != 0)] })
    }

    pub(crate) fn convert(self, rt: &mut Realm, v: Value) -> R<u64> {
        if !self.is_big() {
            return rt.to_number(v).map(f64::to_bits);
        }
        let v = rt.to_bigint(v)?;
        let b = Realm::big_of(v).expect("BigInt conversion");
        let a = b.bigint();
        let low = a.mag.first().copied().unwrap_or(0);
        Ok(if a.neg { low.wrapping_neg() } else { low })
    }

    /// The Number bits or the full integer bits, according to the element type.
    #[inline(always)]
    pub(crate) fn read(self, bytes: &[u8], little: bool) -> u64 {
        let bits = match (bytes, little) {
            // Fixed widths: no call to `memcpy` for each element.
            ([a], _) => *a as u64,
            ([a, b], true) => u16::from_le_bytes([*a, *b]) as u64,
            ([a, b, c, d], true) => u32::from_le_bytes([*a, *b, *c, *d]) as u64,
            (b, true) if b.len() == 8 => u64::from_le_bytes(b.try_into().expect("8 bytes")),
            _ => {
                let mut word = [0; 8];
                word[..bytes.len()].iter_mut().zip(bytes.iter().rev()).for_each(|(d, s)| *d = *s);
                u64::from_le_bytes(word)
            }
        };
        match self {
            Self::I8 => bits as i8 as f64,
            Self::U8 | Self::U8C => bits as f64,
            Self::I16 => bits as i16 as f64,
            Self::U16 | Self::U32 => bits as f64,
            Self::I32 => bits as i32 as f64,
            Self::F16 => decode_f16(bits as u16),
            Self::F32 => f32::from_bits(bits as u32) as f64,
            Self::F64 | Self::BI64 | Self::BU64 => return bits,
        }.to_bits()
    }

    #[inline(always)]
    pub(crate) fn write(self, bytes: &mut [u8], bits: u64, little: bool) {
        let n = f64::from_bits(bits);
        let bits = match self {
            Self::U8C => n.clamp(0.0, 255.0).round_ties_even() as u64,
            Self::F16 => encode_f16(n) as u64,
            Self::F32 => (n as f32).to_bits() as u64,
            Self::F64 | Self::BI64 | Self::BU64 => bits,
            // The same as `to_int32`, with no `fmod` for a value of 32 bits.
            _ if n.abs() < 2147483648.0 => n as i32 as u64,
            _ => Realm::to_int32(n) as u64,
        };
        let word = bits.to_le_bytes();
        match (bytes.len(), little) {
            (1, _) => bytes[0] = word[0],
            (2, true) => bytes.copy_from_slice(&word[..2]),
            (4, true) => bytes.copy_from_slice(&word[..4]),
            (8, true) => bytes.copy_from_slice(&word),
            (n, _) => bytes.iter_mut().zip(word[..n].iter().rev()).for_each(|(d, s)| *d = *s),
        }
    }

    pub(crate) fn api(self) -> bare_js_api::Elem {
        use bare_js_api::Elem;
        match self {
            Self::I8 => Elem::I8,
            Self::U8 => Elem::U8,
            Self::U8C => Elem::U8C,
            Self::I16 => Elem::I16,
            Self::U16 => Elem::U16,
            Self::I32 => Elem::I32,
            Self::U32 => Elem::U32,
            Self::F16 => Elem::F16,
            Self::F32 => Elem::F32,
            Self::F64 => Elem::F64,
            Self::BI64 => Elem::BI64,
            Self::BU64 => Elem::BU64,
        }
    }

    pub(crate) fn from_api(elem: bare_js_api::Elem) -> Option<Self> {
        use bare_js_api::Elem;
        Some(match elem {
            Elem::I8 => Self::I8,
            Elem::U8 => Self::U8,
            Elem::U8C => Self::U8C,
            Elem::I16 => Self::I16,
            Elem::U16 => Self::U16,
            Elem::I32 => Self::I32,
            Elem::U32 => Self::U32,
            Elem::F16 => Self::F16,
            Elem::F32 => Self::F32,
            Elem::F64 => Self::F64,
            Elem::BI64 => Self::BI64,
            Elem::BU64 => Self::BU64,
            Elem::Data => return None,
        })
    }
}

pub(crate) fn encode_f16(n: f64) -> u16 {
    let sign = if n.is_sign_negative() { 0x8000 } else { 0 };
    let magnitude = n.abs();
    let bits = if magnitude.is_nan() {
        0x7e00
    } else if magnitude >= 65520.0 {
        0x7c00
    } else if magnitude < 1.0 / 16384.0 {
        // A subnormal fraction counts units of 2^-24.
        (magnitude * 16777216.0).round_ties_even() as u16
    } else {
        // Round away the low 42 fraction bits, then adjust the exponent bias.
        let bits = magnitude.to_bits();
        let rounded = bits + ((1 << 41) - 1) + ((bits >> 42) & 1);
        ((rounded >> 42) - (1008 << 10)) as u16
    };
    sign | bits
}

pub(crate) fn decode_f16(bits: u16) -> f64 {
    let magnitude = bits & 0x7fff;
    let n = match magnitude {
        0..=0x03ff => f64::from(magnitude) / 16777216.0,
        0x7c00 => f64::INFINITY,
        0x7c01.. => f64::NAN,
        _ => f64::from_bits((u64::from(magnitude) + (1008 << 10)) << 42),
    };
    if bits & 0x8000 != 0 { -n } else { n }
}

pub(crate) fn intrinsic(rt: &mut Realm) -> (Obj, Obj) {
    if let Some(c) = rt.ltab.typed_base {
        return (c, crate::bi_buffer::ctor_proto(rt, c));
    }
    let p = plain_proto(rt, rt.object_proto);
    let c = make_ctor(rt, "TypedArray", 0, abstract_ctor, p);
    // Typed arrays share Array.prototype.toString, which uses their join method.
    let name = rt.k_to_string;
    rt.lazy_prep(rt.array_proto, name);
    let to_string = rt.shared_fn(rt.array_proto, "toString").expect("the array toString entry");
    rt.hidden(p, "toString", to_string);
    rt.lazy_table(
        p,
        late_table![
            getter("buffer", "get buffer", buffer),
            getter("length", "get length", length),
            getter("byteLength", "get byteLength", byte_length),
            getter("byteOffset", "get byteOffset", byte_offset),
            sym_getter(TO_STRING_TAG, "get [Symbol.toStringTag]", class_name),
            m("set", 1, set),
            m("copyWithin", 2, copy_within),
            m("subarray", 2, subarray),
            m("slice", 2, slice),
            m("fill", 1, fill),
            indexed("indexOf", 1, search::<false>, 0),
            indexed("includes", 1, search::<false>, 1),
            indexed("lastIndexOf", 1, search::<true>, 0),
            m("join", 1, join),
            m("toLocaleString", 0, to_locale_string),
            m("map", 1, map),
            m("filter", 1, filter),
            m("forEach", 1, for_each),
            m("every", 1, test_predicate::<false>),
            m("some", 1, test_predicate::<true>),
            m("find", 1, find::<false, false>),
            m("findIndex", 1, find::<false, true>),
            m("findLast", 1, find::<true, false>),
            m("findLastIndex", 1, find::<true, true>),
            m("reduce", 1, reduce::<false>),
            m("reduceRight", 1, reduce::<true>),
            m("reverse", 0, reverse::<false>),
            m("toReversed", 0, reverse::<true>),
            m("sort", 1, sort::<false>),
            m("toSorted", 1, sort::<true>),
            m("with", 2, with),
            m("at", 1, at),
            indexed("keys", 0, iterator, 0),
            indexed("values", 0, iterator, 1),
            indexed("entries", 0, iterator, 2),
            sym_same("values", ITERATOR, "values"),
        ],
    );
    rt.lazy_table(
        c,
        late_table![
            m("from", 1, from),
            m("of", 0, of),
            sym_getter(SPECIES, "get [Symbol.species]", species),
        ],
    );
    rt.keep(c.value());
    rt.ltab.typed_base = Some(c);
    (c, p)
}

fn abstract_ctor(rt: &mut Realm, _this: Value, _args: &[Value]) -> R<Value> {
    rt.type_error("TypedArray is an abstract constructor")
}

/// A canonical numeric key. The inner None is a numeric key that can never
/// name an element, such as "-0", "1.5" or "Infinity".
#[cold]
pub(crate) fn numeric_key(key: Key) -> Option<Option<usize>> {
    let k = match key {
        Key::Idx(i) => return Some(Some(i as usize)),
        Key::Name(k) => k,
    };
    if k.is_symbol() {
        return None;
    }
    let Some(Chars::One(b)) = k.chars() else { return None };
    if !matches!(b.first(), Some(b'0'..=b'9' | b'-' | b'I' | b'N')) {
        return None;
    }
    if b == b"-0" {
        return Some(None);
    }
    let s = std::str::from_utf8(b).ok()?;
    let n: f64 = s.parse().ok()?;
    if Realm::num_to_string(n) != s {
        return None;
    }
    Some((n >= 0.0 && n <= i32::MAX as f64 && n.fract() == 0.0).then_some(n as usize))
}

impl Realm {
    /// `typed_get` for a Number element in a heap cell, with no record of the view and the buffer. None: take `typed_get`.
    #[inline(always)]
    pub(crate) fn typed_get_quick(&self, o: Obj, i: usize) -> Option<Value> {
        let (b, elem, at) = quick_bytes(self, o, i)?;
        Some(match elem {
            Element::U8 | Element::U8C => Value::int(b[at] as i32),
            Element::I8 => Value::int(b[at] as i8 as i32),
            Element::U16 => Value::int(u16::from_le_bytes(*b[at..].first_chunk()?) as i32),
            Element::I16 => Value::int(i16::from_le_bytes(*b[at..].first_chunk()?) as i32),
            Element::I32 => Value::int(i32::from_le_bytes(*b[at..].first_chunk()?)),
            Element::U32 => Realm::num(u32::from_le_bytes(*b[at..].first_chunk()?) as f64),
            Element::F32 => Realm::num(f32::from_le_bytes(*b[at..].first_chunk()?) as f64),
            Element::F64 => Realm::num(f64::from_le_bytes(*b[at..].first_chunk()?)),
            Element::F16 | Element::BI64 | Element::BU64 => return None,
        })
    }

    /// `typed_set` of a Number in a heap cell that is not immutable. False: nothing changed, take `typed_set`.
    #[inline(always)]
    pub(crate) fn typed_set_quick(&mut self, o: Obj, i: usize, v: Value) -> bool {
        let (Some(n), Some((b, elem, at))) = (v.as_f64(), quick_bytes_mut(self, o, i)) else { return false };
        if elem.is_big() {
            return false;
        }
        elem.write(&mut b[at..at + elem.width()], n.to_bits(), true);
        true
    }

    pub(crate) fn typed_get(&mut self, o: Obj, i: usize) -> R<Option<Value>> {
        let view = View::of(o).expect("typed array");
        view.read(self, i).map(|bits| view.elem.expect("element").value(self, bits)).transpose()
    }

    pub(crate) fn typed_set(&mut self, o: Obj, i: Option<usize>, v: Value) -> R<()> {
        let view = View::of(o).expect("typed array");
        let n = view.elem.expect("element").convert(self, v)?;
        if let Some(i) = i {
            view.write(self, i, n);
        }
        Ok(())
    }

    pub(crate) fn typed_immutable(&self, o: Obj) -> bool {
        View::of(o).is_some_and(View::immutable)
    }

    /// Is the native `id` the getter of `length`?
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(crate) fn is_typed_length(&self, id: usize) -> bool {
        std::ptr::fn_addr_eq(self.natives[id].f, length as crate::builtins::NativeFn)
    }

    pub(crate) fn typed_len(&self, o: Obj) -> usize {
        View::of(o).and_then(|v| v.len(self)).unwrap_or(0)
    }

    pub(crate) fn alloc_typed(&mut self, proto: Obj, elem: Element, len: usize) -> R<Obj> {
        let Some(bytes) = len.checked_mul(elem.width()) else {
            return range(self, "invalid typed array length");
        };
        let bp = self.buffer_intrinsic("ArrayBuffer");
        let b = self.new_buffer(bp, bytes, None)?;
        self.new_view(
            proto,
            View {
                buffer: b,
                offset: 0,
                len: Some(len),
                elem: Some(elem),
            },
        )
    }
}

pub(crate) fn typed_ctor(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let elem = Element::from_id(native_param(rt));
    let v = arg(args, 0);
    let dest = if let Some(o) = Realm::obj(v) {
        let proto = instance_proto(rt)?;
        match o.kind() {
            K_BUFFER => {
                let view = rt.typed_view_from_args(o, elem, args)?;
                rt.new_view(proto, view)?
            }
            K_TYPED => {
                let (src, len) = validated(rt, v)?;
                let dest = rt.alloc_typed(proto, elem, len)?;
                let dst = View::of(dest).expect("typed array");
                copy(rt, src, 0, dst, 0, len)?;
                dest
            }
            _ => {
                if let Some(values) = iterable(rt, v)? {
                    let dest = rt.alloc_typed(proto, elem, values.len())?;
                    for (i, v) in values.into_iter().enumerate() {
                        rt.typed_set(dest, Some(i), v)?;
                    }
                    dest
                } else {
                    let len = array_like_len(rt, v)?;
                    let dest = rt.alloc_typed(proto, elem, len)?;
                    for i in 0..len {
                        let x = rt.get_prop(v, Key::Idx(i as u32))?;
                        rt.typed_set(dest, Some(i), x)?;
                    }
                    dest
                }
            }
        }
    } else {
        if rt.nt.is_undefined() {
            return rt.type_error("constructor requires new");
        }
        let len = to_index(rt, v)?;
        let proto = instance_proto(rt)?;
        rt.alloc_typed(proto, elem, len)?
    };
    Ok(dest.value())
}

fn array_like_len(rt: &mut Realm, v: Value) -> R<usize> {
    let n = rt.get_named(v, "length")?;
    let n = integer(rt, n)?.max(0.0);
    if n > i32::MAX as f64 {
        return range(rt, "invalid typed array length");
    }
    Ok(n as usize)
}

fn iterable(rt: &mut Realm, v: Value) -> R<Option<Vec<Value>>> {
    if Realm::obj(v).is_some_and(|o| rt.plain_array_iterator(o)) {
        return rt.iter_values(v).map(Some);
    }
    let m = rt.get_prop(v, Key::Name(rt.wk[ITERATOR]))?;
    if m.is_undefined() || m.is_null() {
        return Ok(None);
    }
    let it = rt.call_function(m, v, &[])?;
    if Realm::obj(it).is_none() {
        return rt.type_error("iterator result is not an object");
    }
    let kind = rt.get_named(it, "next")?;
    let mut out = Vec::new();
    while let Some(v) = rt.iter_step(it, kind)? {
        if out.len() == i32::MAX as usize || out.try_reserve(1).is_err() {
            return range(rt, "invalid typed array length");
        }
        out.push(v);
    }
    Ok(Some(out))
}

fn require(rt: &mut Realm, this: Value) -> R<View> {
    Realm::obj(this)
        .filter(|o| o.is_kind(K_TYPED))
        .and_then(View::of)
        .ok_or_else(|| rt.error(ErrKind::Type, "receiver is not a typed array"))
}

fn validated(rt: &mut Realm, this: Value) -> R<(View, usize)> {
    let v = require(rt, this)?;
    let n = v
        .len(rt)
        .ok_or_else(|| rt.error(ErrKind::Type, "typed array is out of bounds"))?;
    Ok((v, n))
}

fn writable(rt: &mut Realm, view: View) -> R<()> {
    if view.immutable() {
        return rt.type_error("immutable ArrayBuffer");
    }
    Ok(())
}

fn make_len(rt: &mut Realm, c: Value, len: usize) -> R<(Value, View)> {
    let v = construct(rt, c, &[Realm::num(len as f64)])?;
    let (view, actual) = validated(rt, v)?;
    writable(rt, view)?;
    if actual < len {
        return rt.type_error("typed array result is too short");
    }
    Ok((v, view))
}

fn for_species(rt: &mut Realm, this: Value, elem: Element, len: usize) -> R<(Value, View)> {
    let c = species_ctor(rt, this)?;
    if c.is_undefined() {
        return same_type(rt, elem, len);
    }
    let (result, view) = make_len(rt, c, len)?;
    same_content(rt, elem, view.elem.expect("element"))?;
    Ok((result, view))
}

fn same_type(rt: &mut Realm, elem: Element, len: usize) -> R<(Value, View)> {
    let proto = rt.buffer_intrinsic(elem.name());
    let o = rt.alloc_typed(proto, elem, len)?;
    Ok((o.value(), View::of(o).expect("typed array")))
}

fn same_content(rt: &mut Realm, src: Element, dst: Element) -> R<()> {
    if src.is_big() != dst.is_big() {
        return rt.type_error("cannot mix BigInt and Number typed arrays");
    }
    Ok(())
}

fn finish(rt: &mut Realm, dst: View, i: usize, value: Value) -> R<()> {
    let n = dst.elem.expect("element").convert(rt, value)?;
    dst.write(rt, i, n);
    Ok(())
}

fn from(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    if !rt.is_constructor(this) {
        return rt.type_error("typed array constructor required");
    }
    let src = arg(args, 0);
    let cb = arg(args, 1);
    if !cb.is_undefined() {
        callback(rt, cb)?;
    }
    let cb_this = arg(args, 2);
    let values = iterable(rt, src)?;
    let len = match &values {
        Some(v) => v.len(),
        None => array_like_len(rt, src)?,
    };
    let (result, dst) = make_len(rt, this, len)?;
    for i in 0..len {
        let mut v = match &values {
            Some(v) => v[i],
            None => rt.get_prop(src, Key::Idx(i as u32))?,
        };
        if !cb.is_undefined() {
            v = rt.call_function(cb, cb_this, &[v, Realm::num(i as f64)])?;
        }
        finish(rt, dst, i, v)?;
    }
    Ok(result)
}

fn of(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (result, dst) = make_len(rt, this, args.len())?;
    for (i, &v) in args.iter().enumerate() {
        finish(rt, dst, i, v)?;
    }
    Ok(result)
}

fn buffer(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    Ok(require(rt, this)?.buffer.value())
}

fn length(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let v = require(rt, this)?;
    Ok(Realm::num(v.len(rt).unwrap_or(0) as f64))
}

fn byte_length(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let v = require(rt, this)?;
    Ok(Realm::num((v.len(rt).unwrap_or(0) * v.width()) as f64))
}

fn byte_offset(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let v = require(rt, this)?;
    Ok(Realm::num(v.len(rt).map_or(0, |_| v.offset) as f64))
}

fn class_name(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let e = Realm::obj(this).and_then(View::of).and_then(|v| v.elem);
    Ok(e.map_or(Value::UNDEFINED, |e| rt.string(e.name())))
}

const RUN: usize = 4096;
const LITTLE: bool = cfg!(target_endian = "little");

/// The bits of the elements `from..from + n` of `v`, read from the bytes in one pass. A shared buffer reads one element at a time.
fn read_run(rt: &Realm, v: View, from: usize, n: usize, out: &mut Vec<u64>) {
    let (elem, w) = (v.elem.expect("element"), v.width());
    let at = v.offset + from * w;
    out.clear();
    match rt.buffer_bytes(v.buffer).and_then(|b| b.get(at..at + n * w)) {
        Some(b) => out.extend(b.chunks_exact(w).map(|c| elem.read(c, LITTLE))),
        None => out.extend((from..from + n).map(|i| v.read(rt, i).expect("in bounds"))),
    }
}

/// Write `values` at the elements from `at`. When the bytes are not all there (a shared, detached or shrunk buffer), each element is
/// written alone, and one out of bounds is skipped.
fn write_run(rt: &mut Realm, v: View, at: usize, values: &[u64]) {
    let (elem, w) = (v.elem.expect("element"), v.width());
    let from = v.offset + at * w;
    match rt.buffer_bytes_mut(v.buffer).and_then(|b| b.get_mut(from..from + values.len() * w)) {
        Some(b) => b.chunks_exact_mut(w).zip(values).for_each(|(c, &n)| elem.write(c, n, LITTLE)),
        None => values.iter().enumerate().for_each(|(i, &n)| v.write(rt, at + i, n)),
    }
}

fn copy(rt: &mut Realm, src: View, start: usize, dst: View, at: usize, count: usize) -> R<()> {
    let src_elem = src.elem.expect("element");
    let dst_elem = dst.elem.expect("element");
    same_content(rt, src_elem, dst_elem)?;
    if count == 0 {
        return Ok(());
    }
    if src_elem == dst_elem || src_elem.is_big() {
        let w = src.width();
        rt.copy_buffer_bytes(src.buffer, src.offset + start * w, dst.buffer, dst.offset + at * w, count * w);
    } else {
        // An aliased source is read in full before the first write. Any other copy goes in runs of `RUN` elements.
        let run = if rt.same_buffer_storage(src.buffer, dst.buffer) { count } else { RUN.min(count) };
        let mut values = Vec::new();
        if values.try_reserve_exact(run).is_err() {
            return range(rt, "out of memory");
        }
        for done in (0..count).step_by(run) {
            let n = run.min(count - done);
            read_run(rt, src, start + done, n, &mut values);
            write_run(rt, dst, at + done, &values);
        }
    }
    Ok(())
}

fn set(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let dst = require(rt, this)?;
    writable(rt, dst)?;
    let offset = integer(rt, arg(args, 1))?;
    if offset < 0.0 {
        return range(rt, "negative typed array offset");
    }
    let src = arg(args, 0);
    let (_, len) = validated(rt, this)?;
    if Realm::obj(src).is_some_and(|o| o.is_kind(K_TYPED)) {
        let (src, n) = validated(rt, src)?;
        if offset + n as f64 > len as f64 {
            return range(rt, "typed array set exceeds bounds");
        }
        copy(rt, src, 0, dst, offset as usize, n)?;
    } else {
        let n = array_like_len(rt, src)?;
        if offset + n as f64 > len as f64 {
            return range(rt, "typed array set exceeds bounds");
        }
        let offset = offset as usize;
        for i in 0..n {
            let x = rt.get_prop(src, Key::Idx(i as u32))?;
            finish(rt, dst, offset + i, x)?;
        }
    }
    Ok(Value::UNDEFINED)
}

fn copy_within(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (view, len) = validated(rt, this)?;
    writable(rt, view)?;
    let to = relative(rt, arg(args, 0), len, 0)?;
    let from = relative(rt, arg(args, 1), len, 0)?;
    let end = relative(rt, arg(args, 2), len, len)?;
    let count = end.saturating_sub(from).min(len - to);
    if count == 0 {
        return Ok(this);
    }

    // Argument conversion can resize or detach the buffer.
    let (_, len) = validated(rt, this)?;
    let count = count.min(len.saturating_sub(from.max(to)));
    if count != 0 {
        let width = view.width();
        let src = view.offset + from * width;
        let dst = view.offset + to * width;
        rt.copy_buffer_bytes(view.buffer, src, view.buffer, dst, count * width);
    }
    Ok(this)
}

fn subarray(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let src = require(rt, this)?;
    let len = src.len(rt).unwrap_or(0);
    let start = relative(rt, arg(args, 0), len, 0)?;
    let end_arg = arg(args, 1);
    let end = relative(rt, end_arg, len, len)?;
    let c = species_ctor(rt, this)?;
    let offset = src.offset + start * src.width();
    let n = if src.len.is_none() && end_arg.is_undefined() {
        None
    } else {
        Some(end.saturating_sub(start))
    };
    let args = [
        src.buffer.value(),
        Realm::num(offset as f64),
        n.map_or(Value::UNDEFINED, |n| Realm::num(n as f64)),
    ];
    if c.is_undefined() {
        let elem = src.elem.expect("typed array");
        let proto = rt.buffer_intrinsic(elem.name());
        let v = rt.typed_view_from_args(src.buffer, elem, &args)?;
        return rt.new_view(proto, v).map(Obj::value);
    }
    let v = construct(rt, c, &args[..if n.is_some() { 3 } else { 2 }])?;
    let (dst, _) = validated(rt, v)?;
    same_content(rt, src.elem.expect("element"), dst.elem.expect("element"))?;
    Ok(v)
}

fn slice(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let start = relative(rt, arg(args, 0), len, 0)?;
    let end = relative(rt, arg(args, 1), len, len)?;
    let count = end.saturating_sub(start);
    let (result, dst) = for_species(rt, this, src.elem.expect("typed array"), count)?;
    if count != 0 {
        let (_, len) = validated(rt, this)?;
        let count = count.min(len.saturating_sub(start));
        if src.elem != dst.elem {
            for i in 0..count {
                dst.write(rt, i, src.read(rt, start + i).expect("in bounds"));
            }
        } else if rt.same_buffer_storage(src.buffer, dst.buffer) {
            // Slice reads and writes in order, even if its species aliases the source.
            let width = src.width();
            let from = src.offset + start * width;
            rt.write_buffer(src.buffer, |bytes| {
                for i in 0..count * width {
                    bytes[dst.offset + i] = bytes[from + i];
                }
            });
        } else {
            copy(rt, src, start, dst, 0, count)?;
        }
    }
    Ok(result)
}

fn fill(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (v, len) = validated(rt, this)?;
    writable(rt, v)?;
    let n = v.elem.expect("element").convert(rt, arg(args, 0))?;
    let start = relative(rt, arg(args, 1), len, 0)?;
    let end = relative(rt, arg(args, 2), len, len)?;
    let (_, len) = validated(rt, this)?;
    let end = end.min(len);
    if start < end {
        let elem = v.elem.expect("element");
        let mut one = [0; 8];
        let w = elem.width();
        elem.write(&mut one[..w], n, cfg!(target_endian = "little"));
        v.with_elems_mut(rt, start, end, |bytes| {
            if w == 1 {
                bytes.fill(one[0]);
            } else {
                bytes.chunks_exact_mut(w).for_each(|c| c.copy_from_slice(&one[..w]));
            }
        });
    }
    Ok(this)
}

fn search<const REVERSE: bool>(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let includes = native_param(rt) != 0;
    let (v, len) = validated(rt, this)?;
    let target = arg(args, 0);
    let miss = if includes { Value::FALSE } else { Value::int(-1) };
    if len == 0 {
        return Ok(miss);
    }
    let (start, end) = if REVERSE {
        let from = match args.get(1) {
            Some(&value) => absolute_index(rt, value, len)?,
            None => (len - 1) as f64,
        };
        if from < 0.0 {
            return Ok(miss);
        }
        (0, (from as usize).saturating_add(1).min(len).min(v.len(rt).unwrap_or(0)))
    } else {
        (relative(rt, arg(args, 1), len, 0)?, len)
    };
    let elem = v.elem.expect("element");
    let big = Realm::big_of(target).map(|b| {
        let a = b.bigint();
        (a.neg, a.mag.len() <= 1, a.mag.first().copied().unwrap_or(0))
    });
    // A slot past the bounds that the conversions left reads as `undefined`, which only `includes(undefined)` finds.
    let cur = v.len(rt).unwrap_or(0);
    if includes && target.is_undefined() && end > start.max(cur) {
        return Ok(Value::TRUE);
    }
    let end = end.min(cur);
    let (w, little, x) = (elem.width(), cfg!(target_endian = "little"), target.as_f64());
    let found = v.with_elems(rt, 0, cur, |bytes| {
        (start..end).find_map(|offset| {
            let i = if REVERSE { end - 1 - offset } else { offset };
            let bits = elem.read(&bytes[i * w..(i + 1) * w], little);
            let hit = if elem.is_big() {
                let (neg, mag) = elem.big_parts(bits);
                big.is_some_and(|(n, small, first)| n == neg && small && first == mag)
            } else {
                let n = f64::from_bits(bits);
                x.is_some_and(|x| n == x || (includes && n.is_nan() && x.is_nan()))
            };
            hit.then_some(i)
        })
    });
    Ok(match found.flatten() {
        Some(i) => if includes { Value::TRUE } else { Realm::num(i as f64) },
        None => miss,
    })
}

fn join(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (v, len) = validated(rt, this)?;
    let sep = arg(args, 0);
    let sep = if sep.is_undefined() { rt.intern(",") } else { rt.to_str(sep)? };
    let sep = rt.flat(sep);
    let units = sep.chars().expect("flat string");
    let mut out = Vec::new();
    let elem = v.elem.expect("element");
    for i in 0..len {
        if i != 0 {
            out.extend(units.units());
        }
        if let Some(bits) = v.read(rt, i) {
            let text = match elem {
                Element::BI64 => (bits as i64).to_string(),
                Element::BU64 => bits.to_string(),
                _ => Realm::num_to_string(f64::from_bits(bits)),
            };
            out.extend(text.encode_utf16());
        }
    }
    Ok(rt.make_units(&out))
}

fn to_locale_string(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let args = [arg(args, 0), arg(args, 1)];
    let mut out = Vec::new();
    for i in 0..len {
        if i != 0 {
            out.push(b',' as u16);
        }
        let value = item(rt, src, i)?;
        if !value.is_undefined() {
            let method = rt.get_named(value, "toLocaleString")?;
            let result = rt.call_function(method, value, &args)?;
            let text = rt.to_str(result)?;
            out.extend(rt.flat(text).chars().expect("flat string").units());
        }
    }
    Ok(rt.make_units(&out))
}

fn callback(rt: &mut Realm, f: Value) -> R<()> {
    if !Realm::obj(f).is_some_and(Obj::is_callable) {
        return rt.type_error("callback is not a function");
    }
    Ok(())
}

fn item(rt: &mut Realm, v: View, i: usize) -> R<Value> {
    match v.read(rt, i) {
        Some(bits) => v.elem.expect("element").value(rt, bits),
        None => Ok(Value::UNDEFINED),
    }
}

fn map(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let cb = arg(args, 0);
    callback(rt, cb)?;
    let (result, dst) = for_species(rt, this, src.elem.expect("typed array"), len)?;
    for i in 0..len {
        let element = item(rt, src, i)?;
        let v = rt.call_function(cb, arg(args, 1), &[element, Realm::num(i as f64), this])?;
        finish(rt, dst, i, v)?;
    }
    Ok(result)
}

fn filter(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let cb = arg(args, 0);
    callback(rt, cb)?;
    let this_arg = arg(args, 1);
    let mut kept = Vec::new();
    for i in 0..len {
        let value = item(rt, src, i)?;
        let selected = rt.call_function(cb, this_arg, &[value, Realm::num(i as f64), this])?;
        if Realm::truthy(selected) {
            if kept.try_reserve(1).is_err() {
                return range(rt, "out of memory");
            }
            kept.push(value);
        }
    }
    let (result, dst) = for_species(rt, this, src.elem.expect("typed array"), kept.len())?;
    for (i, value) in kept.into_iter().enumerate() {
        finish(rt, dst, i, value)?;
    }
    Ok(result)
}

fn for_each(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let cb = arg(args, 0);
    callback(rt, cb)?;
    for i in 0..len {
        let element = item(rt, src, i)?;
        rt.call_function(cb, arg(args, 1), &[element, Realm::num(i as f64), this])?;
    }
    Ok(Value::UNDEFINED)
}

fn test_predicate<const STOP_ON: bool>(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let cb = arg(args, 0);
    callback(rt, cb)?;
    let this_arg = arg(args, 1);
    for i in 0..len {
        let element = item(rt, src, i)?;
        let result = rt.call_function(cb, this_arg, &[element, Realm::num(i as f64), this])?;
        if Realm::truthy(result) == STOP_ON {
            return Ok(Value::bool(STOP_ON));
        }
    }
    Ok(Value::bool(!STOP_ON))
}

fn find<const REVERSE: bool, const RETURN_INDEX: bool>(
    rt: &mut Realm,
    this: Value,
    args: &[Value],
) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let cb = arg(args, 0);
    callback(rt, cb)?;
    let this_arg = arg(args, 1);
    for offset in 0..len {
        let i = if REVERSE { len - 1 - offset } else { offset };
        let element = item(rt, src, i)?;
        let index = Realm::num(i as f64);
        let result = rt.call_function(cb, this_arg, &[element, index, this])?;
        if Realm::truthy(result) {
            return Ok(if RETURN_INDEX { index } else { element });
        }
    }
    Ok(if RETURN_INDEX { Value::int(-1) } else { Value::UNDEFINED })
}

fn reduce<const REVERSE: bool>(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let cb = arg(args, 0);
    callback(rt, cb)?;
    let index = |offset| if REVERSE { len - 1 - offset } else { offset };
    let (mut acc, start) = match args.get(1) {
        Some(&x) => (x, 0),
        None if len != 0 => (item(rt, src, index(0))?, 1),
        None => return rt.type_error("reduce of an empty typed array with no initial value"),
    };
    for offset in start..len {
        let i = index(offset);
        let element = item(rt, src, i)?;
        acc = rt.call_function(cb, Value::UNDEFINED, &[acc, element, Realm::num(i as f64), this])?;
    }
    Ok(acc)
}

fn absolute_index(rt: &mut Realm, value: Value, len: usize) -> R<f64> {
    let i = integer(rt, value)?;
    Ok(if i < 0.0 { i + len as f64 } else { i })
}

fn at(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (v, len) = validated(rt, this)?;
    let i = absolute_index(rt, arg(args, 0), len)?;
    if 0.0 <= i && i < len as f64 {
        item(rt, v, i as usize)
    } else {
        Ok(Value::UNDEFINED)
    }
}

fn with(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let elem = src.elem.expect("element");
    let index = absolute_index(rt, arg(args, 0), len)?;
    let replacement = elem.convert(rt, arg(args, 1))?;
    let current = src.len(rt).unwrap_or(0);
    if index < 0.0 || index >= current as f64 {
        return range(rt, "typed array index is out of bounds");
    }
    let (result, dst) = same_type(rt, elem, len)?;
    let available = current.min(len);
    copy(rt, src, 0, dst, 0, available)?;
    if (index as usize) < len {
        dst.write(rt, index as usize, replacement);
    }
    if available < len {
        let missing = elem.convert(rt, Value::UNDEFINED)?;
        for i in available..len {
            dst.write(rt, i, missing);
        }
    }
    Ok(result)
}

fn reverse<const COPY: bool>(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let (src, len) = validated(rt, this)?;
    let (result, dst) = if COPY {
        let (result, dst) = same_type(rt, src.elem.expect("element"), len)?;
        copy(rt, src, 0, dst, 0, len)?;
        (result, dst)
    } else {
        writable(rt, src)?;
        (this, src)
    };
    if len > 1 {
        let width = dst.width();
        rt.write_buffer(dst.buffer, |bytes| {
            let bytes = &mut bytes[dst.offset..dst.offset + len * width];
            for i in 0..len / 2 {
                let low = i * width;
                let high = (len - 1 - i) * width;
                let (left, right) = bytes.split_at_mut(high);
                left[low..low + width].swap_with_slice(&mut right[..width]);
            }
        });
    }
    Ok(result)
}

fn sort<const COPY: bool>(rt: &mut Realm, this: Value, args: &[Value]) -> R<Value> {
    let cb = arg(args, 0);
    if !cb.is_undefined() {
        callback(rt, cb)?;
    }
    let (v, len) = validated(rt, this)?;
    let elem = v.elem.expect("element");
    let (result, dst) = if COPY {
        same_type(rt, elem, len)?
    } else {
        writable(rt, v)?;
        (this, v)
    };
    let mut values = Vec::new();
    if values.try_reserve_exact(len).is_err() {
        return range(rt, "out of memory");
    }
    read_run(rt, v, 0, len, &mut values);
    if cb.is_undefined() {
        match elem {
            Element::BI64 => values.sort_unstable_by_key(|&bits| bits as i64),
            Element::BU64 => values.sort_unstable(),
            _ => values.sort_unstable_by(|&a, &b| {
                let (a, b) = (f64::from_bits(a), f64::from_bits(b));
                match (a.is_nan(), b.is_nan()) {
                    (false, false) => a.total_cmp(&b),
                    (a, b) => a.cmp(&b),
                }
            }),
        }
    } else {
        // A comparator can throw or be inconsistent. Merge runs without asking
        // Rust's sort to impose an ordering that the callback may not provide.
        let mut merged = Vec::new();
        if merged.try_reserve_exact(len).is_err() {
            return range(rt, "out of memory");
        }
        let mut width = 1;
        while width < len {
            merged.clear();
            for pair in values.chunks(width * 2) {
                let (left, right) = pair.split_at(width.min(pair.len()));
                let (mut i, mut j) = (0, 0);
                while i < left.len() && j < right.len() {
                    let a = elem.value(rt, left[i])?;
                    let b = elem.value(rt, right[j])?;
                    let order = rt.call_function(cb, Value::UNDEFINED, &[a, b])?;
                    if rt.to_number(order)? > 0.0 {
                        merged.push(right[j]);
                        j += 1;
                    } else {
                        merged.push(left[i]);
                        i += 1;
                    }
                }
                merged.extend_from_slice(&left[i..]);
                merged.extend_from_slice(&right[j..]);
            }
            std::mem::swap(&mut merged, &mut values);
            width *= 2;
        }
    }
    write_run(rt, dst, 0, &values);
    Ok(result)
}

fn iterator(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    validated(rt, this)?;
    let kind = Value::int(native_param(rt));
    array_iterator(rt, Value::UNDEFINED, &[this, kind])
}

/// Create the common iterator used by Array.prototype and TypedArray.prototype.
pub(crate) fn array_iterator(rt: &mut Realm, _this: Value, args: &[Value]) -> R<Value> {
    let p = Realm::obj(rt.array_iterator_proto()?).expect("iterator prototype");
    rt.buffer_object(p, K_ARRAY_ITER, &[arg(args, 0), Value::int(0), arg(args, 1)])
        .map(Obj::value)
}

pub(crate) fn iterator_next(rt: &mut Realm, this: Value, _args: &[Value]) -> R<Value> {
    let Some(o) = Realm::obj(this).filter(|o| o.is_kind(K_ARRAY_ITER)) else {
        return rt.type_error("receiver is not an array iterator");
    };
    Ok(match iterator_step(rt, o)? {
        Some(v) => rt.iter_result(v, false),
        None => rt.iter_result(Value::UNDEFINED, true),
    })
}

/// The array iterator `it` and its source, when `next` is the original one and the source is a list of the host.
pub(crate) fn list_of(rt: &Realm, it: Value, next: Value) -> Option<(Obj, Obj)> {
    let o = Realm::obj(it).filter(|o| o.is_kind(K_ARRAY_ITER) && rt.is_native(next, iterator_next))?;
    Some((o, Realm::obj(buffer_slot(o, 0)).filter(|src| !rt.hs_first(*src))?))
}

/// After a step of `it`: when it is an array iterator over the values of a list of the host, push the members that are left. No script runs
/// while the host gives them, so the list and its `length` stay as they are. The caller then does the step that finds the end.
pub(crate) fn list_rest(rt: &mut Realm, it: Value, next: Value, out: &mut Vec<Value>) -> R<()> {
    let Some((o, src)) = list_of(rt, it, next).filter(|&(o, src)| buffer_slot(o, 2).as_int() == Some(1) && rt.host_length(src)) else { return Ok(()) };
    let mut i = buffer_slot(o, 1).as_f64().expect("index");
    let n = rt.hs_len(src)?.unwrap_or(0.0);
    rt.fuel = rt.fuel.checked_sub((n - i).max(0.0) as u64).ok_or(crate::interp::STOP)?;
    while i < n
        && let Some(v) = rt.hs_member(src, i as u32)?
    {
        out.push(v);
        i += 1.0;
    }
    o.set_slot(&rt.shapes, 1, Realm::num(i));
    Ok(())
}

/// The step of the array iterator `o`: the value, or `None` at the end.
pub(crate) fn iterator_step(rt: &mut Realm, o: Obj) -> R<Option<Value>> {
    let source = buffer_slot(o, 0);
    let Some(src) = Realm::obj(source) else { return Ok(None) };
    let i = buffer_slot(o, 1);
    let index = i.as_f64().expect("index");
    let typed = View::of(src).filter(|v| v.elem.is_some());
    let len = if let Some(v) = typed {
        v.len(rt)
            .ok_or_else(|| rt.error(ErrKind::Type, "typed array is out of bounds"))? as f64
    } else {
        let length = rt.list_length(src)?;
        integer(rt, length)?.clamp(0.0, 9_007_199_254_740_991.0)
    };
    if index >= len {
        o.set_slot(&rt.shapes, 0, Value::UNDEFINED);
        return Ok(None);
    }
    o.set_slot(&rt.shapes, 1, Realm::num(index + 1.0));
    let kind = buffer_slot(o, 2).as_int().expect("iterator kind");
    let value = if kind == 0 {
        i
    } else {
        let element = if let Some(v) = typed {
            item(rt, v, index as usize)?
        } else {
            let key = rt.key_of(i)?;
            rt.get_prop(source, key)?
        };
        if kind == 1 { element } else { rt.new_array(&[i, element]) }
    };
    Ok(Some(value))
}

#[cfg(test)]
#[path = "bi_typed_fill_search_tests.rs"]
mod fill_search_tests;

#[cfg(test)]
#[path = "bi_bigint_typed_tests.rs"]
mod bigint_tests;

#[cfg(test)]
#[path = "bi_typed_filter_tests.rs"]
mod filter_tests;

#[cfg(test)]
#[path = "bi_typed_copy_within_tests.rs"]
mod copy_within_tests;

#[cfg(test)]
#[path = "bi_typed_reduce_right_tests.rs"]
mod reduce_right_tests;

#[cfg(test)]
#[path = "bi_typed_every_some_tests.rs"]
mod every_some_tests;

#[cfg(test)]
#[path = "bi_typed_find_tests.rs"]
mod find_tests;

#[cfg(test)]
#[path = "bi_typed_last_index_of_tests.rs"]
mod last_index_of_tests;

#[cfg(test)]
#[path = "bi_typed_reverse_tests.rs"]
mod reverse_tests;

#[cfg(test)]
#[path = "bi_typed_with_tests.rs"]
mod with_tests;

#[cfg(test)]
#[path = "bi_typed_to_sorted_tests.rs"]
mod to_sorted_tests;

#[cfg(test)]
#[path = "bi_typed_locale_tests.rs"]
mod locale_tests;

#[cfg(test)]
#[path = "bi_typed_ctor_order_tests.rs"]
mod ctor_order_tests;

#[cfg(test)]
#[path = "bi_typed_float16_tests.rs"]
mod float16_tests;

#[cfg(test)]
#[path = "bi_typed_convert_tests.rs"]
mod convert_tests;

#[cfg(test)]
#[path = "bi_typed_quick_tests.rs"]
mod quick_tests;
