//! Audio and video decode with the FFmpeg of the system (`docs/internal/design-media.md`).
//!
//! FFmpeg is opened with `dlopen` at the first use. Only FFmpeg 9 (`libavcodec.so.63`) is accepted: the field offsets below come from its headers
//! (`offsetof` on n9.0.2). With no FFmpeg 9, `ffmpeg()` is `None` and the browser supports no media format.

use bare_os::dl::Lib;
use std::ffi::{c_int, c_void};
use std::ptr::null_mut;
use std::sync::OnceLock;

type P = *mut c_void;

/// Field offsets in FFmpeg 9.
mod off {
    pub const FRAME_LINESIZE: usize = 64;
    pub const FRAME_WIDTH: usize = 104;
    pub const FRAME_HEIGHT: usize = 108;
    pub const FRAME_FORMAT: usize = 116;
    pub const FRAME_PTS: usize = 136;
    pub const PKT_PTS: usize = 8;
    pub const PKT_DTS: usize = 16;
    pub const PKT_DATA: usize = 24;
    pub const PKT_SIZE: usize = 32;
    pub const CTX_EXTRADATA: usize = 72;
    pub const CTX_EXTRADATA_SIZE: usize = 80;
    pub const CTX_THREAD_COUNT: usize = 656;
}

const PADDING: usize = 64;
const EAGAIN: c_int = -11;
const EOF: c_int = -541_478_725;
const PIX_BGRA: c_int = 28;
const SWS_BILINEAR: c_int = 2;

/// The functions of FFmpeg that Bare calls.
pub struct Ffmpeg {
    find_decoder: unsafe extern "C" fn(c_int) -> P,
    alloc_context: unsafe extern "C" fn(P) -> P,
    open: unsafe extern "C" fn(P, P, *mut P) -> c_int,
    free_context: unsafe extern "C" fn(*mut P),
    packet_alloc: unsafe extern "C" fn() -> P,
    packet_free: unsafe extern "C" fn(*mut P),
    send_packet: unsafe extern "C" fn(P, P) -> c_int,
    receive_frame: unsafe extern "C" fn(P, P) -> c_int,
    flush_buffers: unsafe extern "C" fn(P),
    frame_alloc: unsafe extern "C" fn() -> P,
    frame_free: unsafe extern "C" fn(*mut P),
    malloc: unsafe extern "C" fn(usize) -> P,
    sws_get: unsafe extern "C" fn(c_int, c_int, c_int, c_int, c_int, c_int, c_int, P, P, *const f64) -> P,
    sws_scale: unsafe extern "C" fn(P, *const *const u8, *const c_int, c_int, c_int, *const *mut u8, *const c_int) -> c_int,
    sws_free: unsafe extern "C" fn(P),
}

/// FFmpeg 9, opened once. `None` when it is missing or of another major version.
pub fn ffmpeg() -> Option<&'static Ffmpeg> {
    static F: OnceLock<Option<Ffmpeg>> = OnceLock::new();
    F.get_or_init(load).as_ref()
}

fn load() -> Option<Ffmpeg> {
    let (codec, util, sws) = (Lib::open("libavcodec.so.63")?, Lib::open("libavutil.so.61")?, Lib::open("libswscale.so.10")?);
    // SAFETY: each symbol is cast to the type of its declaration in the FFmpeg 9 headers.
    unsafe {
        macro_rules! f {
            ($lib:expr, $name:literal) => {
                std::mem::transmute($lib.sym($name)?)
            };
        }
        let version: unsafe extern "C" fn() -> u32 = f!(codec, "avcodec_version");
        if version() >> 16 != 63 {
            return None;
        }
        Some(Ffmpeg {
            find_decoder: f!(codec, "avcodec_find_decoder"),
            alloc_context: f!(codec, "avcodec_alloc_context3"),
            open: f!(codec, "avcodec_open2"),
            free_context: f!(codec, "avcodec_free_context"),
            packet_alloc: f!(codec, "av_packet_alloc"),
            packet_free: f!(codec, "av_packet_free"),
            send_packet: f!(codec, "avcodec_send_packet"),
            receive_frame: f!(codec, "avcodec_receive_frame"),
            flush_buffers: f!(codec, "avcodec_flush_buffers"),
            frame_alloc: f!(util, "av_frame_alloc"),
            frame_free: f!(util, "av_frame_free"),
            malloc: f!(util, "av_malloc"),
            sws_get: f!(sws, "sws_getContext"),
            sws_scale: f!(sws, "sws_scale"),
            sws_free: f!(sws, "sws_freeContext"),
        })
    }
}

