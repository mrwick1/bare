//! Sound output through the PulseAudio simple API (`libpulse-simple.so.0`, opened at run time). On a PipeWire system, `pipewire-pulse` serves it.
//! `write` blocks until the server takes the samples, so the caller is an audio thread.

use crate::{OUT_CHANNELS, OUT_RATE};
use bare_os::dl::Lib;
use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

type P = *mut c_void;

/// `pa_sample_spec`: format, rate, channels (12 bytes).
#[repr(C)]
struct Spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

const PA_SAMPLE_FLOAT32LE: c_int = 5;
const PA_STREAM_PLAYBACK: c_int = 1;

struct Pulse {
    new: unsafe extern "C" fn(*const c_char, *const c_char, c_int, *const c_char, *const c_char, *const Spec, P, P, *mut c_int) -> P,
    write: unsafe extern "C" fn(P, *const c_void, usize, *mut c_int) -> c_int,
    latency: unsafe extern "C" fn(P, *mut c_int) -> u64,
    flush: unsafe extern "C" fn(P, *mut c_int) -> c_int,
    free: unsafe extern "C" fn(P),
}

fn pulse() -> Option<&'static Pulse> {
    static L: OnceLock<Option<Pulse>> = OnceLock::new();
    L.get_or_init(|| {
        let lib = Lib::open("libpulse-simple.so.0")?;
        // SAFETY: each symbol is cast to the type of its declaration in `pulse/simple.h`.
        unsafe {
            Some(Pulse {
                new: std::mem::transmute(lib.sym("pa_simple_new")?),
                write: std::mem::transmute(lib.sym("pa_simple_write")?),
                latency: std::mem::transmute(lib.sym("pa_simple_get_latency")?),
                flush: std::mem::transmute(lib.sym("pa_simple_flush")?),
                free: std::mem::transmute(lib.sym("pa_simple_free")?),
            })
        }
    })
    .as_ref()
}

/// One playback stream: `f32` stereo at 48 kHz.
pub struct AudioOut {
    p: &'static Pulse,
    s: P,
}

// SAFETY: a `pa_simple` stream is used by one thread at a time.
unsafe impl Send for AudioOut {}

impl AudioOut {
    /// Connect to the sound server. `name` is the stream name that the mixer shows.
    pub fn open(name: &str) -> Result<AudioOut, String> {
        let p = pulse().ok_or("no libpulse-simple.so.0")?;
        let (app, stream) = (c"bare", CString::new(name).map_err(|e| e.to_string())?);
        let spec = Spec { format: PA_SAMPLE_FLOAT32LE, rate: OUT_RATE, channels: OUT_CHANNELS as u8 };
        let mut err = 0;
        // SAFETY: C strings, a valid spec, and null for the default server, device, map and buffer sizes.
        let s = unsafe { (p.new)(null(), app.as_ptr(), PA_STREAM_PLAYBACK, null(), stream.as_ptr(), &spec, null_mut(), null_mut(), &mut err) };
        if s.is_null() { Err(format!("pa_simple_new failed ({err})")) } else { Ok(AudioOut { p, s }) }
    }

    /// Play interleaved samples. Blocks until the server takes them.
    pub fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        let mut err = 0;
        // SAFETY: `samples` is valid for its length in bytes.
        let r = unsafe { (self.p.write)(self.s, samples.as_ptr().cast(), std::mem::size_of_val(samples), &mut err) };
        if r < 0 { Err(format!("pa_simple_write failed ({err})")) } else { Ok(()) }
    }

    /// The delay from the end of the written samples to the speaker.
    pub fn latency(&mut self) -> Result<std::time::Duration, String> {
        let mut err = 0;
        // SAFETY: an open stream.
        let us = unsafe { (self.p.latency)(self.s, &mut err) };
        if us == u64::MAX { Err(format!("pa_simple_get_latency failed ({err})")) } else { Ok(std::time::Duration::from_micros(us)) }
    }

    /// Drop the samples that were not played yet (pause, seek).
    pub fn flush(&mut self) {
        let mut err = 0;
        // SAFETY: an open stream.
        unsafe { (self.p.flush)(self.s, &mut err) };
    }
}

impl Drop for AudioOut {
    fn drop(&mut self) {
        // SAFETY: the stream came from `pa_simple_new` and is freed once.
        unsafe { (self.p.free)(self.s) };
    }
}
