//! The features and the probability of the Rust ranker equal those of the Python ranker lab (`tools/bench/ranking/ranker_lab.py`) on
//! 5 recorded finds. The fixture is the first 5 lines of the lab's export.

use crate::findrank::{features, probabilities, Input};
use serde_json::Value;

const TOLERANCE: f64 = 1e-4;

fn inputs(case: &Value) -> Vec<Input<'_>> {
    case["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| Input {
            role: c["role"].as_str().unwrap(),
            name: c["name"].as_str().unwrap(),
            context: c["context"].as_str().unwrap(),
            place: c["place"].as_str().unwrap(),
            flags: Box::leak(c["flags"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect::<Vec<_>>().into_boxed_slice()),
            rect: std::array::from_fn(|i| c["rect"][i].as_f64().unwrap() as f32),
            bare: std::array::from_fn(|i| c["features"][i].as_f64().unwrap()),
        })
        .collect()
}

#[test]
fn every_feature_and_probability_equals_the_python_value() {
    let mut count = 0;
    for line in include_str!("../tests/data/findrank_fixture.jsonl").lines() {
        let case: Value = serde_json::from_str(line).unwrap();
        let query = case["query"].as_str().unwrap();
        let cands = inputs(&case);
        let (rows, chances) = (features(query, &cands), probabilities(query, &cands));
        assert_eq!(rows.len(), case["features"].as_array().unwrap().len());
        for (i, row) in rows.iter().enumerate() {
            let want = case["features"][i].as_array().unwrap();
            assert_eq!(want.len(), row.len());
            for (j, x) in row.iter().enumerate() {
                let w = want[j].as_f64().unwrap();
                assert!((x - w).abs() < TOLERANCE, "{query:?} candidate {i} feature {j}: rust {x}, python {w}");
            }
            let w = case["probability"][i].as_f64().unwrap();
            assert!((chances[i] - w).abs() < TOLERANCE, "{query:?} candidate {i} probability: rust {}, python {w}", chances[i]);
            count += 1;
        }
    }
    assert!(count > 100, "only {count} candidates");
}
