//! Web APIs that are written in JavaScript and made at the first read of one of their names: `Element.prototype.animate`, `getAnimations` and `Animation`
//! (`shims/animation.js`), `CSSTransition` and `CSSAnimation` (`shims/css_animation.js`), `Path2D` (`shims/path2d.js`), `indexedDB` and the `IDB*` interfaces (`shims/idb.js`), `EventSource` (`shims/eventsource.js`),
//! `WebSocket` and `CloseEvent` (`shims/websocket.js`, the network side in `browser_websocket.rs`), `FileReader` (`shims/filereader.js`),
//! `FileReaderSync` (`shims/filereadersync.js`, in a worker only),
//! `speechSynthesis` and the `SpeechSynthesis*` interfaces (`shims/speech.js`, no voices),
//! `WritableStream`, `TransformStream`, `TextDecoderStream`, `TextEncoderStream`, `ByteLengthQueuingStrategy`, `CountQueuingStrategy` and `ReadableStream.prototype.pipeTo` and `pipeThrough`
//! (`shims/streams.js`), `CompressionStream` and `DecompressionStream` (`shims/compression.js`, with the native `codec` here), `DataTransfer`, `DataTransferItem`, `DataTransferItemList` and `ClipboardEvent`
//! (`shims/clipboard.js`; the copy, cut and paste keys use it, see `browser_ui/clipboard.rs`),
//! `UIEvent` and `WheelEvent` (`shims/uievent.js`).
//!
//! A read of the name finds nothing, so the heap asks the host once (`Heap::browser_name`, `browser_handlers::lazy_key`). The host runs the
//! source as an indirect eval; the source defines the globals itself. A realm that never reads the names pays nothing: no object, no
//! function, no script. The source of a shim defines its own sentinel global, so it runs once.
//!
//! `shims/animation.js` keeps the time of its animations, and `browser_motion_script.rs` shows them.
//!
//! Gates: none of the others has a timeline, a layout or a store on disk. `Path2D` records
//! nothing. `indexedDB` keeps its data in the session store of the origin (`browser_idb.rs`) and runs the requests of a transaction
//! one after another in microtasks. Not compared with a real browser.

use crate::eng::{Eng, Ops};
use crate::browser::*;
use crate::browser_scoped::*;
use bare_js_api::{Args, HostFn, Local, Type};

/// The source of a shim. Its functions print as `[native code]`, as those of a browser do.
macro_rules! shim {
    ($file:literal) => {
        concat!("/*[native code]*/", include_str!($file))
    };
}

/// `(names that ask for it, the global that the source defines first, source)`.
pub(crate) const SHIMS: [(&[&str], &str, &str); 17] = [
    (&["animate", "Animation", "getAnimations", "KeyframeEffect", "AnimationEffect", "AnimationPlaybackEvent", "AnimationTimeline", "DocumentTimeline", "timeline"], "Animation", shim!("shims/animation.js")),
    (&["CSSTransition", "CSSAnimation"], "CSSAnimation", shim!("shims/css_animation.js")),
    (&["Path2D"], "Path2D", shim!("shims/path2d.js")),
    (&["EventSource"], "EventSource", shim!("shims/eventsource.js")),
    (&["WebSocket", "CloseEvent"], "WebSocket", shim!("shims/websocket.js")),
    (&["FileReader"], "FileReader", shim!("shims/filereader.js")),
    (&["FileReaderSync"], "FileReaderSync", shim!("shims/filereadersync.js")),
    (&["speechSynthesis", "SpeechSynthesis", "SpeechSynthesisUtterance", "SpeechSynthesisEvent", "SpeechSynthesisErrorEvent"], "speechSynthesis", shim!("shims/speech.js")),
    (&["indexedDB"], "indexedDB", shim!("shims/idb.js")),
    (&STREAM_NAMES, "WritableStream", shim!("shims/streams.js")),
    (&["CompressionStream", "DecompressionStream"], "CompressionStream", shim!("shims/compression.js")),
    (&["caches", "CacheStorage", "Cache"], "caches", shim!("shims/caches.js")),
    (&["DataTransfer", "DataTransferItem", "DataTransferItemList", "ClipboardEvent", "DragEvent"], "DataTransfer", shim!("shims/clipboard.js")),
    (&["UIEvent", "WheelEvent"], "UIEvent", shim!("shims/uievent.js")),
    (&["Touch", "TouchEvent"], "TouchEvent", shim!("shims/touch.js")),
    (&["Geolocation", "GeolocationPosition", "GeolocationCoordinates", "GeolocationPositionError"], "Geolocation", shim!("shims/geolocation.js")),
    (&WEBRTC_NAMES, "RTCPeerConnection", shim!("shims/webrtc.js")),
];

