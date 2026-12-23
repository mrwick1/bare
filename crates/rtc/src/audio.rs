//! Capture and playback through `libpulse.so.0` on its threaded mainloop, opened at run time. 48 kHz mono `s16le`. PulseAudio
//! runs our callbacks on its own thread, with the mainloop lock held. They only move samples between a stream and a
//! [`crate::ring`] and call `wake`: they take no lock and allocate nothing.
//!
//! `wake` runs inside a callback. It must not block, and it must not call into or drop an [`Audio`] or a [`Stream`].

use crate::ring::{Consumer, Producer};
use bare_os::dl::Lib;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock};

type P = *mut c_void;
/// `pa_context_notify_cb_t` and `pa_stream_notify_cb_t`.
type Notify = Option<unsafe extern "C" fn(P, P)>;
/// `pa_stream_request_cb_t`.
type Request = Option<unsafe extern "C" fn(P, usize, P)>;
/// Tells the owner of a ring that it has work: captured samples to read, or room to fill.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// `pa_sample_spec`.
#[repr(C)]
struct Spec {
    format: c_int,
    rate: u32,
    channels: u8,
}

/// `pa_buffer_attr`, in bytes. `u32::MAX` leaves a field to the server.
#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

const PA_SAMPLE_S16LE: c_int = 3;
const PA_CONTEXT_NOAUTOSPAWN: c_int = 1;
const PA_CONTEXT_READY: c_int = 4;
const PA_CONTEXT_FAILED: c_int = 5;
const PA_CONTEXT_TERMINATED: c_int = 6;
const PA_STREAM_READY: c_int = 2;
const PA_STREAM_FAILED: c_int = 3;
const PA_STREAM_TERMINATED: c_int = 4;
const PA_STREAM_DONT_MOVE: c_int = 0x0200;
const PA_STREAM_ADJUST_LATENCY: c_int = 0x2000;
const PA_SEEK_RELATIVE: c_int = 0;

/// Samples in 20 ms.
const FRAME: usize = 960;
const FRAME_BYTES: u32 = FRAME as u32 * 2;
/// Written to the capture ring for a hole in the record stream.
const SILENCE: [i16; FRAME] = [0; FRAME];

struct Pulse {
    mainloop_new: unsafe extern "C" fn() -> P,
    mainloop_get_api: unsafe extern "C" fn(P) -> P,
    mainloop_start: unsafe extern "C" fn(P) -> c_int,
    mainloop_stop: unsafe extern "C" fn(P),
    mainloop_free: unsafe extern "C" fn(P),
    mainloop_lock: unsafe extern "C" fn(P),
    mainloop_unlock: unsafe extern "C" fn(P),
    mainloop_wait: unsafe extern "C" fn(P),
    mainloop_signal: unsafe extern "C" fn(P, c_int),
    context_new: unsafe extern "C" fn(P, *const c_char) -> P,
    context_connect: unsafe extern "C" fn(P, *const c_char, c_int, P) -> c_int,
    context_get_state: unsafe extern "C" fn(P) -> c_int,
    context_set_state_callback: unsafe extern "C" fn(P, Notify, P),
    context_disconnect: unsafe extern "C" fn(P),
    context_unref: unsafe extern "C" fn(P),
    stream_new: unsafe extern "C" fn(P, *const c_char, *const Spec, P) -> P,
    stream_connect_record:
        unsafe extern "C" fn(P, *const c_char, *const BufferAttr, c_int) -> c_int,
    stream_connect_playback:
        unsafe extern "C" fn(P, *const c_char, *const BufferAttr, c_int, P, P) -> c_int,
    stream_set_read_callback: unsafe extern "C" fn(P, Request, P),
    stream_set_write_callback: unsafe extern "C" fn(P, Request, P),
    stream_set_state_callback: unsafe extern "C" fn(P, Notify, P),
    stream_get_state: unsafe extern "C" fn(P) -> c_int,
    stream_peek: unsafe extern "C" fn(P, *mut *const c_void, *mut usize) -> c_int,
    stream_drop: unsafe extern "C" fn(P) -> c_int,
    stream_begin_write: unsafe extern "C" fn(P, *mut *mut c_void, *mut usize) -> c_int,
    stream_write: unsafe extern "C" fn(
        P,
        *const c_void,
        usize,
        Option<unsafe extern "C" fn(P)>,
        i64,
        c_int,
    ) -> c_int,
    stream_cork: unsafe extern "C" fn(P, c_int, Option<unsafe extern "C" fn(P, c_int, P)>, P) -> P,
    stream_disconnect: unsafe extern "C" fn(P) -> c_int,
    stream_unref: unsafe extern "C" fn(P),
    operation_unref: unsafe extern "C" fn(P),
}

