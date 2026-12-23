//! Camera frames to H.264 for a call: Motion JPEG in, an Annex B access unit out. FFmpeg decodes the JPEG, `swscale` makes
//! 4:2:0, and OpenH264 (`libopenh264`) or x264 encodes in the constrained baseline profile that WebRTC peers take.

use crate::{Codec, Ctx, EAGAIN, EOF, Ffmpeg, P, SWS_BILINEAR, field, off};
use std::ffi::c_int;
use std::ptr::null_mut;

/// Field offsets in FFmpeg 9 (`offsetof` on n9.0.2).
mod enc {
    pub const CTX_BIT_RATE: usize = 56;
    pub const CTX_TIME_BASE: usize = 84;
    pub const CTX_FRAMERATE: usize = 100;
    pub const CTX_WIDTH: usize = 112;
    pub const CTX_HEIGHT: usize = 116;
    pub const CTX_PIX_FMT: usize = 136;
    pub const CTX_MAX_B_FRAMES: usize = 200;
    pub const CTX_GOP_SIZE: usize = 332;
    pub const FRAME_PICT_TYPE: usize = 120;
}

const PIX_YUV420P: c_int = 0;
const PICT_I: c_int = 1;

/// An H.264 encoder of camera frames.
pub struct H264Encoder {
    f: &'static Ffmpeg,
    jpeg: Ctx,
    enc: P,
    pkt: P,
    yuv: P,
    sws: P,
    sws_key: [c_int; 3],
    /// The scaler of `preview` and the size it was made for.
    view: P,
    view_size: (c_int, c_int),
    size: (c_int, c_int),
    pts: i64,
}

// SAFETY: the encoder is used by one thread at a time; FFmpeg contexts may move between threads.
unsafe impl Send for H264Encoder {}

impl H264Encoder {
    /// An encoder of `width` x `height` frames at `fps`, with a target of `bit_rate` bits per second.
    pub fn new(width: u32, height: u32, fps: u32, bit_rate: u32) -> Result<H264Encoder, String> {
        let jpeg = Ctx::new(Codec::Mjpeg, &[])?;
        let f = jpeg.f;
        let size = (width as c_int, height as c_int);
        // SAFETY: FFmpeg calls with the pointers it gave; the fields are written at their FFmpeg 9 offsets before `avcodec_open2`.
        unsafe {
            let (mut c, mut x264) = ((f.find_encoder_by_name)(c"libopenh264".as_ptr()), false);
            if c.is_null() {
                (c, x264) = ((f.find_encoder_by_name)(c"libx264".as_ptr()), true);
            }
            if c.is_null() {
                return Err("FFmpeg has no libopenh264 or libx264 encoder".into());
            }
            let e = H264Encoder { f, jpeg, enc: (f.alloc_context)(c), pkt: (f.packet_alloc)(), yuv: (f.frame_alloc)(), sws: null_mut(), sws_key: [0; 3], view: null_mut(), view_size: (0, 0), size, pts: 0 };
            *field::<i64>(e.enc, enc::CTX_BIT_RATE) = i64::from(bit_rate);
            *field::<[c_int; 2]>(e.enc, enc::CTX_TIME_BASE) = [1, fps as c_int];
            *field::<[c_int; 2]>(e.enc, enc::CTX_FRAMERATE) = [fps as c_int, 1];
            *field::<c_int>(e.enc, enc::CTX_WIDTH) = size.0;
            *field::<c_int>(e.enc, enc::CTX_HEIGHT) = size.1;
            *field::<c_int>(e.enc, enc::CTX_PIX_FMT) = PIX_YUV420P;
            *field::<c_int>(e.enc, enc::CTX_MAX_B_FRAMES) = 0;
            // A key frame comes when the far side asks for one (`key`), and at least each 10 s.
            *field::<c_int>(e.enc, enc::CTX_GOP_SIZE) = 10 * fps as c_int;
            *field::<c_int>(e.enc, off::CTX_THREAD_COUNT) = 1;
            // x264: no delay, and a forced key frame is an IDR that a new receiver can start from.
            let mut opts = null_mut();
            if x264 {
                for (k, v) in [(c"preset", c"ultrafast"), (c"tune", c"zerolatency"), (c"profile", c"baseline"), (c"forced-idr", c"1")] {
                    (f.dict_set)(&mut opts, k.as_ptr(), v.as_ptr(), 0);
                }
            }
            let r = (f.open)(e.enc, c, &mut opts);
            (f.dict_free)(&mut opts);
            if r < 0 {
                return Err(format!("H.264 encoder: avcodec_open2 failed ({r})"));
            }
            *field::<c_int>(e.yuv, off::FRAME_WIDTH) = size.0;
            *field::<c_int>(e.yuv, off::FRAME_HEIGHT) = size.1;
            *field::<c_int>(e.yuv, off::FRAME_FORMAT) = PIX_YUV420P;
            if (f.frame_get_buffer)(e.yuv, 0) < 0 {
                return Err("av_frame_get_buffer failed".into());
            }
            Ok(e)
        }
    }

