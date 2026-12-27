//! `@font-feature-values` gives the names of `font-variant-alternates` their font features.
use crate::cascade::{Origin, RuleSet};
use crate::font_set::FontSet;

#[test]
fn a_name_of_a_letter_shape_gives_the_feature_of_its_family() {
    let mut doc = bare_html::tree::parse("<p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    let sheet = "@font-feature-values \"Inter\", Other Font { @styleset { disambiguation: 2; Two: 3 14; bad: x } @character-variant { one: 5 2 } @swash { s: 1 } }
        @media (min-width: 1px) { @font-feature-values Inter { @stylistic { alt: 4 } } }
        p { color: red }";
    rules.add(&mut doc, sheet, Origin::Author);
    let mut set = FontSet::new(rules.font_faces());
    set.name_shapes(rules.font_shapes());
    let of = |list, family| set.features_of(list, family);
    assert_eq!(of("styleset(disambiguation)", "inter"), [(*b"ss02", 1)]);
    assert_eq!(of("historical-forms styleset(two, disambiguation) stylistic(alt)", "Inter"), [(*b"hist", 1), (*b"ss03", 1), (*b"ss14", 1), (*b"ss02", 1), (*b"salt", 4)]);
    assert_eq!(of("character-variant(one) swash(s)", "Other Font"), [(*b"cv05", 2), (*b"swsh", 1), (*b"cswh", 1)]);
    assert_eq!(of("styleset(bad) stylistic(disambiguation)", "Inter"), []);
    assert_eq!(of("styleset(disambiguation)", "Arial"), []);
}
