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
    pub const FRAME_EXTENDED_DATA: usize = 96;
    pub const FRAME_NB_SAMPLES: usize = 112;
    pub const FRAME_SAMPLE_RATE: usize = 180;
    pub const FRAME_CH_LAYOUT: usize = 384;
    /// `AVChannelLayout.nb_channels`; the struct is 24 bytes.
    pub const LAYOUT_NB_CHANNELS: usize = 4;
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
const EAGAIN: c_int = if cfg!(target_os = "macos") { -35 } else { -11 };
const EOF: c_int = -541_478_725;
const PIX_BGRA: c_int = 28;
/// `AVCodecContext.flags` in FFmpeg 9.
const CTX_FLAGS: usize = 64;
const SWS_BILINEAR: c_int = 2;
const SAMPLE_FLT: c_int = 3;

/// The audio format after decode: interleaved `f32`.
pub const OUT_RATE: u32 = 48_000;
pub const OUT_CHANNELS: u32 = 2;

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
    layout_default: unsafe extern "C" fn(P, c_int),
    swr_alloc_set_opts2: unsafe extern "C" fn(*mut P, P, c_int, c_int, P, c_int, c_int, c_int, P) -> c_int,
    swr_init: unsafe extern "C" fn(P) -> c_int,
    swr_convert: unsafe extern "C" fn(P, *const *mut u8, c_int, *const *const u8, c_int) -> c_int,
    swr_get_delay: unsafe extern "C" fn(P, i64) -> i64,
    swr_free: unsafe extern "C" fn(*mut P),
    find_encoder_by_name: unsafe extern "C" fn(*const std::ffi::c_char) -> P,
    send_frame: unsafe extern "C" fn(P, P) -> c_int,
    receive_packet: unsafe extern "C" fn(P, P) -> c_int,
    packet_unref: unsafe extern "C" fn(P),
    frame_get_buffer: unsafe extern "C" fn(P, c_int) -> c_int,
    dict_set: unsafe extern "C" fn(*mut P, *const std::ffi::c_char, *const std::ffi::c_char, c_int) -> c_int,
    dict_free: unsafe extern "C" fn(*mut P),
}

/// FFmpeg 9, opened once. `None` when it is missing or of another major version.
pub fn ffmpeg() -> Option<&'static Ffmpeg> {
    static F: OnceLock<Option<Ffmpeg>> = OnceLock::new();
    F.get_or_init(load).as_ref()
}

fn load() -> Option<Ffmpeg> {
    let (codec, util, sws) = (Lib::open("libavcodec.so.63")?, Lib::open("libavutil.so.61")?, Lib::open("libswscale.so.10")?);
    let swr = Lib::open("libswresample.so.7")?;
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
        // Only errors go to standard error (`AV_LOG_ERROR`), not the warnings of each stream.
        let log_level: unsafe extern "C" fn(c_int) = f!(util, "av_log_set_level");
        log_level(16);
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
            layout_default: f!(util, "av_channel_layout_default"),
            swr_alloc_set_opts2: f!(swr, "swr_alloc_set_opts2"),
            swr_init: f!(swr, "swr_init"),
            swr_convert: f!(swr, "swr_convert"),
            swr_get_delay: f!(swr, "swr_get_delay"),
            swr_free: f!(swr, "swr_free"),
            find_encoder_by_name: f!(codec, "avcodec_find_encoder_by_name"),
            send_frame: f!(codec, "avcodec_send_frame"),
            receive_packet: f!(codec, "avcodec_receive_packet"),
            packet_unref: f!(codec, "av_packet_unref"),
            frame_get_buffer: f!(util, "av_frame_get_buffer"),
            dict_set: f!(util, "av_dict_set"),
            dict_free: f!(util, "av_dict_free"),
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
    /// Motion JPEG: the frames of a camera.
    Mjpeg,
}

impl Codec {
    fn id(self) -> c_int {
        match self {
            Codec::H264 => 27,
            Codec::Vp9 => 166,
            Codec::Av1 => 222,
            Codec::Aac => 86018,
            Codec::Opus => 86076,
            Codec::Mjpeg => 7,
        }
    }
}

