//! The camera: MJPEG frames from a V4L2 device, encoded to H.264 on a thread of their own. Linux only; other systems have no camera
//! yet. The call thread reads [`Frame`]s from [`Camera::frames`] and sends them on each sender that carries the camera track.
//!
//! - [`find`] picks `BARE_CAMERA` or the first device that captures video and is not a v4l2loopback device.
//! - The device gives 640x360 MJPEG at 15 frames a second. The encoder of `bare-media` turns each frame into one H.264 access unit.
//! - [`Camera::key`] asks for a key frame: the far side sent a PLI or a FIR.
//! - Each frame is also published at 320x180 under the key `camera`: the picture of the local preview.

use crate::audio::Wake;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::Instant;

/// One H.264 access unit in Annex B form, and the time the device gave its frame.
pub struct Frame {
    pub data: Vec<u8>,
    pub at: Instant,
}

/// A running camera. Dropping it stops the capture.
pub struct Camera {
    stop: Arc<AtomicBool>,
    pub key: Arc<AtomicBool>,
    pub frames: Receiver<Frame>,
    /// The time of the first frame: RTP timestamps count from it.
    pub start: Instant,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const FPS: u32 = 15;
const BIT_RATE: u32 = 600_000;

#[cfg(target_os = "linux")]
mod v4l2 {
    use std::ffi::{c_int, c_ulong, c_void};
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;

    unsafe extern "C" {
        fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
        fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> c_int;
    }

    pub const QUERYCAP: c_ulong = 0x8068_5600;
    pub const S_FMT: c_ulong = 0xc0d0_5605;
    pub const REQBUFS: c_ulong = 0xc014_5608;
    pub const QUERYBUF: c_ulong = 0xc058_5609;
    pub const QBUF: c_ulong = 0xc058_560f;
    pub const DQBUF: c_ulong = 0xc058_5611;
    pub const STREAMON: c_ulong = 0x4004_5612;
    pub const STREAMOFF: c_ulong = 0x4004_5613;
    pub const S_PARM: c_ulong = 0xc0cc_5616;
    pub const MJPG: u32 = u32::from_le_bytes(*b"MJPG");