// The field of each `transmute` gives its target type.
#[allow(clippy::missing_transmute_annotations)]
fn pulse() -> Option<&'static Pulse> {
    static L: OnceLock<Option<Pulse>> = OnceLock::new();
    L.get_or_init(|| {
        let lib = Lib::open("libpulse.so.0")?;
        // SAFETY: each symbol is cast to the type of its declaration in the `pulse/*.h` headers.
        unsafe {
            Some(Pulse {
                mainloop_new: std::mem::transmute(lib.sym("pa_threaded_mainloop_new")?),
                mainloop_get_api: std::mem::transmute(lib.sym("pa_threaded_mainloop_get_api")?),
                mainloop_start: std::mem::transmute(lib.sym("pa_threaded_mainloop_start")?),
                mainloop_stop: std::mem::transmute(lib.sym("pa_threaded_mainloop_stop")?),
                mainloop_free: std::mem::transmute(lib.sym("pa_threaded_mainloop_free")?),
                mainloop_lock: std::mem::transmute(lib.sym("pa_threaded_mainloop_lock")?),
                mainloop_unlock: std::mem::transmute(lib.sym("pa_threaded_mainloop_unlock")?),
                mainloop_wait: std::mem::transmute(lib.sym("pa_threaded_mainloop_wait")?),
                mainloop_signal: std::mem::transmute(lib.sym("pa_threaded_mainloop_signal")?),
                context_new: std::mem::transmute(lib.sym("pa_context_new")?),
                context_connect: std::mem::transmute(lib.sym("pa_context_connect")?),
                context_get_state: std::mem::transmute(lib.sym("pa_context_get_state")?),
                context_set_state_callback: std::mem::transmute(
                    lib.sym("pa_context_set_state_callback")?,
                ),
                context_disconnect: std::mem::transmute(lib.sym("pa_context_disconnect")?),
                context_unref: std::mem::transmute(lib.sym("pa_context_unref")?),
                stream_new: std::mem::transmute(lib.sym("pa_stream_new")?),
                stream_connect_record: std::mem::transmute(lib.sym("pa_stream_connect_record")?),
                stream_connect_playback: std::mem::transmute(
                    lib.sym("pa_stream_connect_playback")?,
                ),
                stream_set_read_callback: std::mem::transmute(
                    lib.sym("pa_stream_set_read_callback")?,
                ),
                stream_set_write_callback: std::mem::transmute(
                    lib.sym("pa_stream_set_write_callback")?,
                ),
                stream_set_state_callback: std::mem::transmute(
                    lib.sym("pa_stream_set_state_callback")?,
                ),
                stream_get_state: std::mem::transmute(lib.sym("pa_stream_get_state")?),
                stream_peek: std::mem::transmute(lib.sym("pa_stream_peek")?),
                stream_drop: std::mem::transmute(lib.sym("pa_stream_drop")?),
                stream_begin_write: std::mem::transmute(lib.sym("pa_stream_begin_write")?),
                stream_write: std::mem::transmute(lib.sym("pa_stream_write")?),
                stream_cork: std::mem::transmute(lib.sym("pa_stream_cork")?),
                stream_disconnect: std::mem::transmute(lib.sym("pa_stream_disconnect")?),
                stream_unref: std::mem::transmute(lib.sym("pa_stream_unref")?),
                operation_unref: std::mem::transmute(lib.sym("pa_operation_unref")?),
            })
        }
    })
    .as_ref()
}