/// The globals of `shims/webrtc.js`, disabled by `BARE_WEBRTC=0` (`browser_webrtc.rs`).
const WEBRTC_NAMES: [&str; 25] = ["RTCPeerConnection", "RTCSessionDescription", "RTCIceCandidate", "MediaStream", "MediaStreamTrack", "RTCRtpSender", "RTCRtpReceiver", "RTCRtpTransceiver", "RTCDataChannel", "RTCSctpTransport", "MediaDevices", "RTCStatsReport", "BaseAudioContext", "AudioContext", "AudioNode", "AudioParam", "AudioDestinationNode", "GainNode", "AnalyserNode", "AudioBufferSourceNode", "MediaStreamAudioSourceNode", "MediaStreamAudioDestinationNode", "AudioBuffer", "AudioWorklet", "AudioWorkletNode"];

/// The globals of `shims/streams.js`. `crates/js/src/heap.rs` (`browser_name`) lists the same names.
const STREAM_NAMES: [&str; 9] = ["WritableStream", "WritableStreamDefaultWriter", "WritableStreamDefaultController", "TransformStream", "TransformStreamDefaultController", "TextDecoderStream", "TextEncoderStream", "ByteLengthQueuingStrategy", "CountQueuingStrategy"];

/// Make the shim that `name` asks for. Gives whether `name` is one of them.
#[cold]
pub(crate) fn define<E: Eng>(d: &Dom<E>, it: &mut E::Vm, name: &str) -> R<E, bool> {
    let Some(&(_, sentinel, src)) = SHIMS.iter().find(|s| s.0.contains(&name) || (name.starts_with("IDB") && s.1 == "indexedDB")) else { return Ok(false) };
    // `Touch` and `TouchEvent` exist with touch emulation only (`emulation.rs`).
    if sentinel == "TouchEvent" && !crate::browser_handlers::touch_on() || sentinel == "RTCPeerConnection" && !crate::browser_webrtc::on() {
        return Ok(false);
    }
    let g = it.global_object();
    // A window has no `FileReaderSync`. `browser_worker::install_scope` defines `DedicatedWorkerGlobalScope` on a worker global.
    if sentinel == "FileReaderSync" {
        let w = d.key(it, "DedicatedWorkerGlobalScope")?;
        if it.h_peek_own(g, w)?.is_none() {
            return Ok(false);
        }
    }
    let k = d.key(it, sentinel)?;
    if it.h_peek_own(g, k)?.is_none() {
        if sentinel == "CSSAnimation" {
            define(d, it, "Animation")?;
        }
        // Not `js_str`: the source is part of the host, not script data, and it is not charged.
        let s = it.h_intern(src)?;
        let made = it.eval_global_o(E::str_raw(s))?;
        if sentinel == "Animation" {
            // The source gives its install function. It takes the native of `browser_motion_script.rs` and gives the function for an animation that ended.
            let f = d.add_fn_s_obj(it, crate::browser_motion::script::host, "wa", 13, HostFn::Method)?;
            let o = it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
            let p = it.persist_value(o);
            d.motion_fires(p);
        } else if sentinel == "CSSAnimation" {
            // The source gives a function that takes the ones of `shims/animation.js`.
            d.motion_css(it, made)?;
        } else if sentinel == "CompressionStream" {
            // The source gives its install function. It takes the native codec.
            let f = d.add_fn_s_obj(it, codec, "codec", 3, HostFn::Method)?;
            it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
        } else if sentinel == "WebSocket" {
            // The source gives its install function. It takes the native of `browser_websocket.rs`.
            let f = d.add_fn_s_obj(it, crate::browser_websocket::ws_host, "ws", 4, HostFn::Method)?;
            it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
        } else if sentinel == "DataTransfer" {
            // The source gives the helper that the copy, cut and paste keys call (`browser_ui/clipboard.rs`).
            let p = it.persist_value(made);
            d.st.borrow_mut().ui.clip = Some(p);
        } else if sentinel == "TouchEvent" {
            // The source gives the helper that the tap of `act click` calls (`browser_ui/touch.rs`).
            let p = it.persist_value(made);
            d.st.borrow_mut().ui.touch = Some(p);
        } else if sentinel == "Geolocation" {
            // The source gives its install function. It takes the native of `browser_geolocation.rs` and gives the object of `navigator.geolocation`.
            let f = d.add_fn_s_obj(it, crate::browser_geolocation::host, "geo", 0, HostFn::Method)?;
            let o = it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
            let p = it.persist_value(o);
            d.st.borrow_mut().ui.geo = Some(p);
        } else if sentinel == "RTCPeerConnection" {
            // The source gives its install function. It takes the native of `browser_webrtc.rs` and gives the object of `navigator.mediaDevices`.
            let f = d.add_fn_s_obj(it, crate::browser_webrtc::host, "rtc", 9, HostFn::Method)?;
            let o = it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
            let p = it.persist_value(o);
            d.fetch.webrtc.borrow_mut().md = Some(p);
        } else if sentinel == "FileReader" {
            // The source gives its install function. It takes the native `text`.
            let f = d.add_fn_s_obj(it, reader_text, "text", 2, HostFn::Method)?;
            it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
        } else if sentinel == "FileReaderSync" {
            let f = d.add_fn_s_obj(it, blob_bytes, "bytes", 1, HostFn::Method)?;
            it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
        } else if sentinel == "caches" {
            // The source gives its install function. It takes the store of `browser_caches.rs`.
            let f = d.add_fn_s_obj(it, crate::browser_caches::cs_host, "cs", 2, HostFn::Method)?;
            it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
        } else if sentinel == "indexedDB" {
            // The source gives its install function. It takes the store of `browser_idb.rs`.
            let f = d.add_fn_s_obj(it, crate::browser_idb::idb_host, "idb", 1, HostFn::Method)?;
            it.call_o(made, E::undef(), &[E::obj_raw(f)])?;
        }
    }
    Ok(true)
}

