//! `Document::find_atom` keeps the last answers, also "the table does not have it". They stay right when the name comes later.

use super::*;
use std::collections::HashSet;

#[test]
fn a_name_that_was_not_there_is_found_after_it_came() {
    let mut doc = Document::new();
    for name in ["zq", "zq-name", "zq-long-name", ""] {
        assert_eq!((doc.find_atom(name), doc.find_atom(name)), (None, None), "{name}");
        let atom = doc.intern(name);
        assert_eq!((doc.find_atom(name), doc.intern(name)), (Some(atom), atom), "{name}");
        // The table has it now, but another document does not use it.
        assert_eq!(Document::new().find_atom(name), None, "{name}");
    }
}

/// 6,000 names of 0 to 11 bytes for 512 slots: each slot changes its name many times.
#[test]
fn the_answers_are_those_of_a_set() {
    let (mut docs, mut have) = ([Document::new(), Document::new()], [HashSet::new(), HashSet::new()]);
    let mut x = 9u64;
    let mut next = |n: u64| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) % n
    };
    for step in 0..200_000 {
        let (n, d) = (next(6_000), next(2) as usize);
        let name = &format!("{n:x}{}", "-pq\u{e9}xyz".chars().take((n % 7) as usize).collect::<String>());
        if next(8) == 0 {
            let atom = docs[d].intern(name);
            assert_eq!(docs[d].atom_str(atom), name, "step {step}");
            have[d].insert(name.clone());
        }
        let found = docs[d].find_atom(name);
        assert_eq!(found.map(|a| docs[d].atom_str(a)), have[d].get(name).map(|n| n.as_str()), "step {step}");
    }
}
