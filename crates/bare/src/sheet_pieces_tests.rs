//! The rules of the pieces of a sheet are the rules of the sheet, also for a sheet that is cut or broken anywhere.

use crate::browser_computed::PlanPart;
use crate::sheet_pieces::cut;
use bare_css::parser::parse_stylesheet;
use std::rc::Rc;

fn sheet(text: &str) -> PlanPart {
    (bare_html::tree::parse("<p>").root(), None, Rc::new(text.to_string()))
}

fn texts(parts: &[PlanPart]) -> Vec<&str> {
    parts.iter().map(|p| p.2.as_str()).collect()
}

#[test]
fn one_new_rule_is_one_new_piece() {
    let (parts, sizes) = cut(&[sheet("a{b:c}d{e:f}")], &[1], vec![sheet("a{b:c}x{y:z}d{e:f}")]);
    assert_eq!((texts(&parts), &sizes[..]), (vec!["a{b:c}", "x{y:z}", "d{e:f}"], &[3][..]));
    let (parts, sizes) = cut(&parts, &sizes, vec![sheet("a{b:c}x{y:z}d{e:f}g{h:i}")]);
    assert_eq!((texts(&parts), &sizes[..]), (vec!["a{b:c}", "x{y:z}", "d{e:f}", "g{h:i}"], &[4][..]));
    let (parts, sizes) = cut(&parts, &sizes, vec![sheet("a{b:c}d{e:f}g{h:i}")]);
    assert_eq!((texts(&parts), &sizes[..]), (vec!["a{b:c}", "d{e:f}", "g{h:i}"], &[3][..]));
    // An open block takes what comes after it.
    assert_eq!(texts(&cut(&[sheet("a{b:c}d{e:f")], &[1], vec![sheet("a{b:c}d{e:f;x{y:z}")]).0), ["a{b:c}", "d{e:f;x{y:z}"]);
    assert_eq!(texts(&cut(&[sheet("a{b:c}")], &[1], vec![sheet("")]).0), [""]);
}

#[test]
fn random_edits_of_random_texts_keep_the_rules() {
    const BITS: [&str; 30] = ["a{b:c}", ".d{e:f;g:h}", "\n", " ", "}", "{", "/*", "*/", "\"", "'", ";", "@media screen{", "@media print{a{b:c}}", "@import 'x';", "@layer a;", "@layer b{c{d:e}}", "@font-face{f:g}", "<!--", "-->", "--", "\\", "(", ")", "url(", "[", "]", "@", "é{b:c}", "@keyframes k{to{a:b}}", "p"];
    let mut seed = std::env::var("PIECES_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x2545_f491_4f6c_dd1d_u64);
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    for _ in 0..std::env::var("PIECES_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(300) {
        // Mostly good rules, so that there is much to cut.
        let mut bit = |next: &mut dyn FnMut(usize) -> usize| BITS[if next(8) == 0 { next(BITS.len()) } else { next(3) }];
        let mut sheets: Vec<Vec<&str>> = (0..1 + next(3)).map(|_| (0..next(12)).map(|_| bit(&mut next)).collect()).collect();
        let whole = |sheets: &[Vec<&str>]| sheets.iter().map(|s| sheet(&s.concat())).collect::<Vec<_>>();
        let (mut parts, mut sizes) = (whole(&sheets), vec![1; sheets.len()]);
        for _ in 0..12 {
            for _ in 0..=next(2) {
                let i = next(sheets.len());
                let at = next(sheets[i].len() + 1);
                match next(8) {
                    0 => sheets.insert(i, vec![bit(&mut next)]),
                    1 if sheets.len() > 1 => drop(sheets.remove(i)),
                    2 | 3 if at < sheets[i].len() => drop(sheets[i].remove(at)),
                    _ => sheets[i].insert(at, bit(&mut next)),
                }
            }
            let new = whole(&sheets);
            (parts, sizes) = cut(&parts, &sizes, new.clone());
            assert_eq!(sizes.len(), new.len());
            let mut rest = &parts[..];
            for (n, s) in sizes.iter().zip(&new) {
                let pieces = texts(rest.split_off(..*n as usize).unwrap());
                assert_eq!(pieces.concat(), *s.2);
                assert_eq!(pieces.iter().flat_map(|p| parse_stylesheet(p)).collect::<Vec<_>>(), parse_stylesheet(&s.2), "{pieces:?}");
            }
            assert!(rest.is_empty());
        }
    }
}
