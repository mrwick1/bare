//! The items of an origin are found by a key with no walk of the others, and they keep the order of their insertion.

use crate::browser_navigation_storage::WebStorage;

const A: &str = "https://a.test";

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A page may keep more than 1,024 items: a browser limits the size of a store only.
#[test]
fn a_store_holds_many_items() {
    let s = WebStorage::default();
    for i in 0..50_000 {
        s.set_item(true, A, &format!("k{i}"), "v").unwrap();
    }
    assert_eq!(s.item_count(true, A), 50_000);
    assert_eq!(s.get_item(true, A, "k49999").as_deref(), Some("v"));
    let saved = WebStorage::default();
    saved.import(&s.export()).unwrap();
    assert_eq!(saved.item_count(true, A), 50_000);
    // A page that empties its store item by item.
    while let Some(k) = s.key_at(true, A, 0) {
        s.remove(true, A, &k);
    }
    assert_eq!((s.item_count(true, A), s.total_units(true)), (0, 0));
}

/// Random writes and removals against a plain list.
#[test]
fn the_items_are_those_of_a_plain_list() {
    let (s, mut list, mut x) = (WebStorage::default(), Vec::<(String, String)>::new(), 7u64);
    let mut next = |n: u64| {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) % n
    };
    for step in 0..20_000 {
        // The store grows and shrinks in turn.
        let (key, grow) = (format!("k{}", next(60)), step / 200 % 2 == 0);
        if next(10) < if grow { 7 } else { 3 } {
            let value = "v".repeat(next(5) as usize);
            s.set_item(false, A, &key, &value).unwrap();
            match list.iter_mut().find(|i| i.0 == key) {
                Some(i) => i.1 = value,
                None => list.push((key.clone(), value)),
            }
        } else {
            s.remove(false, A, &units(&key));
            list.retain(|i| i.0 != key);
        }
        let of = |k: &str| list.iter().find(|i| i.0 == k).map(|i| i.1.clone());
        assert_eq!(s.get_item(false, A, &key), of(&key), "step {step}");
        let keys: Vec<_> = s.keys(false, A).iter().map(|k| String::from_utf16_lossy(k)).collect();
        assert!(keys.iter().eq(list.iter().map(|i| &i.0)), "step {step}");
        let i = next(60) as usize;
        assert_eq!(s.key_at(false, A, i).map(|k| String::from_utf16_lossy(&k)), list.get(i).map(|i| i.0.clone()), "step {step}");
        assert_eq!(s.total_units(false), list.iter().map(|i| i.0.len() + i.1.len()).sum::<usize>(), "step {step}");
    }
    assert_eq!(s.export().local.first().map(|o| o.1.clone()).unwrap_or_default(), list);
}
