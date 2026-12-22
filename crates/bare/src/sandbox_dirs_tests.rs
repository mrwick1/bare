//! The write folders exist before the sandbox goes on: Landlock cannot open a rule for a missing folder.

use crate::sandbox::{Dirs, make_dirs};

#[test]
fn write_folders_are_made() {
    let root = std::env::temp_dir().join(format!("bare-sbx-dirs-{}", std::process::id()));
    let d = Dirs {
        home: None,
        runtime: None,
        data: Some(root.join("data")),
        cache: Some(root.join("cache")),
        profile: Some(root.join("data/profiles/default")),
        download: None,
        links: vec![],
    };
    make_dirs(&d);
    for p in [&d.data, &d.cache, &d.profile] {
        assert!(p.as_ref().unwrap().is_dir(), "{p:?} is missing");
    }
    std::fs::remove_dir_all(&root).unwrap();
}