/// The codecs of the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Vp9,
    Av1,
    Aac,
    Opus,
}

impl Codec {
    fn id(self) -> c_int {
        match self {
            Codec::H264 => 27,
            Codec::Vp9 => 166,
            Codec::Av1 => 222,
            Codec::Aac => 86018,
            Codec::Opus => 86076,
        }
    }
}

/// A decoded picture in BGRA, at the size that `receive` asked for.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pts: i64,
    pub bgra: Vec<u8>,
}

/// # Safety
/// `p + at` is a field of type `T` in a live FFmpeg struct.
unsafe fn field<T>(p: P, at: usize) -> *mut T {
    unsafe { p.cast::<u8>().add(at).cast() }
}

/// An open codec context with its packet and frame.
struct Ctx {
    f: &'static Ffmpeg,
    ctx: P,
    pkt: P,
    frame: P,
    buf: Vec<u8>,
}

impl Ctx {
    fn new(codec: Codec, extra: &[u8]) -> Result<Ctx, String> {
        let f = ffmpeg().ok_or("no FFmpeg 9")?;
        // SAFETY: FFmpeg calls with the pointers it gave; the fields are written at their FFmpeg 9 offsets.
        unsafe {
            let c = (f.find_decoder)(codec.id());
            if c.is_null() {
                return Err(format!("FFmpeg has no {codec:?} decoder"));
            }
            let ctx = Ctx { f, ctx: (f.alloc_context)(c), pkt: (f.packet_alloc)(), frame: (f.frame_alloc)(), buf: Vec::new() };
            if !extra.is_empty() {
                let e = (f.malloc)(extra.len() + PADDING).cast::<u8>();
                std::ptr::copy_nonoverlapping(extra.as_ptr(), e, extra.len());
                std::ptr::write_bytes(e.add(extra.len()), 0, PADDING);
                *field::<*mut u8>(ctx.ctx, off::CTX_EXTRADATA) = e;
                *field::<c_int>(ctx.ctx, off::CTX_EXTRADATA_SIZE) = extra.len() as c_int;
            }
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
            *field::<c_int>(ctx.ctx, off::CTX_THREAD_COUNT) = threads as c_int;
            let r = (f.open)(ctx.ctx, c, null_mut());
            if r < 0 {
                return Err(format!("{codec:?}: avcodec_open2 failed ({r})"));
            }
            Ok(ctx)
        }
    }

    fn send(&mut self, data: &[u8], pts: i64) -> Result<(), String> {
        self.buf.clear();
        self.buf.extend_from_slice(data);
        self.buf.resize(data.len() + PADDING, 0);
        // SAFETY: the packet points at `buf`, which lives until the next send; FFmpeg copies a packet that has no `buf`.
        let r = unsafe {
            *field::<*mut u8>(self.pkt, off::PKT_DATA) = self.buf.as_mut_ptr();
            *field::<c_int>(self.pkt, off::PKT_SIZE) = data.len() as c_int;
            *field::<i64>(self.pkt, off::PKT_PTS) = pts;
            *field::<i64>(self.pkt, off::PKT_DTS) = pts;
            (self.f.send_packet)(self.ctx, self.pkt)
        };
        if r < 0 && r != EAGAIN { Err(format!("avcodec_send_packet failed ({r})")) } else { Ok(()) }
    }