    /// One V4L2 request on a buffer of the size of its struct. `EINTR` repeats it.
    pub fn call(f: &File, req: c_ulong, buf: &mut [u8]) -> io::Result<()> {
        loop {
            // SAFETY: `buf` is as large as the struct that `req` names; the kernel writes only inside it.
            if unsafe { ioctl(f.as_raw_fd(), req, buf.as_mut_ptr()) } == 0 {
                return Ok(());
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    pub fn put(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    }

    pub fn get(b: &[u8], at: usize) -> u32 {
        u32::from_ne_bytes(b[at..at + 4].try_into().expect("4 bytes"))
    }

    /// A `v4l2_buffer` of a capture buffer in mapped memory.
    pub fn buffer(index: u32) -> [u8; 88] {
        let mut b = [0u8; 88];
        put(&mut b, 0, index);
        put(&mut b, 4, 1);
        put(&mut b, 60, 1);
        b
    }

    /// A buffer of the device, mapped into this process.
    pub struct Map(pub *mut u8, pub usize);

    // SAFETY: only the camera thread reads the map, after it moves there.
    unsafe impl Send for Map {}

    impl Map {
        pub fn new(f: &File, len: usize, offset: u32) -> io::Result<Map> {
            // SAFETY: a shared read and write map of a buffer that the driver gave with this length and offset.
            let p = unsafe { mmap(std::ptr::null_mut(), len, 3, 1, f.as_raw_fd(), i64::from(offset)) };
            if p as isize == -1 { Err(io::Error::last_os_error()) } else { Ok(Map(p.cast(), len)) }
        }
    }

    impl Drop for Map {
        fn drop(&mut self) {
            // SAFETY: the map that `new` made, unmapped once.
            unsafe { munmap(self.0.cast(), self.1) };
        }
    }
}

/// The device path and the name of the camera, or `None` when there is none.
#[cfg(target_os = "linux")]
pub fn find() -> Option<(String, String)> {
    let named = std::env::var("BARE_CAMERA").ok();
    let paths: Vec<String> = match &named {
        Some(p) => vec![p.clone()],
        None => (0..16).map(|i| format!("/dev/video{i}")).collect(),
    };
    for p in paths {
        let Ok(f) = std::fs::File::options().read(true).write(true).open(&p) else { continue };
        let mut cap = [0u8; 104];
        if v4l2::call(&f, v4l2::QUERYCAP, &mut cap).is_err() || v4l2::get(&cap, 88) & 1 == 0 {
            continue;
        }
        let text = |b: &[u8]| String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned();
        // A loopback device shows what another program writes; it is a camera only when the user names it.
        if named.is_none() && text(&cap[..16]) == "v4l2 loopback" {
            continue;
        }
        return Some((p, text(&cap[16..48])));
    }
    None
}

#[cfg(not(target_os = "linux"))]
pub fn find() -> Option<(String, String)> {
    None
}

impl Camera {
    /// Open the camera of [`find`] and start its thread. `wake` runs after each frame.
    #[cfg(target_os = "linux")]
    pub fn start(wake: Wake, pictures: crate::Pictures) -> Result<Camera, String> {
        use v4l2::*;
        let s = |e: std::io::Error| e.to_string();
        let (path, _) = find().ok_or("no camera")?;
        let f = std::fs::File::options().read(true).write(true).open(&path).map_err(s)?;
        let mut fmt = [0u8; 208];
        put(&mut fmt, 0, 1);
        put(&mut fmt, 8, WIDTH);
        put(&mut fmt, 12, HEIGHT);
        put(&mut fmt, 16, MJPG);
        call(&f, S_FMT, &mut fmt).map_err(s)?;
        let (w, h) = (get(&fmt, 8), get(&fmt, 12));
        if get(&fmt, 16) != MJPG {
            return Err("the camera gives no MJPEG".into());
        }
        let mut parm = [0u8; 204];
        put(&mut parm, 0, 1);
        put(&mut parm, 12, 1);
        put(&mut parm, 16, FPS);
        // A device that keeps its own rate still works: the thread drops the extra frames.
        let _ = call(&f, S_PARM, &mut parm);
        let mut req = [0u8; 20];
        put(&mut req, 0, 4);
        put(&mut req, 4, 1);
        put(&mut req, 8, 1);
        call(&f, REQBUFS, &mut req).map_err(s)?;
        let mut maps = Vec::new();
        for i in 0..get(&req, 0) {
            let mut b = buffer(i);
            call(&f, QUERYBUF, &mut b).map_err(s)?;
            maps.push(Map::new(&f, get(&b, 72) as usize, get(&b, 64)).map_err(s)?);
            call(&f, QBUF, &mut b).map_err(s)?;
        }
        let mut on = 1u32.to_ne_bytes();
        call(&f, STREAMON, &mut on).map_err(s)?;
        let mut enc = bare_media::H264Encoder::new(w, h, FPS, BIT_RATE)?;
        let (stop, key) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(true)));
        let (tx, frames) = std::sync::mpsc::channel();
        let (stop2, key2) = (stop.clone(), key.clone());
        let thread = std::thread::Builder::new()
            .name("bare-camera".into())
            .spawn(move || {
                let gap = std::time::Duration::from_millis(1000 / u64::from(FPS) * 4 / 5);
                let mut last: Option<Instant> = None;
                while !stop2.load(Ordering::Relaxed) {
                    let mut fd = [rustix::event::PollFd::new(&f, rustix::event::PollFlags::IN)];
                    let t = rustix::event::Timespec { tv_sec: 0, tv_nsec: 200_000_000 };
                    if !matches!(rustix::event::poll(&mut fd, Some(&t)), Ok(n) if n > 0) {
                        continue;
                    }
                    let mut b = buffer(0);
                    if call(&f, DQBUF, &mut b).is_err() {
                        break;
                    }
                    let (i, n) = (get(&b, 0) as usize, get(&b, 8) as usize);
                    let at = Instant::now();
                    let jpeg = maps.get(i).filter(|m| n <= m.1).map(|m| {
                        // SAFETY: the driver filled `n` bytes of this mapped buffer and gives it back only after QBUF.
                        unsafe { std::slice::from_raw_parts(m.0, n) }.to_vec()
                    });
                    let _ = call(&f, QBUF, &mut b);
                    let Some(jpeg) = jpeg else { continue };
                    if last.is_some_and(|l| at - l < gap) {
                        continue;
                    }
                    last = Some(at);
                    let Ok(data) = enc.encode_jpeg(&jpeg, key2.swap(false, Ordering::Relaxed)) else { continue };
                    if let Ok(p) = enc.preview(320, 180) {
                        crate::publish(&pictures, "camera", p);
                    }
                    if !data.is_empty() {
                        if tx.send(Frame { data, at }).is_err() {
                            break;
                        }
                        wake();
                    }
                }
                let mut off = 1u32.to_ne_bytes();
                let _ = call(&f, STREAMOFF, &mut off);
            })
            .map_err(s)?;
        Ok(Camera { stop, key, frames, start: Instant::now(), thread: Some(thread) })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn start(_: Wake, _: crate::Pictures) -> Result<Camera, String> {
        Err("no camera".into())
    }
}
