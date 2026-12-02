use crate::script::run;

fn check(source: &str, expected: &str) {
    let mut vm = run(source).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn number_to_locale_string_reads_locales_and_options() {
    check(
        r#"var r = [
            (10.4761).toLocaleString("en-IN", {maximumFractionDigits: 1}),
            (10.4761).toLocaleString("en-US", {maximumFractionDigits: 0}),
            (1234567.891).toLocaleString("en-IN"),
            (0.5).toLocaleString("en-US", {style: "percent"}),
            (1234.5).toLocaleString("en-US", {minimumFractionDigits: 2}),
            (1234.5).toLocaleString(undefined, {useGrouping: false}),
            (12).toLocaleString("en-US", {style: "currency", currency: "USD"}),
            (10.4761).toLocaleString(),
        ].join("|");"#,
        "10.5|10|12,34,567.891|50%|1,234.50|1234.5|$12.00|10.476",
    );
}

#[test]
fn number_to_locale_string_checks_its_options() {
    check(
        r#"var r = ''; try { (1).toLocaleString("en", {maximumFractionDigits: 101}); } catch (e) { r = e.name; }"#,
        "RangeError",
    );
}
