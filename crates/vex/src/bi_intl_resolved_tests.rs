//! `resolvedOptions` of NumberFormat and RelativeTimeFormat. The expected text is the output of V8 (Node 26.15).
use crate::script::run;

fn check(source: &str, expected: &str) {
    let mut vm = run(source).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn number_format_matches_v8() {
    for (args, expected) in [
        (r#""en", {}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":3,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en-US", {"style":"currency","currency":"usd"}"#,
         r#"{"locale":"en-US","numberingSystem":"latn","style":"currency","currency":"USD","currencyDisplay":"symbol","currencySign":"standard","minimumIntegerDigits":1,"minimumFractionDigits":2,"maximumFractionDigits":2,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"style":"currency","currency":"EUR","currencyDisplay":"code","currencySign":"accounting"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"currency","currency":"EUR","currencyDisplay":"code","currencySign":"accounting","minimumIntegerDigits":1,"minimumFractionDigits":2,"maximumFractionDigits":2,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"style":"percent"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"percent","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":0,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"style":"unit","unit":"kilometer-per-hour","unitDisplay":"long"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"unit","unit":"kilometer-per-hour","unitDisplay":"long","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":3,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"style":"unit","unit":"byte","unitDisplay":"narrow"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"unit","unit":"byte","unitDisplay":"narrow","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":3,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"notation":"compact"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":0,"minimumSignificantDigits":1,"maximumSignificantDigits":2,"useGrouping":"min2","notation":"compact","compactDisplay":"short","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"morePrecision","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"notation":"compact","compactDisplay":"long","useGrouping":true}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":0,"minimumSignificantDigits":1,"maximumSignificantDigits":2,"useGrouping":"always","notation":"compact","compactDisplay":"long","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"morePrecision","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"notation":"scientific"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":3,"useGrouping":"auto","notation":"scientific","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"maximumSignificantDigits":3}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumSignificantDigits":1,"maximumSignificantDigits":3,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"maximumSignificantDigits":3,"maximumFractionDigits":1,"roundingPriority":"lessPrecision"}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumFractionDigits":0,"maximumFractionDigits":1,"minimumSignificantDigits":1,"maximumSignificantDigits":3,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"lessPrecision","trailingZeroDisplay":"auto"}"#),
        (r#""en", {"useGrouping":false,"signDisplay":"exceptZero","minimumIntegerDigits":3}"#,
         r#"{"locale":"en","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":3,"minimumFractionDigits":0,"maximumFractionDigits":3,"useGrouping":false,"notation":"standard","signDisplay":"exceptZero","roundingIncrement":1,"roundingMode":"halfExpand","roundingPriority":"auto","trailingZeroDisplay":"auto"}"#),
        (r#""de", {"minimumFractionDigits":2,"roundingMode":"floor","trailingZeroDisplay":"stripIfInteger"}"#,
         r#"{"locale":"de","numberingSystem":"latn","style":"decimal","minimumIntegerDigits":1,"minimumFractionDigits":2,"maximumFractionDigits":3,"useGrouping":"auto","notation":"standard","signDisplay":"auto","roundingIncrement":1,"roundingMode":"floor","roundingPriority":"auto","trailingZeroDisplay":"stripIfInteger"}"#),
    ] {
        check(&format!("var r = JSON.stringify(new Intl.NumberFormat({args}).resolvedOptions())"), expected);
    }
}

#[test]
fn relative_time_format_matches_v8() {
    check(
        r#"var r = JSON.stringify(new Intl.RelativeTimeFormat("en", {numeric: "auto", style: "short"}).resolvedOptions())"#,
        r#"{"locale":"en","style":"short","numeric":"auto","numberingSystem":"latn"}"#,
    );
}

#[test]
fn a_wrong_receiver_throws() {
    check(
        r#"
        var r = [Intl.NumberFormat, Intl.RelativeTimeFormat].map(F => {
            try { F.prototype.resolvedOptions.call({}); } catch (e) { return e instanceof TypeError; }
        }).join();
        "#,
        "true,true",
    );
}
