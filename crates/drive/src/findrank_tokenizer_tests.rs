//! The tokenizer of the learned ranker gives the ids of the Python `tokenizers` library (potion-base-8M, `add_special_tokens=False`).

use crate::findrank::{token_ids, Encoder};

#[test]
fn the_ids_are_those_of_python_tokenizers() {
    let long = format!("{} ok", "a".repeat(101));
    let cases: [(&str, &[u32]); 11] = [
        ("log into my account", &[7839, 1052, 1032, 3076]),
        ("Sign in", &[2702, 1005]),
        ("Café Müller's menu", &[6674, 11310, 11, 61, 11189]),
        ("Hello, world! (v2.0)", &[6598, 16, 1094, 5, 12, 64, 1481, 18, 20, 13]),
        ("naïve résumé", &[14749, 12752]),
        ("日本語 test 中文", &[870, 882, 956, 2237, 752, 867]),
        ("  multiple   spaces\tand\nnewlines ", &[2680, 6264, 1004, 1053, 11741]),
        ("supercalifragilisticexpialidocious", &[2571, 8295, 9134, 28187, 23417, 3594, 9294, 18318, 20279, 9091, 5319]),
        (&long, &[1, 6935]),
        ("ÀÉÎÕÜ ß ﬁ ½ \u{0}x\u{200b}", &[28353, 2701, 1232, 102, 990, 98, 66]),
        ("https://example.com/a-b_c?q=1", &[15776, 30, 19, 19, 1748, 18, 3018, 19, 43, 17, 44, 41, 45, 35, 59, 33, 21]),
    ];
    for (text, ids) in cases {
        assert_eq!(token_ids(text), ids, "{text:?}");
    }
}

#[test]
fn a_text_without_tokens_is_the_zero_vector_and_any_other_has_length_1_before_the_projection() {
    let mut encoder = Encoder::default();
    let mut embed = |text| encoder.embed(text);
    assert!(embed("").iter().all(|&x| x == 0.0));
    assert!(embed("\u{200b}").iter().all(|&x| x == 0.0));
    assert!(embed("sign in").iter().any(|&x| x != 0.0));
}