/// `bytes(blob)` of `shims/filereadersync.js`: a new ArrayBuffer with the bytes of a Blob or a File, else undefined.
fn blob_bytes<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let Some(b) = a.get(0).and_then(|v| obj_id::<E>(s, v)).and_then(|o| crate::browser_web::blob_bytes(d, o)) else { return Ok(s.undefined()) };
    s.charge((b.len() / 64) as u64)?;
    s.new_array_buffer(b.to_vec())
}

/// `text(kind, buffer)` of `shims/filereader.js`: the bytes of an ArrayBuffer as a string with one char per byte (kind 0), or as base64 (kind 1).
fn reader_text<'s, E: Eng>(_: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let kind = match a.get(0) {
        Some(v) => s.to_number(v)? as u8,
        None => 0,
    };
    let b = a.get(1).and_then(|v| s.bytes(v)).unwrap_or_default();
    let n = b.len();
    let units: Vec<u16> = if kind == 0 { b.iter().map(|&c| c as u16).collect() } else { crate::browser_encoding::base64(b).bytes().map(u16::from).collect() };
    s.charge((n / 32) as u64)?;
    s.string_utf16(&units)
}

/// The most bytes that one `DecompressionStream` gives. A small bomb that grows past it is a `TypeError`, after this much work.
const MAX_OUTPUT: usize = 256 << 20;

