//! `notation: 'compact'` in British and Indian English. The expected values come from Chrome 159.
use crate::script::run;

fn check(locale: &str, display: &str, expected: &str) {
    let source = format!(
        "var r = [0, 999, 999.5, 1050, 12345, 99999, 123456, 999999, 9999999, 12345678, 1e9, 9.99e9, 1e10, 1.234e11, 1e12, 1.2e17].map(n => new Intl.NumberFormat('{locale}', {{ notation: 'compact', compactDisplay: '{display}' }}).format(n)).join('/');"
    );
    let mut vm = run(&source).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(vm.global_text("r"), expected, "{locale} {display}");
}

#[test]
fn the_steps_of_each_locale() {
    check("en-GB", "short", "0/999/1k/1.1k/12k/100k/123k/1m/10m/12m/1bn/10bn/10bn/123bn/1tn/120,000tn");
    check("en-IN", "short", "0/999/1K/1.1K/12K/1L/1.2L/10L/1Cr/1.2Cr/100Cr/999Cr/1KCr/12KCr/1LCr/1,20,000LCr");
    check("en-IN", "long", "0/999/1 thousand/1.1 thousand/12 thousand/1 lakh/1.2 lakh/10 lakh/1 crore/1.2 crore/100 crore/999 crore/1000 crore/12,340 crore/1 lakh crore/1,20,000 lakh crore");
    check("en-US", "short", "0/999/1K/1.1K/12K/100K/123K/1M/10M/12M/1B/10B/10B/123B/1T/120,000T");
}