mod encode;
pub use encode::H264Encoder;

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
        Ctx::open(codec, extra, false)
    }

    /// `live`: a frame comes out as soon as it is decoded (one thread, `AV_CODEC_FLAG_LOW_DELAY`), as a call needs.
    fn open(codec: Codec, extra: &[u8], live: bool) -> Result<Ctx, String> {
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
            let threads = if live { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) };
            *field::<c_int>(ctx.ctx, off::CTX_THREAD_COUNT) = threads as c_int;
            if live {
                *field::<c_int>(ctx.ctx, CTX_FLAGS) |= 1 << 19;
            }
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

    /// A decoder of a call video: each frame comes out at once, with no frame of delay.
    pub fn live(codec: Codec) -> Result<VideoDecoder, String> {
        Ok(VideoDecoder { c: Ctx::open(codec, &[], true)?, sws: null_mut(), sws_key: [0; 5] })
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

    /// The next frame, scaled to `size` (`(0, 0)`: the size of the frame), or `None` when the codec needs more input.
    pub fn receive(&mut self, size: (u32, u32)) -> Result<Option<Frame>, String> {
        if !self.c.receive()? {
            return Ok(None);
        }
        let (f, fr) = (self.c.f, self.c.frame);
        // SAFETY: a decoded frame; its planes and strides are read at the FFmpeg 9 offsets, and `out` holds `size` in BGRA.
        unsafe {
            let (w, h, fmt) = (*field::<c_int>(fr, off::FRAME_WIDTH), *field::<c_int>(fr, off::FRAME_HEIGHT), *field::<c_int>(fr, off::FRAME_FORMAT));
            let size = if size == (0, 0) { (w as u32, h as u32) } else { size };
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

/// Decoded sound: interleaved `f32`, `OUT_CHANNELS` channels at `OUT_RATE`.
pub struct Audio {
    pub pts: i64,
    pub samples: Vec<f32>,
}

/// An audio decoder that gives `f32` stereo at 48 kHz.
pub struct AudioDecoder {
    c: Ctx,
    /// The resampler and the input format, rate and channel count it was made for.
    swr: P,
    swr_key: [c_int; 3],
}

// SAFETY: as `VideoDecoder`.
unsafe impl Send for AudioDecoder {}

impl AudioDecoder {
    /// Open a decoder. `extra` is the codec configuration (`esds` AudioSpecificConfig, `OpusHead`), or empty.
    pub fn new(codec: Codec, extra: &[u8]) -> Result<AudioDecoder, String> {
        Ok(AudioDecoder { c: Ctx::new(codec, extra)?, swr: null_mut(), swr_key: [0; 3] })
    }

    pub fn send(&mut self, data: &[u8], pts: i64) -> Result<(), String> {
        self.c.send(data, pts)
    }

    pub fn flush(&mut self) {
        // SAFETY: a null packet starts draining.
        unsafe { (self.c.f.send_packet)(self.c.ctx, null_mut()) };
    }

    pub fn reset(&mut self) {
        // SAFETY: an open context.
        unsafe { (self.c.f.flush_buffers)(self.c.ctx) };
    }

    /// The next decoded block, or `None` when the codec needs more input.
    pub fn receive(&mut self) -> Result<Option<Audio>, String> {
        if !self.c.receive()? {
            return Ok(None);
        }
        let (f, fr) = (self.c.f, self.c.frame);
        // SAFETY: a decoded audio frame; its fields are read at the FFmpeg 9 offsets, and `out` holds `cap` frames of stereo `f32`.
        unsafe {
            let layout = field::<u8>(fr, off::FRAME_CH_LAYOUT).cast::<c_void>();
            let (fmt, rate, n) = (*field::<c_int>(fr, off::FRAME_FORMAT), *field::<c_int>(fr, off::FRAME_SAMPLE_RATE), *field::<c_int>(fr, off::FRAME_NB_SAMPLES));
            let key = [fmt, rate, *field::<c_int>(layout, off::LAYOUT_NB_CHANNELS)];
            if self.swr.is_null() || self.swr_key != key {
                (f.swr_free)(&mut self.swr);
                let mut stereo = [0u64; 3];
                (f.layout_default)(stereo.as_mut_ptr().cast(), OUT_CHANNELS as c_int);
                let r = (f.swr_alloc_set_opts2)(&mut self.swr, stereo.as_mut_ptr().cast(), SAMPLE_FLT, OUT_RATE as c_int, layout, fmt, rate, 0, null_mut());
                if r < 0 || (f.swr_init)(self.swr) < 0 {
                    (f.swr_free)(&mut self.swr);
                    return Err(format!("swr_init failed for format {fmt} at {rate} Hz"));
                }
                self.swr_key = key;
            }
            let cap = ((f.swr_get_delay)(self.swr, rate as i64) + n as i64) * OUT_RATE as i64 / rate.max(1) as i64 + 32;
            let mut out = vec![0f32; cap as usize * OUT_CHANNELS as usize];
            let dst = [out.as_mut_ptr().cast::<u8>()];
            let src = *field::<*const *const u8>(fr, off::FRAME_EXTENDED_DATA);
            let got = (f.swr_convert)(self.swr, dst.as_ptr(), cap as c_int, src, n);
            if got < 0 {
                return Err(format!("swr_convert failed ({got})"));
            }
            out.truncate(got as usize * OUT_CHANNELS as usize);
            Ok(Some(Audio { pts: *field::<i64>(fr, off::FRAME_PTS), samples: out }))
        }
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        // SAFETY: the resampler came from `swr_alloc_set_opts2` or is null.
        unsafe { (self.c.f.swr_free)(&mut self.swr) };
    }
}

pub mod mime;
pub mod source;
pub mod player;
pub mod mp4;
pub mod webm;
mod audio_out;
pub use audio_out::AudioOut;

#[cfg(test)]
mod video_decode_tests;
#[cfg(test)]
mod audio_decode_tests;
#[cfg(test)]
mod mp4_tests;
#[cfg(test)]
mod webm_tests;
#[cfg(test)]
mod mime_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod player_tests;
#[cfg(test)]
mod webm_duration_tests;
#[cfg(test)]
mod encode_h264_tests;
