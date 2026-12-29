//! The installed fonts: which file stands for a name or a letter. Linux asks `fontconfig`, macOS asks CoreText. Another system has no answer, and the
//! built-in faces draw all text.

use std::path::PathBuf;

#[cfg(not(target_os = "macos"))]
#[path = "fontconfig.rs"]
mod backend;
#[cfg(target_os = "macos")]
#[path = "coretext.rs"]
mod backend;

pub use backend::{by_name, find, for_char, generic, sources};

/// An installed face.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// The number of the face in a collection.
    pub index: u32,
    /// The weight as in CSS.
    pub weight: f32,
    pub italic: bool,
}

/// What a style asks for: the weight and the width (in percent) as in CSS, and italic.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    pub weight: f32,
    pub stretch: f32,
    pub italic: bool,
}

/// `v` between the points `from`, moved to the points `to`.
fn along(v: f32, from: impl Fn(usize) -> f32, to: impl Fn(usize) -> f32, n: usize) -> f32 {
    if v < from(0) {
        return to(0);
    }
    (0..n - 1).find(|&i| v < from(i + 1)).map_or(to(n - 1), |i| to(i) + (v - from(i)) * (to(i + 1) - to(i)) / (from(i + 1) - from(i)))
}
