//! Shared libraries opened at run time (`dlopen`). A library that is missing gives `None`, and the caller turns the feature off.

use std::ffi::{CString, c_char, c_int, c_void};

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;

/// An open library. It is never closed: the functions read from it live for the whole process.
pub struct Lib(*mut c_void);

// SAFETY: a `dlopen` handle may be used from any thread.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

impl Lib {
    /// Open a library by its file name, for example `libavcodec.so.63`. On macOS that is `libavcodec.63.dylib`, in the folders of the system or of
    /// Homebrew. A name with no `.so.` is a path.
    pub fn open(name: &str) -> Option<Lib> {
        if cfg!(target_os = "macos")
            && let Some((stem, version)) = name.split_once(".so.")
        {
            return ["", "/opt/homebrew/lib/"].into_iter().find_map(|dir| Lib::open(&format!("{dir}{stem}.{version}.dylib")));
        }
        let name = CString::new(name).ok()?;
        // SAFETY: `name` is a C string.
        let h = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        (!h.is_null()).then_some(Lib(h))
    }

    /// The address of a symbol, or `None`. The caller casts it to the right function type.
    pub fn sym(&self, name: &str) -> Option<*mut c_void> {
        let name = CString::new(name).ok()?;
        // SAFETY: `self.0` is an open handle and `name` is a C string.
        let p = unsafe { dlsym(self.0, name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }
}
