//! The file picker of the desktop: `org.freedesktop.portal.FileChooser.OpenFile` on the D-Bus session bus
//! (`docs/internal/design-profile-daily.md`, part 4). The portal shows the dialog of the desktop in its own process.
//!
//! The D-Bus client here does only what the call needs: connect, `AUTH EXTERNAL`, `Hello`, `AddMatch`, one method call,
//! and the `Response` signal. Little-endian messages only.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// What the page asks for: the title of the dialog, more than one file, and filters (a name, and patterns: `0` a glob such
/// as `*.png`, `1` a MIME type such as `image/*`).
#[derive(Debug, Clone, Default)]
pub struct Pick {
    pub title: String,
    pub multiple: bool,
    pub filters: Vec<(String, Vec<(u32, String)>)>,
}

/// Ask the desktop for files. The call blocks until the user closes the dialog. A cancel gives no files.
pub fn open_files(pick: &Pick) -> Result<Vec<PathBuf>, String> {
    let addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").map_err(|_| "no D-Bus session bus".to_string())?;
    open_files_at(&addr, pick)
}

/// `open_files` on the bus at `addr` (a D-Bus address such as `unix:path=/run/user/1000/bus`).
pub fn open_files_at(addr: &str, pick: &Pick) -> Result<Vec<PathBuf>, String> {
    let mut c = Conn::connect(addr)?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let token = format!("bare{}_{nanos}", std::process::id());
    let sender = c.name.trim_start_matches(':').replace('.', "_");
    let handle = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = format!("type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{handle}'");
    let mut w = W::default();
    w.str(&rule);
    c.call(("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "AddMatch"), "s", w.0)?;
    let mut w = W::default();
    w.str("");
    w.str(&pick.title);
    w.array(8, |w| {
        w.entry("handle_token", "s", |w| w.str(&token));
        w.entry("multiple", "b", |w| w.u32(pick.multiple as u32));
        if !pick.filters.is_empty() {
            w.entry("filters", "a(sa(us))", |w| {
                w.array(8, |w| {
                    for (name, patterns) in &pick.filters {
                        w.pad(8);
                        w.str(name);
                        w.array(8, |w| {
                            for (kind, p) in patterns {
                                w.pad(8);
                                w.u32(*kind);
                                w.str(p);
                            }
                        });
                    }
                })
            });
        }
    });
    let reply = c.call(("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser", "OpenFile"), "ssa{sv}", w.0)?;
    // An old portal names its own request object.
    let given = R::new(&reply.body).str().unwrap_or_default();
    loop {
        let m = c.read()?;
        if m.kind == SIGNAL && m.member == "Response" && (m.path == handle || m.path == given) {
            return response(&m.body);
        }
    }
}

/// The body of `Response` (`ua{sv}`): the code, then the `uris` of the result.
fn response(body: &[u8]) -> Result<Vec<PathBuf>, String> {
    let bad = || "the portal sent a damaged answer".to_string();
    let mut r = R::new(body);
    match r.u32().ok_or_else(bad)? {
        0 => {}
        1 => return Ok(Vec::new()),
        _ => return Err("the file dialog failed".into()),
    }
    let len = r.u32().ok_or_else(bad)? as usize;
    r.align(8);
    let end = r.at + len;
    let mut out = Vec::new();
    while r.at < end {
        r.align(8);
        let key = r.str().ok_or_else(bad)?;
        let sig = r.sig().ok_or_else(bad)?;
        if key == "uris" && sig == "as" {
            let n = r.u32().ok_or_else(bad)? as usize;
            let stop = r.at + n;
            while r.at < stop {
                out.extend(file_path(&r.str().ok_or_else(bad)?));
            }
        } else {
            r.skip(sig.as_bytes(), &mut 0).ok_or_else(bad)?;
        }
    }
    Ok(out)
}

/// The path of a `file://` URI, with `%XX` decoded. Other schemes give `None`.
fn file_path(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.strip_prefix("file://")?.as_bytes();
    let mut out = Vec::with_capacity(rest.len());
    let mut i = 0;
    while i < rest.len() {
        let hex = rest.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match (rest[i], hex) {
            (b'%', Some(b)) => (out.push(b), i += 3).1,
            (b, _) => (out.push(b), i += 1).1,
        };
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

pub(crate) const CALL: u8 = 1;
pub(crate) const REPLY: u8 = 2;
pub(crate) const ERROR: u8 = 3;
pub(crate) const SIGNAL: u8 = 4;

/// A message read from the bus: the fields that the client uses.
#[derive(Debug, Default)]
pub(crate) struct Msg {
    pub kind: u8,
    pub serial: u32,
    pub reply_to: u32,
    pub path: String,
    pub member: String,
    pub error: String,
    pub sig: String,
    pub body: Vec<u8>,
}

/// A value of a header field.
pub(crate) enum V<'a> {
    S(&'a str),
    O(&'a str),
    G(&'a str),
    U(u32),
}

/// One message: kind, serial, the header fields (code and value), and the body.
pub(crate) fn message(kind: u8, serial: u32, fields: &[(u8, V)], body: &[u8]) -> Vec<u8> {
    let mut w = W::default();
    w.0.extend([b'l', kind, 0, 1]);
    w.u32(body.len() as u32);
    w.u32(serial);
    w.array(8, |w| {
        for (code, v) in fields {
            w.pad(8);
            w.0.push(*code);
            match v {
                V::S(s) => (w.sig("s"), w.str(s)).1,
                V::O(s) => (w.sig("o"), w.str(s)).1,
                V::G(s) => (w.sig("g"), w.sig(s)).1,
                V::U(u) => (w.sig("u"), w.u32(*u)).1,
            }
        }
    });
    w.pad(8);
    w.0.extend(body);
    w.0
}

/// Read one message from `s`.
pub(crate) fn read_msg(s: &mut impl Read) -> Result<Msg, String> {
    let io = |e: std::io::Error| format!("D-Bus: {e}");
    let mut head = vec![0; 16];
    s.read_exact(&mut head).map_err(io)?;
    if head[0] != b'l' {
        return Err("D-Bus: a big-endian message".into());
    }
    let word = |h: &[u8], i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap()) as usize;
    let (body_len, fields_len, serial) = (word(&head, 4), word(&head, 12), word(&head, 8) as u32);
    let rest = (16 + fields_len).next_multiple_of(8) - 16 + body_len;
    head.resize(16 + rest, 0);
    s.read_exact(&mut head[16..]).map_err(io)?;
    let mut m = Msg { kind: head[1], serial, ..Msg::default() };
    let mut r = R { b: &head, at: 16 };
    let bad = || "D-Bus: a damaged header".to_string();
    while r.at < 16 + fields_len {
        r.align(8);
        let code = r.u8().ok_or_else(bad)?;
        let sig = r.sig().ok_or_else(bad)?;
        match (code, sig.as_str()) {
            (1, "o") => m.path = r.str().ok_or_else(bad)?,
            (3, "s") => m.member = r.str().ok_or_else(bad)?,
            (4, "s") => m.error = r.str().ok_or_else(bad)?,
            (5, "u") => m.reply_to = r.u32().ok_or_else(bad)?,
            (8, "g") => m.sig = r.sig().ok_or_else(bad)?,
            _ => r.skip(sig.as_bytes(), &mut 0).ok_or_else(bad)?,
        }
    }
    m.body = head[16 + rest - body_len..].to_vec();
    Ok(m)
}

/// A connection to a bus, after `Hello`.
struct Conn {
    s: UnixStream,
    serial: u32,
    name: String,
}

impl Conn {
    fn connect(addr: &str) -> Result<Conn, String> {
        let io = |e: std::io::Error| format!("D-Bus: {e}");
        let unix = addr.split(';').find_map(|a| a.strip_prefix("unix:")).ok_or("D-Bus: no unix address")?;
        let mut s = None;
        for kv in unix.split(',') {
            if let Some(p) = kv.strip_prefix("path=") {
                s = Some(UnixStream::connect(p).map_err(io)?);
            } else if let Some(name) = kv.strip_prefix("abstract=") {
                use std::os::linux::net::SocketAddrExt;
                let a = std::os::unix::net::SocketAddr::from_abstract_name(name).map_err(io)?;
                s = Some(UnixStream::connect_addr(&a).map_err(io)?);
            }
        }
        let mut s = s.ok_or("D-Bus: no socket in the address")?;
        use std::os::unix::fs::MetadataExt;
        let uid = std::fs::metadata("/proc/self").map_err(io)?.uid().to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        s.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).map_err(io)?;
        let mut line = Vec::new();
        let mut b = [0u8];
        while !line.ends_with(b"\r\n") {
            s.read_exact(&mut b).map_err(io)?;
            line.push(b[0]);
        }
        if !line.starts_with(b"OK ") {
            return Err("D-Bus: the bus refused the login".into());
        }
        s.write_all(b"BEGIN\r\n").map_err(io)?;
        let mut c = Conn { s, serial: 0, name: String::new() };
        let reply = c.call(("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello"), "", Vec::new())?;
        c.name = R::new(&reply.body).str().ok_or("D-Bus: no name from Hello")?;
        Ok(c)
    }

    /// Call `(destination, path, interface, member)` and wait for its reply. Signals that come first are dropped.
    fn call(&mut self, (dest, path, iface, member): (&str, &str, &str, &str), sig: &str, body: Vec<u8>) -> Result<Msg, String> {
        self.serial += 1;
        let mut fields = vec![(1, V::O(path)), (2, V::S(iface)), (3, V::S(member)), (6, V::S(dest))];
        if !sig.is_empty() {
            fields.push((8, V::G(sig)));
        }
        self.s.write_all(&message(CALL, self.serial, &fields, &body)).map_err(|e| format!("D-Bus: {e}"))?;
        loop {
            let m = self.read()?;
            match m.kind {
                REPLY if m.reply_to == self.serial => return Ok(m),
                ERROR if m.reply_to == self.serial => return Err(format!("D-Bus: {member}: {}", m.error)),
                _ => {}
            }
        }
    }

    fn read(&mut self) -> Result<Msg, String> {
        read_msg(&mut self.s)
    }
}

/// A writer of D-Bus values. Offsets count from the start of the buffer, which starts at an 8-byte boundary of the message.
#[derive(Default)]
pub(crate) struct W(pub Vec<u8>);

impl W {
    pub fn pad(&mut self, n: usize) {
        self.0.resize(self.0.len().next_multiple_of(n), 0);
    }
    pub fn u32(&mut self, v: u32) {
        self.pad(4);
        self.0.extend(v.to_le_bytes());
    }
    pub fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }
    pub fn sig(&mut self, s: &str) {
        self.0.push(s.len() as u8);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }
    /// An array whose items align to `align`: the length, then what `f` writes.
    pub fn array(&mut self, align: usize, f: impl FnOnce(&mut W)) {
        self.u32(0);
        let at = self.0.len() - 4;
        self.pad(align);
        let start = self.0.len();
        f(self);
        let len = (self.0.len() - start) as u32;
        self.0[at..at + 4].copy_from_slice(&len.to_le_bytes());
    }
    /// One `{sv}` entry of an `a{sv}`.
    pub fn entry(&mut self, key: &str, sig: &str, f: impl FnOnce(&mut W)) {
        self.pad(8);
        self.str(key);
        self.sig(sig);
        f(self);
    }
}

/// A reader of D-Bus values.
pub(crate) struct R<'a> {
    b: &'a [u8],
    pub at: usize,
}

impl<'a> R<'a> {
    pub fn new(b: &'a [u8]) -> R<'a> {
        R { b, at: 0 }
    }
    pub fn align(&mut self, n: usize) {
        self.at = self.at.next_multiple_of(n);
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.align(4);
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        let s = String::from_utf8(self.take(n + 1)?[..n].to_vec()).ok();
        s
    }
    pub fn sig(&mut self) -> Option<String> {
        let n = self.u8()? as usize;
        String::from_utf8(self.take(n + 1)?[..n].to_vec()).ok()
    }
    /// Skip one value of the complete type at `sig[*i]`, and move `*i` past that type.
    pub fn skip(&mut self, sig: &[u8], i: &mut usize) -> Option<()> {
        let c = *sig.get(*i)?;
        *i += 1;
        match c {
            b'y' => drop(self.take(1)?),
            b'n' | b'q' => (self.align(2), self.take(2)).1.map(drop)?,
            b'b' | b'i' | b'u' | b'h' => drop(self.u32()?),
            b'x' | b't' | b'd' => (self.align(8), self.take(8)).1.map(drop)?,
            b's' | b'o' => drop(self.str()?),
            b'g' => drop(self.sig()?),
            b'v' => {
                let inner = self.sig()?;
                self.skip(inner.as_bytes(), &mut 0)?;
            }
            b'a' => {
                let n = self.u32()? as usize;
                self.align(match sig.get(*i)? {
                    b'y' | b'g' | b'v' => 1,
                    b'n' | b'q' => 2,
                    b'x' | b't' | b'd' | b'(' | b'{' => 8,
                    _ => 4,
                });
                self.take(n)?;
                // Move past the item type without reading a value.
                let mut j = *i;
                R::new(&[]).end_of(sig, &mut j)?;
                *i = j;
            }
            b'(' | b'{' => {
                self.align(8);
                while *sig.get(*i)? != b')' && sig[*i] != b'}' {
                    self.skip(sig, i)?;
                }
                *i += 1;
            }
            _ => return None,
        }
        Some(())
    }
    /// Move `*i` past the complete type at `sig[*i]`.
    fn end_of(&self, sig: &[u8], i: &mut usize) -> Option<()> {
        let c = *sig.get(*i)?;
        *i += 1;
        match c {
            b'a' => self.end_of(sig, i),
            b'(' | b'{' => {
                while *sig.get(*i)? != b')' && sig[*i] != b'}' {
                    self.end_of(sig, i)?;
                }
                *i += 1;
                Some(())
            }
            _ => Some(()),
        }
    }
}

#[cfg(test)]
#[path = "portal_tests.rs"]
mod tests;