    /// The next decoded frame in `self.frame`, or `false` when the codec needs more input.
    fn receive(&mut self) -> Result<bool, String> {
        // SAFETY: an open context and an allocated frame.
        match unsafe { (self.f.receive_frame)(self.ctx, self.frame) } {
            0 => Ok(true),
            EAGAIN | EOF => Ok(false),
            r => Err(format!("avcodec_receive_frame failed ({r})")),
        }
    }
}

impl Drop for Ctx {
    fn drop(&mut self) {
        // SAFETY: each pointer came from its FFmpeg allocator and is freed once.
        unsafe {
            (self.f.frame_free)(&mut self.frame);
            (self.f.packet_free)(&mut self.pkt);
            (self.f.free_context)(&mut self.ctx);
        }
    }
}

/// A video decoder that gives BGRA frames.
pub struct VideoDecoder {
    c: Ctx,
    /// The scaler and the sizes and source format it was made for.
    sws: P,
    sws_key: [c_int; 5],
}

// SAFETY: the decoder is used by one thread at a time; FFmpeg contexts may move between threads.
unsafe impl Send for VideoDecoder {}

impl VideoDecoder {
    /// Open a decoder. `extra` is the codec configuration of the container (`avcC`, `av1C`...), or empty.
    pub fn new(codec: Codec, extra: &[u8]) -> Result<VideoDecoder, String> {
        Ok(VideoDecoder { c: Ctx::new(codec, extra)?, sws: null_mut(), sws_key: [0; 5] })
    }

    /// Give one coded frame.
    pub fn send(&mut self, data: &[u8], pts: i64) -> Result<(), String> {
        self.c.send(data, pts)
    }

    /// End of input: the frames that the codec holds come out of `receive`.
    pub fn flush(&mut self) {
        // SAFETY: a null packet starts draining.
        unsafe { (self.c.f.send_packet)(self.c.ctx, null_mut()) };
    }

    /// Drop the frames in the codec (a seek). The decoder takes input again.
    pub fn reset(&mut self) {
        // SAFETY: an open context.
        unsafe { (self.c.f.flush_buffers)(self.c.ctx) };
    }

    /// The next frame, scaled to `size`, or `None` when the codec needs more input.
    pub fn receive(&mut self, size: (u32, u32)) -> Result<Option<Frame>, String> {
        if !self.c.receive()? {
            return Ok(None);
        }
        let (f, fr) = (self.c.f, self.c.frame);
        // SAFETY: a decoded frame; its planes and strides are read at the FFmpeg 9 offsets, and `out` holds `size` in BGRA.
        unsafe {
            let (w, h, fmt) = (*field::<c_int>(fr, off::FRAME_WIDTH), *field::<c_int>(fr, off::FRAME_HEIGHT), *field::<c_int>(fr, off::FRAME_FORMAT));
            let key = [w, h, fmt, size.0 as c_int, size.1 as c_int];
            if self.sws.is_null() || self.sws_key != key {
                (f.sws_free)(self.sws);
                self.sws = (f.sws_get)(w, h, fmt, key[3], key[4], PIX_BGRA, SWS_BILINEAR, null_mut(), null_mut(), std::ptr::null());
                self.sws_key = key;
                if self.sws.is_null() {
                    return Err(format!("sws_getContext failed for format {fmt}"));
                }
            }
            let mut out = vec![0u8; (size.0 * size.1 * 4) as usize];
            let dst = [out.as_mut_ptr(), null_mut(), null_mut(), null_mut()];
            let stride = [(size.0 * 4) as c_int, 0, 0, 0];
            (f.sws_scale)(self.sws, fr.cast::<*const u8>(), field::<c_int>(fr, off::FRAME_LINESIZE), 0, h, dst.as_ptr(), stride.as_ptr());
            Ok(Some(Frame { width: size.0, height: size.1, pts: *field::<i64>(fr, off::FRAME_PTS), bgra: out }))
        }
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        // SAFETY: the scaler came from `sws_getContext` or is null.
        unsafe { (self.c.f.sws_free)(self.sws) };
    }
}

#[cfg(test)]
mod video_decode_tests;
