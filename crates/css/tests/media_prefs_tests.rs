//! The media features that a thread sets with `set_prefs`: scheme, reduced motion, pointer, hover and resolution. A rule set is
//! not shared between two values of them. Each test runs on its own thread, and the setting is per thread.
use bare_css::at_rules::{Prefs, media_matches, set_prefs};
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_css::rule_cache;
use bare_html::dom::Document;
use std::rc::Rc;

const VP: (f32, f32) = (390.0, 844.0);

fn yes(q: &str) -> bool {
    media_matches(q, VP)
}

#[test]
fn the_default_is_a_desktop_with_a_mouse() {
    assert!(yes("(prefers-color-scheme: light)"));
    assert!(yes("(prefers-reduced-motion: no-preference)"));
    assert!(!yes("(prefers-reduced-motion: reduce)"));
    assert!(yes("(hover: hover) and (pointer: fine)"));
    assert!(!yes("(pointer: coarse)") && !yes("(hover: none)"));
    assert!(yes("(resolution: 1dppx)") && !yes("(min-resolution: 2dppx)"));
}

#[test]
fn a_phone_has_a_coarse_pointer_no_hover_and_a_dense_screen() {
    set_prefs(Prefs { coarse: true, no_hover: true, dppx: 3.0, ..Prefs::DEFAULT });
    assert!(yes("(pointer: coarse)") && yes("(any-pointer: coarse)"));
    assert!(yes("(hover: none)") && yes("(any-hover: none)"));
    assert!(!yes("(pointer: fine)") && !yes("(hover: hover)") && !yes("(hover)"));
    assert!(yes("(min-resolution: 2dppx)") && yes("(resolution: 3dppx)") && yes("(min-resolution: 288dpi)"));
    assert!(!yes("(max-resolution: 2dppx)"));
}

#[test]
fn the_scheme_and_the_motion_preference_follow_the_setting() {
    set_prefs(Prefs { dark: Some(true), reduced_motion: true, ..Prefs::DEFAULT });
    assert!(yes("(prefers-color-scheme: dark)") && !yes("(prefers-color-scheme: light)"));
    assert!(yes("(prefers-reduced-motion: reduce)") && !yes("(prefers-reduced-motion: no-preference)"));
    set_prefs(Prefs { dark: Some(false), ..Prefs::DEFAULT });
    assert!(yes("(prefers-color-scheme: light)") && !yes("(prefers-color-scheme: dark)"));
    set_prefs(Prefs::DEFAULT);
    assert!(yes("(prefers-reduced-motion: no-preference)"));
}

#[test]
fn only_the_default_has_key_zero() {
    assert_eq!(Prefs::DEFAULT.key(), 0);
    let keys = [
        Prefs { dark: Some(true), ..Prefs::DEFAULT },
        Prefs { dark: Some(false), ..Prefs::DEFAULT },
        Prefs { reduced_motion: true, ..Prefs::DEFAULT },
        Prefs { coarse: true, ..Prefs::DEFAULT },
        Prefs { no_hover: true, ..Prefs::DEFAULT },
        Prefs { dppx: 2.0, ..Prefs::DEFAULT },
        Prefs { dppx: 3.0, ..Prefs::DEFAULT },
    ]
    .map(|p| p.key());
    for (i, a) in keys.iter().enumerate() {
        assert_ne!(*a, 0);
        assert!(keys[i + 1..].iter().all(|b| a != b));
    }
}

#[test]
fn a_rule_set_is_not_shared_between_two_values() {
    let parts: [rule_cache::Part<'_>; 1] = [(None, "@media (prefers-color-scheme: dark) { a { color: red } }")];
    let build = || {
        let mut doc = Document::new();
        let mut rules = RuleSet::new(VP);
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add_in_layer(&mut doc, parts[0].1, Origin::Author, None);
        Rc::new(rules)
    };
    let light = build();
    rule_cache::insert(VP, &parts, &light);
    assert!(rule_cache::lookup(VP, &parts).is_some_and(|r| Rc::ptr_eq(&r, &light)));
    set_prefs(Prefs { dark: Some(true), ..Prefs::DEFAULT });
    assert!(rule_cache::lookup(VP, &parts).is_none(), "a set built for light is not the set for dark");
    let dark = build();
    rule_cache::insert(VP, &parts, &dark);
    assert!(rule_cache::lookup(VP, &parts).is_some_and(|r| Rc::ptr_eq(&r, &dark)));
    set_prefs(Prefs::DEFAULT);
    assert!(rule_cache::lookup(VP, &parts).is_some_and(|r| Rc::ptr_eq(&r, &light)), "both sets stay in the cache");
}
