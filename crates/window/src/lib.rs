//! The window: a small interface that shows a pixel buffer. `decisions.md` ("Platforms") asks for this.
//!
//! The program implements `App`. It says what size the picture has (`resize`) and draws the picture into the free buffer
//! of the window (`frame`: one `u32` per pixel, `0xAARRGGBB`, the alpha is ignored). No copy of the picture is made. The window decides *when* to ask for it: once after the first
//! size, once after each new size, and once after each `Control::redraw` or `Waker::wake`. It never asks twice for the
//! same change, and it asks at most once for each frame that the compositor shows.
//!
//! The backends are Wayland on Linux (`wayland.rs`, with `wl_shm` buffers) and Cocoa on a Mac with Apple silicon (`cocoa.rs`, with
//! `IOSurface` buffers). On another OS `none.rs` gives the same `Window` and `Waker`, and `Window::open` fails, so a headless program builds and runs there. A port to another OS adds a
//! module with the same `Window` and `Waker`, and nothing else changes. `redraw.rs` and `slots.rs` hold the rules that do not touch
//! the OS (when to draw, which buffer to use), so a port keeps them.
//!
//! Input (S4 topic 4): `App::event` gets the pointer and keyboard events (`input.rs`). The pointer position is in window
//! pixels. A key has its DOM `key` and `code` (the layout is read with xkbcommon, through smithay-client-toolkit), and the
//! window repeats a held key by itself. An event can ask for a new frame (`Control::redraw`) and for a cursor shape
//! (`Control::set_cursor`).
//!
//! Clipboard: `Control::set_clipboard` makes the window the owner of the selection, with the given data, and `Control::read_clipboard`
//! reads the selection of another program. The read is answered by one `Event::Clipboard`. The rules for the MIME types are in
//! `clipboard.rs`. The primary selection (middle click) and drag and drop are not here.
//!
//! Title: `Control::set_title` changes the title of the window (a program that has many pages shows the current one).
//!
//! Timers (S5): `App::tick` runs the work that is due and gives the time of the next work. The loop sleeps in `poll` until that
//! time at the latest, so page timers and `fetch` tasks run between input events. With no work due, the timeout is none.
//!
//! Scale: the buffer has one pixel for each device pixel. With `wp_fractional_scale_v1` and `wp_viewporter`, the buffer is the logical
//! size times the scale (`redraw::device_size`), and the viewport shows it at the logical size. Else the scale is a whole number and
//! goes to `wl_surface.set_buffer_scale`. `App::scale` gives the scale. Pointer positions stay in logical pixels.
//!
//! Not here yet: scroll events, touch, a text input method (IME), the primary selection and drag and drop.

pub mod clipboard;
pub mod input;
pub mod redraw;
#[cfg(test)]
mod redraw_scale_tests;
pub mod slots;
#[cfg(test)]
mod clipboard_tests;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod cocoa;
pub mod mac;
#[cfg(test)]
mod mac_keys_tests;
#[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
mod none;
#[cfg(target_os = "linux")]
mod wayland;

pub use input::{Cursor, Event, Mods};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub use cocoa::{Waker, Window};
#[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
pub use none::{Waker, Window};
#[cfg(target_os = "linux")]
pub use wayland::{Waker, Window};

/// Counts for a test or a measurement. Nothing here costs time in the loop.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    /// Frames committed.
    pub frames: u64,
    /// Buffers made (shared-memory pool and `wl_buffer`). Two for a window that never changes size.
    pub buffers_made: u64,
    /// Times the loop woke up: a Wayland event or a wake. An idle window adds none.
    pub wakeups: u64,
    /// `xdg_toplevel.configure` events.
    pub configures: u64,
}

/// What the program asks of the window for the frame in progress.
#[derive(Debug, Default)]
pub struct Control {
    pub(crate) close: bool,
    pub(crate) redraw: bool,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) set_clipboard: Option<Vec<(String, std::sync::Arc<[u8]>)>>,
    pub(crate) read_clipboard: Option<Vec<Vec<String>>>,
    pub(crate) title: Option<String>,
    pub(crate) buttons: Option<bool>,
    pub(crate) drag: bool,
}