/// The mainloop and its context. [`Audio`] and each [`Stream`] hold it, so it lives until the last of them is dropped.
struct Server {
    p: &'static Pulse,
    mainloop: P,
    context: P,
}

// SAFETY: a threaded mainloop and its objects may be used from any thread that holds the mainloop lock. Every use outside a
// callback takes it (`lock`), except in `open` before the thread starts and in `drop` after it stops.
unsafe impl Send for Server {}
// SAFETY: as above: the lock serialises the users.
unsafe impl Sync for Server {}

impl Server {
    /// Take the mainloop lock until the guard drops. The lock is recursive. Never call this from a callback.
    fn lock(&self) -> Locked<'_> {
        // SAFETY: a live mainloop.
        unsafe { (self.p.mainloop_lock)(self.mainloop) };
        Locked(self)
    }

    /// Release the lock, sleep until a callback signals, and take the lock again.
    fn wait(&self, _lock: &Locked<'_>) {
        // SAFETY: a running mainloop whose lock this thread holds.
        unsafe { (self.p.mainloop_wait)(self.mainloop) };
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: the last owner, without the lock. After `stop` no callback runs, so the context and the mainloop are freed once.
        unsafe {
            (self.p.mainloop_stop)(self.mainloop);
            if !self.context.is_null() {
                (self.p.context_disconnect)(self.context);
                (self.p.context_unref)(self.context);
            }
            (self.p.mainloop_free)(self.mainloop);
        }
    }
}

struct Locked<'a>(&'a Server);

impl Drop for Locked<'_> {
    fn drop(&mut self) {
        // SAFETY: the guard holds one level of the lock.
        unsafe { (self.0.p.mainloop_unlock)(self.0.mainloop) };
    }
}

/// What a data callback works on: the ring end of its stream and the wake call.
struct Io<R> {
    ring: R,
    wake: Wake,
}

/// One connection to the sound server, with its own PulseAudio thread.
pub struct Audio(Arc<Server>);

impl Audio {
    /// Connect to the default sound server and wait until it is ready. `name` is the application name that the mixer shows.
    pub fn open(name: &str) -> Result<Audio, String> {
        let p = pulse().ok_or("no libpulse.so.0")?;
        let name = CString::new(name).map_err(|e| e.to_string())?;
        // SAFETY: no arguments.
        let mainloop = unsafe { (p.mainloop_new)() };
        if mainloop.is_null() {
            return Err("pa_threaded_mainloop_new failed".into());
        }
        let mut server = Server {
            p,
            mainloop,
            context: null_mut(),
        };
        // SAFETY: a new mainloop and a C string.
        server.context = unsafe { (p.context_new)((p.mainloop_get_api)(mainloop), name.as_ptr()) };
        if server.context.is_null() {
            return Err("pa_context_new failed".into());
        }
        // SAFETY: a new context and mainloop; the callback takes the mainloop, which outlives the context.
        unsafe { (p.context_set_state_callback)(server.context, Some(on_state), mainloop) };
        // SAFETY: a mainloop that was not started.
        if unsafe { (p.mainloop_start)(mainloop) } < 0 {
            return Err("pa_threaded_mainloop_start failed".into());
        }
        {
            let lock = server.lock();
            // No autospawn: it starts a process, which the sandbox denies.
            // SAFETY: the lock is held; null is the default server and no spawn hooks.
            if unsafe {
                (p.context_connect)(server.context, null(), PA_CONTEXT_NOAUTOSPAWN, null_mut())
            } < 0
            {
                return Err("pa_context_connect failed".into());
            }
            loop {
                // SAFETY: a live context, under the lock.
                match unsafe { (p.context_get_state)(server.context) } {
                    PA_CONTEXT_READY => break,
                    PA_CONTEXT_FAILED | PA_CONTEXT_TERMINATED => {
                        return Err("no PulseAudio server".into());
                    }
                    _ => server.wait(&lock),
                }
            }
        }
        Ok(Audio(Arc::new(server)))
    }