    /// Encode one JPEG frame. `key` asks for a key frame. Gives the access unit in Annex B form; empty when the encoder held or
    /// skipped the frame.
    pub fn encode_jpeg(&mut self, jpeg: &[u8], key: bool) -> Result<Vec<u8>, String> {
        self.jpeg.send(jpeg, self.pts)?;
        if !self.jpeg.receive()? {
            return Ok(Vec::new());
        }
        let (f, src) = (self.f, self.jpeg.frame);
        let mut out = Vec::new();
        // SAFETY: a decoded frame and an allocated 4:2:0 frame of `size`; planes and strides are at the FFmpeg 9 offsets.
        unsafe {
            let (w, h, fmt) = (*field::<c_int>(src, off::FRAME_WIDTH), *field::<c_int>(src, off::FRAME_HEIGHT), *field::<c_int>(src, off::FRAME_FORMAT));
            if self.sws.is_null() || self.sws_key != [w, h, fmt] {
                (f.sws_free)(self.sws);
                self.sws = (f.sws_get)(w, h, fmt, self.size.0, self.size.1, PIX_YUV420P, SWS_BILINEAR, null_mut(), null_mut(), std::ptr::null());
                self.sws_key = [w, h, fmt];
                if self.sws.is_null() {
                    return Err(format!("sws_getContext failed for format {fmt}"));
                }
            }
            (f.sws_scale)(self.sws, src.cast::<*const u8>(), field::<c_int>(src, off::FRAME_LINESIZE), 0, h, self.yuv.cast::<*mut u8>(), field::<c_int>(self.yuv, off::FRAME_LINESIZE));
            *field::<i64>(self.yuv, off::FRAME_PTS) = self.pts;
            *field::<c_int>(self.yuv, enc::FRAME_PICT_TYPE) = if key { PICT_I } else { 0 };
            self.pts += 1;
            let r = (f.send_frame)(self.enc, self.yuv);
            if r < 0 && r != EAGAIN {
                return Err(format!("avcodec_send_frame failed ({r})"));
            }
            loop {
                match (f.receive_packet)(self.enc, self.pkt) {
                    0 => {
                        let (data, size) = (*field::<*const u8>(self.pkt, off::PKT_DATA), *field::<c_int>(self.pkt, off::PKT_SIZE));
                        out.extend_from_slice(std::slice::from_raw_parts(data, size as usize));
                        (f.packet_unref)(self.pkt);
                    }
                    EAGAIN | EOF => break,
                    r => return Err(format!("avcodec_receive_packet failed ({r})")),
                }
            }
        }
        Ok(out)
    }
}

impl H264Encoder {
    /// The last frame that `encode_jpeg` took, scaled to `width` x `height` in BGRA: the picture of the local preview.
    pub fn preview(&mut self, width: u32, height: u32) -> Result<crate::Frame, String> {
        let f = self.f;
        let to = (width as c_int, height as c_int);
        let mut out = vec![0u8; (width * height * 4) as usize];
        // SAFETY: `yuv` is an allocated 4:2:0 frame of `size`; `out` holds `to` in BGRA.
        unsafe {
            if self.view.is_null() || self.view_size != to {
                (f.sws_free)(self.view);
                self.view = (f.sws_get)(self.size.0, self.size.1, PIX_YUV420P, to.0, to.1, crate::PIX_BGRA, SWS_BILINEAR, null_mut(), null_mut(), std::ptr::null());
                self.view_size = to;
                if self.view.is_null() {
                    return Err("sws_getContext failed for the preview".into());
                }
            }
            let dst = [out.as_mut_ptr(), null_mut(), null_mut(), null_mut()];
            let stride = [to.0 * 4, 0, 0, 0];
            (f.sws_scale)(self.view, self.yuv.cast::<*const u8>(), field::<c_int>(self.yuv, off::FRAME_LINESIZE), 0, self.size.1, dst.as_ptr(), stride.as_ptr());
        }
        Ok(crate::Frame { width, height, pts: self.pts, bgra: out })
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        // SAFETY: each pointer came from its FFmpeg allocator and is freed once.
        unsafe {
            (self.f.sws_free)(self.sws);
            (self.f.sws_free)(self.view);
            (self.f.frame_free)(&mut self.yuv);
            (self.f.packet_free)(&mut self.pkt);
            (self.f.free_context)(&mut self.enc);
        }
    }
}
