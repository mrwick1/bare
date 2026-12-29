//! Opus through `libopus.so.0`, opened at run time on first use. 48 kHz mono in 20 ms frames, with DTX: in silence the
//! encoder gives packets of 2 bytes or less, and the caller does not send them.

use bare_os::dl::Lib;
use std::ffi::{c_int, c_uchar, c_void};
use std::ptr::{NonNull, null};
use std::sync::OnceLock;

type P = *mut c_void;

const RATE: i32 = 48_000;
/// Samples in one 20 ms frame.
pub const FRAME: usize = 960;
const OPUS_APPLICATION_VOIP: c_int = 2048;
const OPUS_SET_COMPLEXITY_REQUEST: c_int = 4010;
const OPUS_SET_DTX_REQUEST: c_int = 4016;

struct Opus {
    encoder_create: unsafe extern "C" fn(i32, c_int, c_int, *mut c_int) -> P,
    encode: unsafe extern "C" fn(P, *const i16, c_int, *mut c_uchar, i32) -> i32,
    encoder_ctl: unsafe extern "C" fn(P, c_int, ...) -> c_int,
    encoder_destroy: unsafe extern "C" fn(P),
    decoder_create: unsafe extern "C" fn(i32, c_int, *mut c_int) -> P,
    decode: unsafe extern "C" fn(P, *const c_uchar, i32, *mut i16, c_int, c_int) -> c_int,
    decoder_destroy: unsafe extern "C" fn(P),
}

// The field of each `transmute` gives its target type.
#[allow(clippy::missing_transmute_annotations)]
fn opus() -> Option<&'static Opus> {
    static L: OnceLock<Option<Opus>> = OnceLock::new();
    L.get_or_init(|| {
        let lib = Lib::open("libopus.so.0")?;
        // SAFETY: each symbol is cast to the type of its declaration in `opus.h`.
        unsafe {
            Some(Opus {
                encoder_create: std::mem::transmute(lib.sym("opus_encoder_create")?),
                encode: std::mem::transmute(lib.sym("opus_encode")?),
                encoder_ctl: std::mem::transmute(lib.sym("opus_encoder_ctl")?),
                encoder_destroy: std::mem::transmute(lib.sym("opus_encoder_destroy")?),
                decoder_create: std::mem::transmute(lib.sym("opus_decoder_create")?),
                decode: std::mem::transmute(lib.sym("opus_decode")?),
                decoder_destroy: std::mem::transmute(lib.sym("opus_decoder_destroy")?),
            })
        }
    })
    .as_ref()
}

/// `true` when the library and all symbols are there.
pub fn available() -> bool {
    opus().is_some()
}

/// One Opus encoder.
pub struct Encoder {
    o: &'static Opus,
    s: NonNull<c_void>,
}

// SAFETY: an encoder state has no thread affinity, and it has one owner at a time (`encode` takes `&mut self`).
unsafe impl Send for Encoder {}

impl Encoder {
    pub fn new() -> Result<Encoder, String> {
        let o = opus().ok_or("no libopus.so.0")?;
        let mut err = 0;
        // SAFETY: valid rate, channel count and application; `err` takes the code.
        let s = unsafe { (o.encoder_create)(RATE, 1, OPUS_APPLICATION_VOIP, &mut err) };
        let s = NonNull::new(s).ok_or_else(|| format!("opus_encoder_create failed ({err})"))?;
        let e = Encoder { o, s };
        for (request, value) in [(OPUS_SET_DTX_REQUEST, 1), (OPUS_SET_COMPLEXITY_REQUEST, 5)] {
            // SAFETY: a live encoder, and both requests take one `int`.
            let r = unsafe { (o.encoder_ctl)(e.s.as_ptr(), request, value as c_int) };
            if r != 0 {
                return Err(format!("opus_encoder_ctl {request} failed ({r})"));
            }
        }
        Ok(e)
    }

    /// Encode one 20 ms frame and return the packet length. A length of 2 or less is a DTX frame: do not send it.
    pub fn encode(&mut self, pcm: &[i16; FRAME], out: &mut [u8]) -> Result<usize, String> {
        let max = i32::try_from(out.len()).unwrap_or(i32::MAX);
        // SAFETY: a live encoder, `FRAME` samples of mono input, and `out` is valid for `max` bytes.
        let n = unsafe {
            (self.o.encode)(
                self.s.as_ptr(),
                pcm.as_ptr(),
                FRAME as c_int,
                out.as_mut_ptr(),
                max,
            )
        };
        usize::try_from(n).map_err(|_| format!("opus_encode failed ({n})"))
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: the state came from `opus_encoder_create` and is destroyed once.
        unsafe { (self.o.encoder_destroy)(self.s.as_ptr()) };
    }
}

/// One Opus decoder.
pub struct Decoder {
    o: &'static Opus,
    s: NonNull<c_void>,
}

// SAFETY: a decoder state has no thread affinity, and it has one owner at a time (`decode` takes `&mut self`).
unsafe impl Send for Decoder {}

impl Decoder {
    pub fn new() -> Result<Decoder, String> {
        let o = opus().ok_or("no libopus.so.0")?;
        let mut err = 0;
        // SAFETY: valid rate and channel count; `err` takes the code.
        let s = unsafe { (o.decoder_create)(RATE, 1, &mut err) };
        let s = NonNull::new(s).ok_or_else(|| format!("opus_decoder_create failed ({err})"))?;
        Ok(Decoder { o, s })
    }

    /// Decode one packet into `out` and return the sample count. `None` is a lost packet: the decoder conceals 20 ms.
    /// For incoming packets, the output may hold up to 120 ms.
    pub fn decode(
        &mut self,
        packet: Option<&[u8]>,
        out: &mut [i16],
    ) -> Result<usize, String> {
        let (data, len) = match packet {
            Some(p) => (
                p.as_ptr(),
                i32::try_from(p.len()).map_err(|_| "Opus packet too long")?,
            ),
            None => (null(), 0),
        };
        let size = match packet {
            Some(_) => c_int::try_from(out.len()).map_err(|_| "Opus buffer too long")?,
            None if out.len() >= FRAME => FRAME as c_int,
            None => return Err("Opus concealment needs a 20 ms buffer".into()),
        };
        // SAFETY: a live decoder; `data` is null or valid for `len` bytes and `out` holds `size` mono samples.
        let n = unsafe {
            (self.o.decode)(
                self.s.as_ptr(),
                data,
                len,
                out.as_mut_ptr(),
                size,
                0,
            )
        };
        usize::try_from(n).map_err(|_| format!("opus_decode failed ({n})"))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the state came from `opus_decoder_create` and is destroyed once.
        unsafe { (self.o.decoder_destroy)(self.s.as_ptr()) };
    }
}