    /// Record from `device` (`None` is the default source) into `ring`. `wake` is called when the ring holds 20 ms or more. A
    /// full ring drops the new samples.
    pub fn capture(
        &self,
        device: Option<&str>,
        ring: Producer,
        wake: Wake,
    ) -> Result<Stream, String> {
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: FRAME_BYTES,
        };
        self.stream(c"capture", device, Io { ring, wake }, |p, s, io, device| {
            // SAFETY: a new stream under the lock. `io` is the `Io<Producer>` that `on_read` expects, and it outlives the stream.
            unsafe {
                (p.stream_set_read_callback)(s, Some(on_read), io);
                (p.stream_connect_record)(
                    s,
                    device,
                    &attr,
                    PA_STREAM_ADJUST_LATENCY | PA_STREAM_DONT_MOVE,
                )
            }
        })
    }

    /// Play `ring` on `device` (`None` is the default sink), with silence when the ring is short. `wake` is called when the ring
    /// holds less than 40 ms.
    pub fn playback(
        &self,
        device: Option<&str>,
        ring: Consumer,
        wake: Wake,
    ) -> Result<Stream, String> {
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: FRAME_BYTES,
            prebuf: u32::MAX,
            minreq: FRAME_BYTES / 2,
            fragsize: u32::MAX,
        };
        self.stream(
            c"playback",
            device,
            Io { ring, wake },
            |p, s, io, device| {
                // SAFETY: a new stream under the lock. `io` is the `Io<Consumer>` that `on_write` expects, and it outlives the stream.
                unsafe {
                    (p.stream_set_write_callback)(s, Some(on_write), io);
                    (p.stream_connect_playback)(
                        s,
                        device,
                        &attr,
                        PA_STREAM_ADJUST_LATENCY | PA_STREAM_DONT_MOVE,
                        null_mut(),
                        null_mut(),
                    )
                }
            },
        )
    }

    /// Make a stream, connect it with `connect` (stream, callback data, device), and wait until it is ready.
    fn stream<R: Send + 'static>(
        &self,
        name: &CStr,
        device: Option<&str>,
        io: Io<R>,
        connect: impl FnOnce(&Pulse, P, P, *const c_char) -> c_int,
    ) -> Result<Stream, String> {
        let server = &self.0;
        let p = server.p;
        let device = device
            .map(CString::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        let spec = Spec {
            format: PA_SAMPLE_S16LE,
            rate: 48_000,
            channels: 1,
        };
        let lock = server.lock();
        // SAFETY: a live context under the lock, a C string, a valid spec and the default channel map.
        let s = unsafe { (p.stream_new)(server.context, name.as_ptr(), &spec, null_mut()) };
        if s.is_null() {
            return Err("pa_stream_new failed".into());
        }
        let io = Box::into_raw(Box::new(io));
        // From here the drop of `stream` undoes the stream and the box, also on an error.
        let stream = Stream {
            server: server.clone(),
            s,
            io,
        };
        // SAFETY: a new stream under the lock; the callback takes the mainloop.
        unsafe { (p.stream_set_state_callback)(s, Some(on_state), server.mainloop) };
        if connect(
            p,
            s,
            io.cast(),
            device.as_deref().map_or(null(), CStr::as_ptr),
        ) < 0
        {
            return Err(format!(
                "could not connect the {} stream",
                name.to_string_lossy()
            ));
        }
        loop {
            // SAFETY: a live stream under the lock.
            match unsafe { (p.stream_get_state)(s) } {
                PA_STREAM_READY => return Ok(stream),
                PA_STREAM_FAILED | PA_STREAM_TERMINATED => {
                    return Err(format!("the {} stream failed", name.to_string_lossy()));
                }
                _ => server.wait(&lock),
            }
        }
    }
}

/// A capture or playback stream. It stops when it is dropped.
pub struct Stream {
    server: Arc<Server>,
    s: P,
    /// The `Box<Io<_>>` that the data callback reads.
    io: *mut dyn Send,
}