impl Control {
    /// Close the window when this call returns.
    pub fn close(&mut self) {
        self.close = true;
    }

    /// Draw one more frame, after the compositor shows this one (an animation asks again on each frame).
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Show this cursor shape over the window from now on. The window keeps it until the next call.
    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.cursor = Some(cursor);
    }

    /// Set the title of the window. The backend with no window ignores it.
    pub fn set_title(&mut self, title: String) {
        self.title = Some(title);
    }

    /// Draw under the title bar of the window from now on, and show or hide its buttons (close, minimize, zoom). Only a Mac has such a title bar:
    /// the Wayland backend ignores the call.
    pub fn title_buttons(&mut self, show: bool) {
        self.buttons = Some(show);
    }

    /// The press of this event moves the window (a second click zooms it). For a program that draws under the title bar; only on a Mac.
    pub fn drag_window(&mut self) {
        self.drag = true;
    }

    /// Own the clipboard with this data, one entry for each MIME type. `text/plain` is offered under all the text names. The data
    /// is served to other programs until another program copies. A window with no seat or no data device ignores the call.
    pub fn set_clipboard(&mut self, data: Vec<(String, std::sync::Arc<[u8]>)>) {
        self.set_clipboard = Some(data);
    }

    /// Read the clipboard. For each group, the first MIME type of it that the owner offers is read (`clipboard::TEXT`, `clipboard::IMAGE`).
    /// The answer is one `Event::Clipboard`, also when nothing could be read (no items).
    pub fn read_clipboard(&mut self, groups: &[&[&str]]) {
        self.read_clipboard = Some(groups.iter().map(|g| g.iter().map(|m| m.to_string()).collect()).collect());
    }
}

/// The program that the window shows.
pub trait App {
    /// The window is `width` by `height` buffer pixels now. Called before `frame`, once for each new size (and for the first).
    fn resize(&mut self, width: u32, height: u32);

    /// The output has `scale` buffer pixels for each logical pixel now (1, 1.5, 2). Called before the `resize` that follows the change.
    /// The logical size is the buffer size divided by `scale`. A program that ignores it draws at the buffer size, small and sharp.
    fn scale(&mut self, scale: f32) {
        let _ = scale;
    }

    /// Draw the picture at the size of the last `resize` into `out`: `width * height` pixels, row by row from the top. `out` is the
    /// free buffer of the window. It holds an older frame or nothing, so draw all of it. Give `false` to keep the frame on screen
    /// (a page that waits for its next document): the window shows `out` then only if no frame of this size is on screen, filled white.
    fn frame(&mut self, ctl: &mut Control, out: &mut [u32]) -> bool;

    /// A pointer or keyboard event. All the events of one round of the loop come before the next `frame`, so a burst of
    /// events makes one frame. Ask for one with `ctl.redraw()` when the event changed what the picture shows.
    fn event(&mut self, event: Event, ctl: &mut Control) {
        let _ = (event, ctl);
    }

    /// Run the work that is due now: the timers of a page, the jobs of a test driver. Gives when work is due next; `None` means only
    /// after an event or a wake. The loop calls it once in each round, after the events and before the draw, and sleeps until that
    /// time at the latest. Ask for a frame with `ctl.redraw()` when the work changed the picture.
    fn tick(&mut self, ctl: &mut Control) -> Option<std::time::Instant> {
        let _ = ctl;
        None
    }

    /// The loop ends a round and goes to sleep. `busy` is the time since it woke: the events, `tick` and the draw of the round.
    fn round(&mut self, busy: std::time::Duration) {
        let _ = busy;
    }
}

/// What a window needs to open.
#[derive(Debug, Clone)]
pub struct Config {
    pub title: String,
    pub app_id: String,
    /// The size to use when the compositor leaves it to us.
    pub size: (u32, u32),
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}
