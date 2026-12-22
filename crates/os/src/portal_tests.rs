//! Tests of the file picker (`portal.rs`) against a fake session bus on a Unix socket.

use super::*;
use std::os::unix::net::UnixListener;

/// What the fake portal answers to `OpenFile`.
enum Answer {
    Files(Vec<&'static str>),
    Cancel,
    Fail,
}

/// Serve one client: the login, `Hello`, `AddMatch`, then `OpenFile`, answered with `answer`. Gives the `OpenFile` body.
fn fake_bus(name: &str, answer: Answer) -> (String, std::thread::JoinHandle<Msg>) {
    let path = std::env::temp_dir().join(format!("bare-portal-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).unwrap();
    let addr = format!("unix:path={},guid=0123", path.display());
    let t = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut line = Vec::new();
        let mut b = [0u8];
        while !line.ends_with(b"\r\n") {
            s.read_exact(&mut b).unwrap();
            line.push(b[0]);
        }
        assert!(line.starts_with(b"\0AUTH EXTERNAL "), "{line:?}");
        s.write_all(b"OK 0123456789abcdef\r\n").unwrap();
        let mut begin = [0u8; 7];
        s.read_exact(&mut begin).unwrap();
        assert_eq!(&begin, b"BEGIN\r\n");
        let mut serial = 100;
        let mut reply = |s: &mut UnixStream, to: &Msg, kind: u8, sig: &str, body: Vec<u8>| {
            serial += 1;
            let mut f = vec![(5, V::U(to.serial))];
            if kind == ERROR {
                f.push((4, V::S("org.freedesktop.DBus.Error.Failed")));
            }
            if !sig.is_empty() {
                f.push((8, V::G(sig)));
            }
            s.write_all(&message(kind, serial, &f, &body)).unwrap();
        };
        let mut handle = String::new();
        loop {
            let m = read_msg(&mut s).unwrap();
            assert_eq!(m.kind, CALL);
            match m.member.as_str() {
                "Hello" => {
                    let mut w = W::default();
                    w.str(":1.42");
                    reply(&mut s, &m, REPLY, "s", w.0);
                }
                "AddMatch" => {
                    let rule = R::new(&m.body).str().unwrap();
                    handle = rule.split("path='").nth(1).unwrap().trim_end_matches('\'').to_string();
                    assert!(handle.starts_with("/org/freedesktop/portal/desktop/request/1_42/bare"), "{handle}");
                    reply(&mut s, &m, REPLY, "", Vec::new());
                }
                "OpenFile" => {
                    if let Answer::Fail = answer {
                        reply(&mut s, &m, ERROR, "", Vec::new());
                        return m;
                    }
                    let mut w = W::default();
                    w.str(&handle);
                    reply(&mut s, &m, REPLY, "o", w.0);
                    // A signal of another request comes first and must be passed over.
                    let mut w = W::default();
                    w.u32(0);
                    w.array(8, |_| {});
                    let other = message(SIGNAL, 200, &[(1, V::O("/org/freedesktop/portal/desktop/request/1_42/other")), (2, V::S("org.freedesktop.portal.Request")), (3, V::S("Response")), (8, V::G("ua{sv}"))], &w.0);
                    s.write_all(&other).unwrap();
                    let mut w = W::default();
                    w.u32(if let Answer::Cancel = answer { 1 } else { 0 });
                    w.array(8, |w| {
                        w.entry("current_filter", "(sa(us))", |w| {
                            w.pad(8);
                            w.str("Text");
                            w.array(8, |w| {
                                w.pad(8);
                                w.u32(0);
                                w.str("*.txt");
                            });
                        });
                        if let Answer::Files(files) = &answer {
                            let files = files.clone();
                            w.entry("uris", "as", |w| w.array(4, |w| files.iter().for_each(|f| w.str(f))));
                        }
                    });
                    let sig = message(SIGNAL, 201, &[(1, V::O(&handle)), (2, V::S("org.freedesktop.portal.Request")), (3, V::S("Response")), (8, V::G("ua{sv}"))], &w.0);
                    s.write_all(&sig).unwrap();
                    return m;
                }
                other => panic!("unexpected call {other}"),
            }
        }
    });
    (addr, t)
}

#[test]
fn the_portal_gives_the_chosen_files() {
    let (addr, bus) = fake_bus("files", Answer::Files(vec!["file:///tmp/a%20b.txt", "file:///tmp/c.txt", "https://x.test/d"]));
    let pick = Pick { title: "Upload".into(), multiple: true, filters: vec![("Images".into(), vec![(1, "image/*".into()), (0, "*.png".into())])] };
    let files = open_files_at(&addr, &pick).unwrap();
    assert_eq!(files, vec![PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/c.txt")]);
    let call = bus.join().unwrap();
    assert_eq!(call.sig, "ssa{sv}");
    let mut r = R::new(&call.body);
    assert_eq!(r.str().as_deref(), Some(""));
    assert_eq!(r.str().as_deref(), Some("Upload"));
    // The options carry the token, `multiple` and the filters.
    let rest = String::from_utf8_lossy(&call.body);
    for part in ["handle_token", "multiple", "filters", "a(sa(us))", "Images", "image/*", "*.png"] {
        assert!(rest.contains(part), "{part} is not in the options");
    }
}

#[test]
fn a_cancel_gives_no_files() {
    let (addr, bus) = fake_bus("cancel", Answer::Cancel);
    assert_eq!(open_files_at(&addr, &Pick::default()).unwrap(), Vec::<PathBuf>::new());
    bus.join().unwrap();
}

#[test]
fn an_error_reply_is_an_error() {
    let (addr, bus) = fake_bus("fail", Answer::Fail);
    let e = open_files_at(&addr, &Pick::default()).unwrap_err();
    assert!(e.contains("OpenFile") && e.contains("Failed"), "{e}");
    bus.join().unwrap();
}

#[test]
fn a_bad_address_is_an_error() {
    assert!(open_files_at("tcp:host=x", &Pick::default()).is_err());
    assert!(open_files_at("unix:path=/nonexistent/bare-bus", &Pick::default()).is_err());
}

/// A real bus daemon, private to the test, with no portal on it: the login, `Hello` and `AddMatch` work, and the call
/// names the missing service. Skipped when `dbus-daemon` is not installed.
///
/// The configuration has no service directory. With `--session`, the daemon starts the real portal, which shows a dialog
/// on the desktop of the user.
#[test]
fn a_real_bus_without_a_portal_names_the_missing_service() {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let conf = std::env::temp_dir().join(format!("bare-portal-{}-bus.conf", std::process::id()));
    std::fs::write(&conf, "<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>\
        <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>").unwrap();
    let args = [format!("--config-file={}", conf.display()), "--nofork".into(), "--print-address".into()];
    let Ok(mut d) = Command::new("dbus-daemon").args(args).stdout(Stdio::piped()).spawn() else { return };
    let mut addr = String::new();
    std::io::BufReader::new(d.stdout.take().unwrap()).read_line(&mut addr).unwrap();
    let e = open_files_at(addr.trim(), &Pick::default());
    let _ = d.kill();
    let _ = std::fs::remove_file(&conf);
    let e = e.unwrap_err();
    assert!(e.contains("OpenFile") && e.contains("ServiceUnknown"), "{e}");
}
