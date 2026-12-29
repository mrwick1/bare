//! `diff` and `quoted` give what the old forms gave, which looked at all rows for each row and at all lines for each text.

use super::*;

fn old_diff(rows: &[Row]) -> Vec<usize> {
    let mut keep = vec![false; rows.len()];
    for i in (0..rows.len()).filter(|&i| rows[i].changed) {
        keep[i] = true;
        let mut d = rows[i].depth;
        for j in (0..i).rev() {
            if d == 0 {
                break;
            }
            if rows[j].depth < d {
                keep[j] = true;
                d = rows[j].depth;
            }
        }
    }
    (0..rows.len()).filter(|&i| keep[i]).collect()
}

fn next(seed: &mut u64, n: usize) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as usize % n
}

fn row(depth: usize, changed: bool) -> Row {
    Row { depth, text: String::new(), changed, node: None }
}

#[test]
fn a_diff_keeps_the_changed_rows_and_the_rows_that_hold_them() {
    let mut seed = 3;
    for _ in 0..3000 {
        let (n, deep, often) = (next(&mut seed, 40), next(&mut seed, 6) + 1, next(&mut seed, 9) + 1);
        // The first row is not always the one of the lowest depth.
        let rows: Vec<Row> = (0..n).map(|_| row(next(&mut seed, deep), next(&mut seed, often) == 0)).collect();
        assert_eq!(diff(&rows).0, old_diff(&rows), "{:?}", rows.iter().map(|r| (r.depth, r.changed)).collect::<Vec<_>>());
    }
}

#[test]
fn a_diff_of_many_changed_rows_in_one_parent_ends() {
    let rows: Vec<Row> = (0..300_000).map(|i| row(usize::from(i > 0), i > 0)).collect();
    assert_eq!(diff(&rows).0.len(), rows.len());
}

#[test]
fn a_text_is_quoted_in_a_line_when_the_line_holds_its_debug_form() {
    let parts = ["a", "b", " ", "\"", "\\", "\\\"", ", ", " = ", ") ", "\u{e9}", "\n", "\u{200b}", "'"];
    let mut seed = 5;
    let mut some = 0;
    for _ in 0..20_000 {
        let mut text = |n: usize| (0..next(&mut seed, n)).map(|_| parts[next(&mut seed, parts.len())]).collect::<String>();
        let (a, b, bare, t) = (text(6), text(6), text(6), text(4));
        let lines = [format!("[e1] link {a:?} = {b:?} (href=/x, context={t:?}"), format!("row: 1 | {bare} | {a:?} (options: {b:?} | {bare:?})"), bare.clone()];
        for t in [&t, &a, &b, &bare] {
            for lines in [&lines[..], &lines[1..], &lines[2..]] {
                let debug = format!("{t:?}");
                let held = lines.iter().any(|l| l.contains(&debug));
                some += usize::from(held);
                assert_eq!(quoted(lines).contains(&debug[1..debug.len() - 1]), held, "{debug} in {lines:?}");
            }
        }
    }
    assert!(some > 1000, "{some}");
}
