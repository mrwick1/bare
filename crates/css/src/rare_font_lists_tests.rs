//! The font properties with a list: layout reads the text of the list from the style.

use crate::cascade::{Origin, RuleSet};
use crate::rare::font_list;
use crate::values::{Keyword, Property, Value};

#[test]
fn a_style_gives_the_text_of_a_font_list() {
    let mut doc = bare_html::tree::parse("<p id=x>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, "html{font-feature-settings:'ss01' 2,'tnum';font-variant-numeric:tabular-nums slashed-zero;font-variant-ligatures:none;font-variation-settings:'wght' 250.5}", Origin::Author);
    let styles = rules.compute(&doc);
    // The first element is `html`: the properties inherit from it.
    let html = doc.children(doc.root()).next().expect("html");
    let get = |q| styles.style(html).expect("a style").pictures().find(q).expect("a value");
    let text = |q| font_list(q, get(q)).map(|t| t.to_string());
    assert_eq!(text(Property::FontFeatureSettings).as_deref(), Some("\"ss01\" 2, \"tnum\""));
    assert_eq!(text(Property::FontVariantNumeric).as_deref(), Some("tabular-nums slashed-zero"));
    assert_eq!(text(Property::FontVariationSettings).as_deref(), Some("\"wght\" 250.5"));
    assert_eq!(get(Property::FontVariantLigatures), Value::Keyword(Keyword::None));
}
