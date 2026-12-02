//! The `file:` document (`docs/internal/design-opaque-documents.md`, section 6, PR d1). It is off unless the user names a root folder
//! (`bare-mcp --file-root DIR`, or `BARE_FILE_ROOT`): the agent cannot turn it on. A file under the root opens as a document with an opaque
//! origin. The network layer never sees a `file:` URL: the document gets the base `http://file.invalid/<path>` (`bare_url::FILE_HOST`), which
//! `Client` refuses, and this module reads the file. Not run on Windows (the path rules are in `windows_path`, which a test runs on any system).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// The files that `read_in` opened, for the tests that show a file was never read.
#[cfg(test)]
pub(crate) static READ_LOG: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Why a `file:` page does not open when no root is set. It names the two settings.
pub const OFF: &str = "file: pages are off. Start bare-mcp with --file-root DIR, or set BARE_FILE_ROOT=DIR, to open the files under DIR";

/// Turn `file:` pages on for this process, for the files under `dir`. The first call wins.
pub fn set_root(dir: impl Into<PathBuf>) {
    let _ = ROOT.set(dir.into());
}

/// The root folder: `set_root`, else `BARE_FILE_ROOT`. `None`: `file:` pages are off.
fn root() -> Option<PathBuf> {
    ROOT.get().cloned().or_else(|| std::env::var_os("BARE_FILE_ROOT").filter(|v| !v.is_empty()).map(PathBuf::from))
}

/// Is `href` a `file:` URL (any case)?
pub(crate) fn is_file(href: &str) -> bool {
    href.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("file:"))
}

fn unhex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// `s` with its `%XX` decoded. `None` when a byte is a NUL or the result is not UTF-8.
fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], b.get(i + 1).copied().and_then(unhex), b.get(i + 2).copied().and_then(unhex)) {
            (b'%', Some(h), Some(l)) => {
                out.push(h * 16 + l);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    if out.contains(&0) { None } else { String::from_utf8(out).ok() }
}

/// The path of a `file:` URL, still percent-encoded and without the query and the fragment: `/a/b%20c.html`. A host other than the empty one and
/// `localhost` is refused: on Windows it names a share, and opening it makes the system send credentials to that server.
pub(crate) fn url_path(href: &str) -> Result<&str, String> {
    let rest = href.get(5..).ok_or("not a file: URL")?;
    let rest = rest.strip_prefix("//").ok_or("a file: URL needs the form file:///path")?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let at = rest.find('/').ok_or("a file: URL needs a path")?;
    let (host, path) = rest.split_at(at);
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return Err("a file: URL with a host is refused".into());
    }
    Ok(path)
}

/// The Windows path of the URL path `p` (`/C:/Users/x/a.html`, decoded): `C:\Users\x\a.html`. Refused: a path with no drive letter, a drive-relative
/// path, a `\\?\` prefix, a backslash, an alternate data stream (`a.html:x`) and a device name (`CON`, `NUL`, `COM1` and the others, with or without an
/// extension).
pub(crate) fn windows_path(p: &str) -> Result<String, String> {
    let p = p.strip_prefix('/').unwrap_or(p);
    let b = p.as_bytes();
    if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/') && !(b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':') {
        return Err("a file: path on Windows needs a drive letter and a slash (file:///C:/path)".into());
    }
    let rest = &p[2..];
    if rest.contains('\\') {
        return Err("a backslash in a file: path is refused".into());
    }
    for seg in rest.split('/').filter(|s| !s.is_empty()) {
        if seg.contains(':') {
            return Err("a colon in a file: path is refused (alternate data stream)".into());
        }
        let stem = seg.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let num = |pre: &str| stem.strip_prefix(pre).is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']));
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || num("COM") || num("LPT") {
            return Err("a device name in a file: path is refused".into());
        }
        if seg.ends_with(['.', ' ']) {
            return Err("a file: name that ends in a dot or a space is refused".into());
        }
    }
    Ok(format!("{}:{}", &p[..1], rest.replace('/', "\\")))
}

/// The local path of the `file:` URL `href` (a query or a fragment is ignored). Dot segments are removed and `..` stops at the root of the path, as a URL
/// parser does. Refused: a host, a decoded `/` or NUL, a `.` or `..` that was written as `%2e`.
pub(crate) fn path_of(href: &str) -> Result<PathBuf, String> {
    let raw = url_path(href)?;
    let mut segs: Vec<String> = Vec::new();
    for seg in raw[1..].split('/') {
        let d = decode(seg).ok_or("a NUL byte or invalid UTF-8 in a file: path is refused")?;
        if d.contains('/') {
            return Err("an encoded slash in a file: path is refused".into());
        }
        match (seg, d.as_str()) {
            (".", _) | ("", _) => {}
            ("..", _) => {
                segs.pop();
            }
            (_, "." | "..") => return Err("an encoded dot segment in a file: path is refused".into()),
            _ => segs.push(d),
        }
    }
    let path = format!("/{}", segs.join("/"));
    Ok(PathBuf::from(if cfg!(windows) { windows_path(&path)? } else { path }))
}

