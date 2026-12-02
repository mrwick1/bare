// Tests of `Date.prototype.toLocale*String` with locales and options (`bi_date.rs`): they format through `Intl.DateTimeFormat`.
// The expected texts are what Node 22 prints.
use crate::bi_date::set_local_zone;
use crate::script::run;

fn ev(src: &str) -> String {
    match run(src) {
        Ok(mut vm) => vm.global_text("r"),
        Err(e) => panic!("{e}\n--- source:\n{src}"),
    }
}

#[test]
fn locale_and_options_are_used() {
    assert!(set_local_zone("America/New_York"));
    let src = r#"
        var d = new Date(Date.UTC(2026, 11, 1, 20, 0, 0));
        var r = [
            d.toLocaleDateString("en-CA", {timeZone: "Asia/Kolkata"}),
            d.toLocaleDateString("en-US", {timeZone: "UTC"}),
            d.toLocaleString("en-US", {timeZone: "Asia/Kolkata"}),
            d.toLocaleDateString("en-US", {month: "long", day: "numeric", timeZone: "UTC"}),
            d.toLocaleTimeString("en-US", {hour: "2-digit", minute: "2-digit", timeZone: "UTC"}),
            d.toLocaleDateString("en-US", {hour: "numeric", timeZone: "UTC"}),
            d.toLocaleString("en-US", {dateStyle: "medium", timeZone: "UTC"}),
            d.toLocaleDateString("en-CA"),
            new Date(NaN).toLocaleDateString("en-CA", {timeZone: "bogus"}),
        ];
        for (var f of [() => d.toLocaleDateString("en", {timeStyle: "short"}), () => d.toLocaleTimeString("en", {dateStyle: "short"})]) {
            try { f(); r.push("ok"); } catch (e) { r.push(e.name); }
        }
        r = r.join("|");
    "#;
    assert_eq!(ev(src), "2026-12-02|12/1/2026|12/2/2026, 1:30:00 AM|December 1|08:00 PM|12/1/2026, 8 PM|Dec 1, 2026|2026-12-01|Invalid Date|TypeError|TypeError");
}
