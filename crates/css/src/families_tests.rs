//! `font-family` as a list of names. The expected text is what Chrome 159 gives for `style.fontFamily` and `getComputedStyle().fontFamily`
//! (headless, `--dump-dom`, 2026-12-26).
use crate::families;
use crate::values::{parse_declaration, Keyword, Property, Side, Value};

fn decl(name: &str, value: &str) -> Option<Value> {
    let mut out = Vec::new();
    if !parse_declaration(name, value, false, &mut Side::default(), &mut out) {
        assert!(out.is_empty());
        return None;
    }
    out.iter().find(|d| d.property == Property::FontFamily).map(|d| d.value)
}

fn text(value: &str) -> Option<String> {
    decl("font-family", value).map(|v| families::text(v).expect("a family value has text"))
}

#[test]
fn chrome_serialises_names() {
    for (input, want) in [
        ("Verdana, sans-serif", "Verdana, sans-serif"),
        ("\"Courier New\", Verdana", "\"Courier New\", Verdana"),
        ("COURIER NEW", "\"COURIER NEW\""),
        ("Courier New", "\"Courier New\""),
        ("'Times New Roman', serif", "\"Times New Roman\", serif"),
        ("Arial", "Arial"),
        ("arial", "arial"),
        ("\"Arial\"", "Arial"),
        ("a b   c", "\"a b c\""),
        ("\"a, b\", c", "\"a, b\", c"),
        ("a\\,b", "\"a,b\""),
        ("\\31 23", "\"123\""),
        ("\"x\\\"y\"", "\"x\\\"y\""),
        ("'it\\'s'", "\"it's\""),
        ("\"a\\\\b\"", "\"a\\\\b\""),
        ("Verdana , monospace", "Verdana, monospace"),
        ("\"sans-serif\"", "\"sans-serif\""),
        ("\"serif\", Arial", "\"serif\", Arial"),
        ("Arial, \"sans-serif\"", "Arial, \"sans-serif\""),
        ("system-ui", "system-ui"),
        ("ui-monospace, monospace", "ui-monospace, monospace"),
        ("-apple-system, BlinkMacSystemFont, Segoe UI", "-apple-system, BlinkMacSystemFont, \"Segoe UI\""),
        ("\"inherit\"", "\"inherit\""),
        ("\"\"", "\"\""),
        ("\"Hello\\00e9\"", "Helloé"),
        ("Éa", "Éa"),
        ("-a", "-a"),
        ("--a", "\"--a\""),
        ("a-b", "a-b"),
        ("\"1a\"", "\"1a\""),
        ("\"a b\"", "\"a b\""),
        ("a\\ b", "\"a b\""),
        ("\"a\\a b\"", "\"a\\a b\""),
        ("\"tab\there\"", "\"tab\\9 here\""),
        ("\"Arial Black\"", "\"Arial Black\""),
        ("math", "math"),
        ("emoji", "emoji"),
        ("fangsong", "fangsong"),
        ("cursive, fantasy", "cursive, fantasy"),
        ("MONOSPACE", "monospace"),
        ("Serif", "serif"),
        ("SANS-SERIF, Arial", "sans-serif, Arial"),
        ("Ünï, \"日本語\"", "Ünï, 日本語"),
        ("ui-serif", "ui-serif"),
        ("\"a\\\"b c\"", "\"a\\\"b c\""),
        ("a \\62 c", "\"a bc\""),
    ] {
        assert_eq!(text(input).as_deref(), Some(want), "{input}");
    }
}

#[test]
fn chrome_drops_a_bad_list() {
    for input in ["'it''s'", "Arial, inherit", "12px", "a 1", "default, Arial", "a,,b", "a,", ",a", "Arial 12px", "a \"b\"", "\"a\" b", "a(b)", "", "a, b)"] {
        assert_eq!(decl("font-family", input), None, "{input}");
    }
}

#[test]
fn a_lone_generic_keeps_the_keyword() {
    assert_eq!(decl("font-family", "monospace"), Some(Value::Keyword(Keyword::Monospace)));
    assert_eq!(decl("font-family", "SERIF"), Some(Value::Keyword(Keyword::Serif)));
    assert_eq!(decl("font-family", "sans-serif"), Some(Value::Keyword(Keyword::SansSerif)));
    assert!(matches!(decl("font-family", "system-ui"), Some(Value::Number(_))));
    assert!(matches!(decl("font-family", "\"monospace\""), Some(Value::Number(_))));
}

#[test]
fn equal_lists_share_one_number() {
    assert_eq!(decl("font-family", "Foo, 'Bar Baz'"), decl("font-family", "\"Foo\" ,\"Bar Baz\""));
    assert_ne!(decl("font-family", "Foo"), decl("font-family", "foo"), "the case of a name is kept");
}

#[test]
fn the_face_of_the_first_entry_is_kept() {
    let face = |v: &str| families::generic(decl("font-family", v).unwrap());
    assert_eq!(face("Verdana, monospace"), Keyword::SansSerif);
    assert_eq!(face("\"Courier New\", Verdana"), Keyword::Monospace);
    assert_eq!(face("Georgia, sans-serif"), Keyword::Serif);
    assert_eq!(face("\"Unknown\", monospace"), Keyword::SansSerif);
    assert_eq!(face("monospace"), Keyword::Monospace);
}

#[test]
fn the_font_shorthand_gives_the_list() {
    let font = |v: &str| decl("font", v).and_then(families::text);
    assert_eq!(font("italic bold 12px/2 Verdana, serif").as_deref(), Some("Verdana, serif"));
    assert_eq!(font("12px 'A B', c").as_deref(), Some("\"A B\", c"));
    assert_eq!(font("12px a b").as_deref(), Some("\"a b\""));
    assert_eq!(font("12px system-ui").as_deref(), Some("system-ui"));
    assert_eq!(font("12px Arial, inherit"), None);
}
