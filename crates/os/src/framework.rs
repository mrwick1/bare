//! Apple frameworks, opened at run time on first use. A process that needs no font and no certificate then loads none of them.

use crate::dl::Lib;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

/// A Core Foundation object, an instance of any class.
pub type P = *const c_void;

/// `framework!(NAME, "path", { fn Function(types) -> type; } { constants; })`: a struct with the functions and the constants of a framework,
/// and `NAME::get()`, which opens the framework once. A constant is the object that the symbol points to.
#[macro_export]
macro_rules! framework {
    ($api:ident, $path:literal, { $(fn $f:ident($($a:ty),*) $(-> $r:ty)?;)* } { $($c:ident;)* }) => {
        #[allow(non_snake_case, non_upper_case_globals)]
        pub struct $api {
            $(pub $f: unsafe extern "C" fn($($a),*) $(-> $r)?,)*
            $(pub $c: $crate::framework::P,)*
        }
        // SAFETY: functions and constant objects of a framework that is never closed.
        unsafe impl Send for $api {}
        unsafe impl Sync for $api {}

        impl $api {
            pub fn get() -> Option<&'static $api> {
                static API: std::sync::OnceLock<Option<$api>> = std::sync::OnceLock::new();
                API.get_or_init(|| {
                    let lib = $crate::dl::Lib::open($path)?;
                    // SAFETY: each type is the one of the declaration in the headers of the framework, and a constant is a pointer to an object.
                    #[allow(clippy::missing_transmute_annotations)]
                    unsafe {
                        Some($api {
                            $($f: std::mem::transmute(lib.sym(stringify!($f))?),)*
                            $($c: *lib.sym(stringify!($c))?.cast(),)*
                        })
                    }
                })
                .as_ref()
            }
        }
    };
}
pub use framework;

framework!(CoreFoundation, "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation", {
    fn CFRelease(P);
    fn CFEqual(P, P) -> u8;
    fn CFArrayGetCount(P) -> isize;
    fn CFArrayGetValueAtIndex(P, isize) -> P;
    fn CFDataGetLength(P) -> isize;
    fn CFDataGetBytePtr(P) -> *const u8;
    fn CFDictionaryGetValue(P, P) -> P;
    fn CFDictionaryCreate(P, *const P, *const P, isize, *const c_void, *const c_void) -> P;
    fn CFSetCreate(P, *const P, isize, *const c_void) -> P;
    fn CFNumberGetValue(P, isize, *mut c_void) -> u8;
    fn CFStringCreateWithBytes(P, *const u8, isize, u32, u8) -> P;
    fn CFStringGetCString(P, *mut c_char, isize, u32) -> u8;
    fn CFURLGetFileSystemRepresentation(P, u8, *mut u8, isize) -> u8;
    fn CFPreferencesCopyAppValue(P, P) -> P;
} {
    kCFPreferencesCurrentApplication;
});

/// `kCFTypeDictionaryKeyCallBacks`, `kCFTypeDictionaryValueCallBacks` and `kCFTypeSetCallBacks`: structs, so their address is what a call takes.
struct CallBacks([usize; 3]);

fn callbacks() -> Option<&'static CallBacks> {
    static C: std::sync::OnceLock<Option<CallBacks>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let lib = Lib::open("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")?;
        let at = |name| Some(lib.sym(name)? as usize);
        Some(CallBacks([at("kCFTypeDictionaryKeyCallBacks")?, at("kCFTypeDictionaryValueCallBacks")?, at("kCFTypeSetCallBacks")?]))
    })
    .as_ref()
}

const UTF8: u32 = 0x0800_0100;

/// An object that we own. It is released at the end.
pub struct Owned(P);

impl Owned {
    /// Take an object from a function whose name has `Create` or `Copy`. `None` for a null one.
    ///
    /// # Safety
    /// `p` is null or an object that the caller owns.
    pub unsafe fn new(p: P) -> Option<Owned> {
        (!p.is_null()).then(|| Owned(p))
    }