/// The media type of a file by its extension (the short table that browsers use), or `None`.
fn media_type(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "html" | "htm" | "xhtml" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" => "text/plain",
        "xml" => "text/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// The bytes and the media type of the file that `href` names, for a document. Only a regular file under the root, at most `max` bytes.
pub(crate) fn read(href: &str, max: usize) -> Result<(Vec<u8>, &'static str), String> {
    read_in(root(), href, max)
}

/// `read` with the root given (`None`: `file:` pages are off).
pub(crate) fn read_in(given: Option<PathBuf>, href: &str, max: usize) -> Result<(Vec<u8>, &'static str), String> {
    let given = given.ok_or(OFF)?;
    let root = given.canonicalize().map_err(|_| format!("the file root {} is not a folder that can be read", given.display()))?;
    let path = path_of(href)?;
    // The check on the text comes first, so a path outside the root tells nothing about the files there. The root counts under the name that the
    // user gave it and under its real name (a symlink in the path of the root).
    let outside = "the file is outside the file root";
    if !path.starts_with(&root) && !path.starts_with(&given) {
        return Err(outside.into());
    }
    let real = path.canonicalize().map_err(|_| "the file does not exist or cannot be read")?;
    if !real.starts_with(&root) {
        return Err(outside.into());
    }
    // A stat before the open: opening a FIFO waits for a writer. The handle is checked again, because the file may change between the two.
    let only = "only a regular file opens as a page (not a folder or a device)";
    if !std::fs::metadata(&real).is_ok_and(|m| m.is_file()) {
        return Err(only.into());
    }
    let ty = media_type(&real).ok_or_else(|| format!("a .{} file is not a type that Bare shows as a page", real.extension().and_then(|e| e.to_str()).unwrap_or("")))?;
    #[cfg(test)]
    READ_LOG.lock().unwrap().push(real.clone());
    let f = std::fs::File::open(&real).map_err(|_| "the file cannot be opened")?;
    if !f.metadata().map_err(|_| "the file cannot be read")?.is_file() {
        return Err(only.into());
    }
    let mut body = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut body).map_err(|_| "the file cannot be read")?;
    if body.len() > max {
        return Err("the file is too big".into());
    }
    Ok((body, ty))
}

/// The document of the `file:` URL `href`: a 200 reply at `href` (with its fragment).
pub(crate) fn document(href: &str, max: usize) -> Result<crate::browser_session::DocumentResponse, String> {
    let bare = href.split('#').next().unwrap_or("");
    let (body, ty) = read(bare, max)?;
    let mut r = crate::browser_session::blob_document(bare, &body, ty)?;
    r.url = href.to_string();
    Ok(r)
}

/// Is `target` a file for the `file:` document `doc`? Both have the synthetic file host: no other document reads a file.
pub(crate) fn is_sub(doc: &bare_url::Url, target: &bare_url::Url) -> bool {
    doc.host == bare_url::FILE_HOST && target.host == bare_url::FILE_HOST
}

/// The result for a script or a style sheet of a `file:` document, or `None` when `target` is not a file for `doc` (the caller then uses the
/// network). A module, an `import()` and a preload are refused: they need the CORS rules of a network origin that an opaque document has not.
pub(crate) fn subresource(doc: &bare_url::Url, target: &crate::resources::Target, lim: &crate::resources::Limits, retained: usize) -> Option<Result<crate::resources::Resource, crate::resources::LoadError>> {
    use crate::resources::{Expect, LoadError, Resource};
    if !is_sub(doc, &target.url) {
        return None;
    }
    let want = match target.expect {
        Expect::Script => "text/javascript",
        Expect::Style => "text/css",
        Expect::Module => return Some(Err(LoadError::File("a module script is not loaded from a file: page".into()))),
        Expect::Opaque => return Some(Err(LoadError::File("a preload is not loaded from a file: page".into()))),
    };
    let (bytes, ty) = match read(&format!("file://{}", target.url.path), lim.max_resource_bytes) {
        Ok(r) => r,
        Err(e) => return Some(Err(LoadError::File(e))),
    };
    if ty != want {
        return Some(Err(LoadError::Mime(Some(ty.into()))));
    }
    let text = crate::resources::decode(bytes, None);
    Some(if text.len() > lim.max_total_bytes.saturating_sub(retained) { Err(LoadError::TotalTooLarge) } else { Ok(Resource { url: bare_url::Url { scheme: target.url.scheme, host: target.url.host.clone(), port: target.url.port, path: target.url.path.clone() }, text }) })
}
