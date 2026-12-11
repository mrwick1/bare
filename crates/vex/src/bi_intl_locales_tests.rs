use crate::script::run;

/// The cases of `tools/fixtures/js/intl-locales-cases.txt` (made by `tools/js/intl_locales_cases.mjs` from Node's ICU): each
/// expression gives the same text in Vex.
#[test]
fn locales_match_node() {
    let cases = include_str!("../../../tools/fixtures/js/intl-locales-cases.txt");
    let mut failed = Vec::new();
    let mut count = 0;
    for line in cases.lines() {
        let (expr, want) = line.split_once('\t').expect("case: expression, tab, value");
        let source = format!("var v = {expr}; var r = typeof v === 'string' ? v : JSON.stringify(v);");
        let got = match run(&source) {
            Ok(mut vm) => vm.global_text("r"),
            Err(err) => format!("error: {err}"),
        };
        count += 1;
        if got != want {
            failed.push(format!("{expr}\n  want {want:?}\n  got  {got:?}"));
        }
    }
    assert!(failed.is_empty(), "{} of {count} cases differ:\n{}", failed.len(), failed.join("\n"));
}

fn check(source: &str, expected: &str) {
    let mut vm = run(source).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn english_only_constructors_fall_back_to_en_us() {
    check(
        r#"var r = [
            new Intl.RelativeTimeFormat("de").format(1, "day"),
            new Intl.ListFormat("fr").resolvedOptions().locale,
            new Intl.DisplayNames("ja", {type: "region"}).of("DE"),
            Intl.Collator.supportedLocalesOf(["sv", "en-GB"]).join(),
            Intl.RelativeTimeFormat.supportedLocalesOf(["de", "en-GB"]).join(),
            Intl.Segmenter.supportedLocalesOf(["de"]).join(),
        ].join("|");"#,
        "in 1 day|en-US|Germany|en-GB|en-GB|de",
    );
}

#[test]
fn features_without_locale_data_fall_back_to_en_us() {
    check(
        r#"var d = new Date(Date.UTC(2026, 11, 10, 18, 18, 38));
        var r = [
            new Intl.DateTimeFormat("de", {hour: "numeric", timeZoneName: "short", timeZone: "UTC"}).format(d),
            new Intl.DateTimeFormat("de", {hour: "numeric", timeZoneName: "short", timeZone: "UTC"}).resolvedOptions().locale,
            new Intl.NumberFormat("de", {style: "unit", unit: "kilometer"}).format(1234.5),
            new Intl.NumberFormat("fr", {notation: "compact"}).format(1234),
            new Intl.NumberFormat("ja", {style: "currency", currency: "EUR", currencyDisplay: "name"}).format(2),
        ].join("|");"#,
        "6 PM UTC|en-US|1,234.5 km|1.2K|2.00 euros",
    );
}
