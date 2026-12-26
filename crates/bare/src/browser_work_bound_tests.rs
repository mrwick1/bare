//! The bound `computed-work` on a page of components: an element meets the rules of its own tree, not the rules of every tree.
use crate::browser::{Browser, BrowserLimits};
use crate::browser_computed::ComputedLimits;
use crate::eng_new::Peek;

/// 60 components. Each has 200 rules of its own and 20 elements: 1,200 elements and 12,000 rules are 14 M, but only 240,000 of them can meet.
fn page(max_work: u64) -> Browser {
    let mut b = Browser::new(bare_html::tree::parse("<body>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap();
    b.set_computed_limits(ComputedLimits { max_work, ..Default::default() });
    b.run_script(
        "for (var i = 0; i < 60; i++) {
            var h = document.body.appendChild(document.createElement('div')), css = '';
            for (var j = 0; j < 200; j++) css += '.c' + i + '_' + j + '{width:' + (i + 1) + 'px}';
            h.attachShadow({ mode: 'open' }).innerHTML = '<style>' + css + '</style>' + '<p class=c' + i + '_7></p>'.repeat(20);
        }",
    )
    .unwrap();
    b
}

const READ: &str = "document.body.children[4].shadowRoot.querySelector('p').offsetWidth";

#[test]
fn each_element_counts_the_rules_of_its_tree() {
    let mut b = page(3_000_000);
    let v = b.run_script(READ).expect("the read is under the bound");
    assert_eq!(b.it.display(v), "5");
}

#[test]
fn the_rules_of_a_tree_still_count() {
    let mut b = page(200_000);
    assert!(b.run_script(READ).is_err(), "1,200 elements x 200 rules of their own trees are over the bound");
}
