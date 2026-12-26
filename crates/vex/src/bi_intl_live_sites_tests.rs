//! The `Intl` answers that the polyfill checks of IMDb read. The expected values come from Chrome's engine.
use crate::script::run;

fn check(source: &str, expected: &str) {
    let mut vm = run(source).unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn a_unit_with_an_exponent_is_plural() {
    check(
        "var f = (n, notation, o) => new Intl.NumberFormat('en', { notation, ...o }).format(n), u = { style: 'unit', unit: 'bit', unitDisplay: 'long' }, c = { style: 'currency', currency: 'USD', currencyDisplay: 'name' };
         var r = [f(1e4, 'scientific', u), f(1, 'scientific', u), f(0.1, 'scientific', u), f(1000000, 'engineering', u), f(1000, 'compact', u), f(1, 'compact', u), f(10, 'scientific', c)].join('|');",
        "1E4 bits|1E0 bit|1E-1 bits|1E6 bits|1K bits|1 bit|1E1 US dollars",
    );
}

#[test]
fn canonical_locales_are_unique_and_canonical() {
    check(
        "var g = Intl.getCanonicalLocales, e; try { g('x_y') } catch (x) { e = x.name } var r = [g().length, g('EN-us'), g(['en-us', 'EN-US', 'de']), g.length, g('und-x-private'), e].join('|');",
        "0|en-US|en-US,de|1|und-x-private|RangeError",
    );
}