    pub fn get(&self) -> P {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        if let Some(cf) = CoreFoundation::get() {
            // SAFETY: we own one count of the object.
            unsafe { (cf.CFRelease)(self.0) };
        }
    }
}

impl CoreFoundation {
    pub fn string(&self, s: &str) -> Option<Owned> {
        // SAFETY: the call copies `s.len()` bytes.
        unsafe { Owned::new((self.CFStringCreateWithBytes)(null_mut(), s.as_ptr(), s.len() as isize, UTF8, 0)) }
    }

    /// # Safety
    /// `s` is null or a live `CFString`.
    pub unsafe fn text(&self, s: P) -> Option<String> {
        let mut buf = [0 as c_char; 1024];
        // SAFETY: the call writes at most the length of `buf`, with a zero at the end.
        unsafe { (!s.is_null() && (self.CFStringGetCString)(s, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0).then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()) }
    }

    /// The items of an array. They live as long as the array.
    ///
    /// # Safety
    /// `a` is null or a live `CFArray`.
    pub unsafe fn items(&self, a: P) -> Vec<P> {
        if a.is_null() {
            return Vec::new();
        }
        // SAFETY: each index is below the count.
        unsafe { (0..(self.CFArrayGetCount)(a)).map(|i| (self.CFArrayGetValueAtIndex)(a, i)).collect() }
    }

    /// The bytes of a `CFData`.
    ///
    /// # Safety
    /// `d` is a live `CFData`.
    pub unsafe fn bytes(&self, d: P) -> Vec<u8> {
        // SAFETY: the data has this many bytes. The pointer of empty data can be null.
        unsafe {
            let n = (self.CFDataGetLength)(d) as usize;
            if n == 0 { Vec::new() } else { std::slice::from_raw_parts((self.CFDataGetBytePtr)(d), n).to_vec() }
        }
    }

    /// A number as `f64`, or `None` for null.
    ///
    /// # Safety
    /// `n` is null or a live `CFNumber`.
    pub unsafe fn number(&self, n: P) -> Option<f64> {
        const DOUBLE: isize = 13; // kCFNumberDoubleType
        let mut v = 0f64;
        // SAFETY: the call writes a double.
        unsafe { (!n.is_null() && (self.CFNumberGetValue)(n, DOUBLE, (&raw mut v).cast()) != 0).then_some(v) }
    }

    /// The path of a file URL.
    ///
    /// # Safety
    /// `url` is null or a live `CFURL`.
    pub unsafe fn path(&self, url: P) -> Option<std::path::PathBuf> {
        let mut buf = [0u8; 4096];
        // SAFETY: the call writes at most the length of `buf`, with a zero at the end.
        let ok = !url.is_null() && unsafe { (self.CFURLGetFileSystemRepresentation)(url, 1, buf.as_mut_ptr(), buf.len() as isize) } != 0;
        let name = ok.then(|| CStr::from_bytes_until_nul(&buf).ok()).flatten()?;
        Some(std::path::PathBuf::from(name.to_str().ok()?))
    }

    /// A dictionary with these live keys and values.
    ///
    /// # Safety
    /// All pointers are live objects.
    pub unsafe fn dictionary(&self, of: &[(P, P)]) -> Option<Owned> {
        let (keys, values): (Vec<P>, Vec<P>) = of.iter().copied().unzip();
        let c = callbacks()?;
        // SAFETY: both lists have `of.len()` objects, and the dictionary keeps a count of each.
        unsafe { Owned::new((self.CFDictionaryCreate)(null_mut(), keys.as_ptr(), values.as_ptr(), of.len() as isize, c.0[0] as P, c.0[1] as P)) }
    }

    /// A set of these live objects.
    ///
    /// # Safety
    /// All pointers are live objects.
    pub unsafe fn set(&self, of: &[P]) -> Option<Owned> {
        let c = callbacks()?;
        // SAFETY: as for `dictionary`.
        unsafe { Owned::new((self.CFSetCreate)(null_mut(), of.as_ptr(), of.len() as isize, c.0[2] as P)) }
    }
}
