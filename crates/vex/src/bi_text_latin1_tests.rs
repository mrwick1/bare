use bare_js_api::task;

fn check(src: &str, want: &str) {
    let mut r = crate::script::load("").unwrap().realm;
    task(&mut r, |s| {
        match s.run_script(src) {
            Ok(v) => assert_eq!(s.as_str(v).unwrap().to_string_lossy(), want),
            Err(bare_js_api::Error::Throw(e)) => {
                let v = s.engine().a_at(e);
                panic!("{}", s.engine().error_text(v));
            }
            Err(e) => panic!("{e:?}"),
        }
    }).unwrap();
}

#[test]
fn latin1_labels_decode_as_windows_1252() {
    check(r#"
        let u8 = (...b) => new Uint8Array(b);
        let names = ["latin1", " ISO-8859-1 ", "ascii", "us-ascii", "cp1252", "windows-1252", "l1"].map(l => new TextDecoder(l).encoding);
        let d = new TextDecoder("latin1", {fatal: true});
        [names.join(), d.decode(u8(0x80, 0xe9, 0x41, 0x81, 0xff)), d.decode(u8(0xef, 0xbb, 0xbf), {stream: true}).length,
         d.decode(), new TextDecoder("utf-8").encoding].join("|")
    "#, "windows-1252,windows-1252,windows-1252,windows-1252,windows-1252,windows-1252,windows-1252|€éA\u{81}ÿ|3||utf-8");
}
