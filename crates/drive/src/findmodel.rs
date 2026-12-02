//! The model of find confidence: logistic regression on the nine binned find features (`snap::Features::binned`), with one weight per
//! bin. It decides whether a unique winner is safe to recommend. For now it runs in shadow mode: its verdict goes to the debug output of
//! a find and never to `match_status`. `BARE_FIND_MODEL=off` turns it off. The weights come from `tools/train-find-confidence.py`.
use crate::ranktext::{BIN_COUNT, BIN_OFFSETS};
use std::sync::OnceLock;

/// The feature layout of the model: the nine bins of `ranktext::BIN_EDGES`, in order, and one weight per bin.
pub const SCHEMA: u32 = 2;
/// The version of the ranking that made the training data: the weights 1, 2 and 3 and the rule of `ranktext::status`.
pub const RANKER: u32 = 1;
pub const FEATURES: usize = 9;
/// A weight and the bias are whole numbers of 1/`SCALE`. The score is exact.
pub const SCALE: f32 = 16.0;

pub struct Model {
    pub job: &'static str,
    pub schema: u32,
    pub ranker: u32,
    pub weights: [i8; BIN_COUNT],
    /// The bias with the threshold folded in: a unique winner is `supported` when its score is 0 or more.
    pub bias: i16,
}

include!("findmodel_weights.rs");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    Shadow,
}

/// `Off` when `BARE_FIND_MODEL` is `off` or the version of the weights is not the version of this build. Else `Shadow`.
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let off = std::env::var_os("BARE_FIND_MODEL").is_some_and(|v| v == "off");
        if off || MODEL.schema != SCHEMA || MODEL.ranker != RANKER { Mode::Off } else { Mode::Shadow }
    })
}

/// The score of a bin vector, in units of 1/`SCALE`. It uses no heap.
pub fn score(bins: &[u8; FEATURES]) -> i32 {
    let mut z = MODEL.bias as i32;
    for (offset, &b) in BIN_OFFSETS.iter().zip(bins) {
        z += MODEL.weights[offset + b as usize] as i32;
    }
    z
}

/// The verdict of the model and its score. No name match is `insufficient_evidence` and a tie is `ambiguous`, as in the rule. Only a
/// unique winner depends on the weights.
pub fn verdict(any_name: bool, tied_best: usize, bins: &[u8; FEATURES]) -> (&'static str, f32) {
    let z = score(bins);
    let status = if !any_name {
        "insufficient_evidence"
    } else if tied_best == 1 && z >= 0 {
        "supported"
    } else {
        "ambiguous"
    };
    (status, z as f32 / SCALE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_match_this_build() {
        assert_eq!((MODEL.schema, MODEL.ranker), (SCHEMA, RANKER));
        assert_eq!(MODEL.job, "find-confidence");
        assert_eq!(crate::snap::Features::BINS, FEATURES);
        assert!(std::mem::size_of_val(&MODEL.weights) + std::mem::size_of_val(&MODEL.bias) <= 72, "the model is tiny");
    }

    #[test]
    fn a_missing_name_and_a_tie_do_not_depend_on_the_weights() {
        assert_eq!(verdict(false, 0, &[0; FEATURES]).0, "insufficient_evidence");
        assert_eq!(verdict(true, 2, &[0; FEATURES]).0, "ambiguous");
        assert_eq!(verdict(true, 3, &[0; FEATURES]).0, "ambiguous");
    }

    #[test]
    fn a_unique_winner_is_supported_from_the_score_zero_up() {
        let (status, z) = verdict(true, 1, &[0; FEATURES]);
        assert_eq!(z, score(&[0; FEATURES]) as f32 / SCALE);
        assert_eq!(status == "supported", score(&[0; FEATURES]) >= 0);
    }

    #[test]
    fn the_score_adds_the_weight_of_each_bin_to_the_bias() {
        let bins = [1, 2, 0, 3, 0, 0, 4, 1, 5];
        let by_hand: i32 = MODEL.bias as i32 + bins.iter().enumerate().map(|(i, &b)| MODEL.weights[BIN_OFFSETS[i] + b as usize] as i32).sum::<i32>();
        assert_eq!(score(&bins), by_hand);
    }
}