// SAFETY: `s` is used only under the mainloop lock, and what `io` points to is `Send`.
unsafe impl Send for Stream {}

impl Stream {
    /// Pause (`true`) or resume the stream.
    pub fn cork(&self, cork: bool) {
        let p = self.server.p;
        let _lock = self.server.lock();
        // SAFETY: a live stream under the lock, with no completion callback.
        unsafe {
            let op = (p.stream_cork)(self.s, c_int::from(cork), None, null_mut());
            if !op.is_null() {
                (p.operation_unref)(op);
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let p = self.server.p;
        {
            let _lock = self.server.lock();
            // SAFETY: a live stream under the lock, freed once. No callback of this stream runs after this block.
            unsafe {
                (p.stream_set_read_callback)(self.s, None, null_mut());
                (p.stream_set_write_callback)(self.s, None, null_mut());
                (p.stream_set_state_callback)(self.s, None, null_mut());
                (p.stream_disconnect)(self.s);
                (p.stream_unref)(self.s);
            }
        }
        // SAFETY: `io` came from `Box::into_raw`, and no callback holds it now.
        drop(unsafe { Box::from_raw(self.io) });
    }
}

/// The context or a stream changed state: wake the thread that waits for it.
unsafe extern "C" fn on_state(_object: P, mainloop: P) {
    if let Some(p) = pulse() {
        // SAFETY: the mainloop that runs this callback.
        unsafe { (p.mainloop_signal)(mainloop, 0) };
    }
}

unsafe extern "C" fn on_read(s: P, _bytes: usize, io: P) {
    let Some(p) = pulse() else { return };
    // SAFETY: `capture` set this callback with its `Io<Producer>`, which lives while the callback is set. Callbacks run one at a
    // time on the PulseAudio thread.
    let io = unsafe { &*io.cast::<Io<Producer>>() };
    loop {
        let (mut data, mut bytes) = (null(), 0);
        // SAFETY: a record stream in its own callback.
        if unsafe { (p.stream_peek)(s, &mut data, &mut bytes) } < 0 || bytes == 0 {
            break;
        }
        if data.is_null() {
            // A hole: the same time of silence.
            let mut left = bytes / 2;
            while left > 0 {
                let pushed = io.ring.push(&SILENCE[..left.min(FRAME)]);
                if pushed == 0 {
                    break;
                }
                left -= pushed;
            }
        } else {
            // SAFETY: `peek` gave `bytes` readable bytes, valid until `drop`.
            unsafe { io.ring.push_raw(data.cast(), bytes / 2) };
        }
        // SAFETY: drops the fragment that `peek` gave.
        unsafe { (p.stream_drop)(s) };
    }
    if io.ring.len() >= FRAME {
        (io.wake)();
    }
}

unsafe extern "C" fn on_write(s: P, bytes: usize, io: P) {
    let Some(p) = pulse() else { return };
    // SAFETY: `playback` set this callback with its `Io<Consumer>`, which lives while the callback is set. Callbacks run one at a
    // time on the PulseAudio thread.
    let io = unsafe { &*io.cast::<Io<Consumer>>() };
    let mut left = bytes & !1;
    while left > 0 {
        let (mut data, mut len) = (null_mut(), left);
        // SAFETY: a playback stream in its own callback. The server gives a buffer of `len` bytes.
        if unsafe { (p.stream_begin_write)(s, &mut data, &mut len) } < 0 || data.is_null() {
            break;
        }
        let len = len.min(left) & !1;
        if len == 0 {
            break;
        }
        let data = data.cast::<u8>();
        // SAFETY: `data` takes `len` bytes: samples from the ring, then zeros. `write` gets the buffer that `begin_write` gave.
        let written = unsafe {
            let got = io.ring.pop_raw(data, len / 2) * 2;
            data.add(got).write_bytes(0, len - got);
            (p.stream_write)(s, data.cast(), len, None, 0, PA_SEEK_RELATIVE)
        };
        if written < 0 {
            break;
        }
        left -= len;
    }
    if io.ring.len() < 2 * FRAME {
        (io.wake)();
    }
}