/// `codec(mode, format, bytes)` of `shims/compression.js`: mode 0 compresses, 1 decompresses. Formats: 0 gzip (RFC 1952), 1 deflate
/// (zlib, RFC 1950), 2 deflate-raw (RFC 1951). Bad, cut or too big data, and bytes after the end of the stream, are a `TypeError`, as
/// the Compression Standard says.
fn codec<'s, E: Eng>(_: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let mut num = |i: usize| match a.get(i) {
        Some(v) if matches!(s.type_of(v), Type::Number) => s.to_number(v).map_or(0, |n| n as u8),
        _ => 0,
    };
    let (mode, format) = (num(0), num(1));
    let input = match a.get(2) {
        Some(v) if matches!(s.type_of(v), Type::Object | Type::Function) => s.bytes(v).map(<[u8]>::to_vec).unwrap_or_default(),
        _ => Vec::new(),
    };
    s.charge((input.len() / 64) as u64)?;
    let out = if mode == 0 { Ok(compress(format, &input)) } else { decompress(format, &input) };
    match out {
        Ok(out) => {
            s.charge((out.len() / 64) as u64)?;
            s.new_uint8_array(out)
        }
        Err(why) => Err(s.type_error(&format!("Failed to execute 'flush' on 'DecompressionStream': {why}"))),
    }
}

fn compress(format: u8, input: &[u8]) -> Vec<u8> {
    use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
    match format {
        0 => {
            // A header with no name, no time and the "unknown" system, as browsers write it.
            let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
            out.extend(compress_to_vec(input, 6));
            out.extend(crc32fast::hash(input).to_le_bytes());
            out.extend((input.len() as u32).to_le_bytes());
            out
        }
        1 => compress_to_vec_zlib(input, 6),
        _ => compress_to_vec(input, 6),
    }
}

fn decompress(format: u8, wire: &[u8]) -> Result<Vec<u8>, &'static str> {
    use miniz_oxide::inflate::TINFLStatus;
    use miniz_oxide::inflate::core::inflate_flags::{TINFL_FLAG_COMPUTE_ADLER32, TINFL_FLAG_PARSE_ZLIB_HEADER, TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF};
    use miniz_oxide::inflate::core::{DecompressorOxide, decompress};
    const CUT: &str = "the compressed data ends early";
    let (mut flags, mut at) = (TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF, 0);
    match format {
        0 => {
            // RFC 1952: 10 fixed bytes, then the optional extra field, name, comment and header checksum that the flags name.
            if wire.len() < 10 {
                return Err(CUT);
            }
            if wire[..3] != [0x1f, 0x8b, 8] {
                return Err("not a gzip stream");
            }
            at = 10;
            if wire[3] & 4 != 0 {
                let len = wire.get(at..at + 2).ok_or(CUT)?;
                at += 2 + usize::from(u16::from_le_bytes([len[0], len[1]]));
            }
            for flag in [8, 16] {
                if wire[3] & flag != 0 {
                    at += wire.get(at..).ok_or(CUT)?.iter().position(|&b| b == 0).ok_or(CUT)? + 1;
                }
            }
            if wire[3] & 2 != 0 {
                at += 2;
            }
            if at > wire.len() {
                return Err(CUT);
            }
        }
        1 => flags |= TINFL_FLAG_PARSE_ZLIB_HEADER | TINFL_FLAG_COMPUTE_ADLER32,
        _ => {}
    }
    let mut out = vec![0u8; (wire.len() * 4).clamp(4096, MAX_OUTPUT + 1)];
    let mut state = Box::<DecompressorOxide>::default();
    let (mut pos, mut input) = (0, &wire[at..]);
    loop {
        let (status, used, wrote) = decompress(&mut state, input, &mut out, pos, flags);
        input = &input[used..];
        pos += wrote;
        if pos > MAX_OUTPUT {
            return Err("the decompressed data is too big");
        }
        match status {
            TINFLStatus::Done => break,
            TINFLStatus::HasMoreOutput => out.resize((out.len() * 2).min(MAX_OUTPUT + 1), 0),
            TINFLStatus::NeedsMoreInput | TINFLStatus::FailedCannotMakeProgress => return Err(CUT),
            _ => return Err("the compressed data is bad"),
        }
    }
    if format == 0 {
        // The trailer: the CRC-32 and the length of the output (modulo 2^32).
        let tail = input.get(..8).ok_or(CUT)?;
        if u32::from_le_bytes(tail[..4].try_into().unwrap()) != crc32fast::hash(&out[..pos]) || u32::from_le_bytes(tail[4..].try_into().unwrap()) != pos as u32 {
            return Err("the gzip checksum is wrong");
        }
        input = &input[8..];
    }
    if !input.is_empty() {
        return Err("there are bytes after the end of the compressed data");
    }
    out.truncate(pos);
    Ok(out)
}
