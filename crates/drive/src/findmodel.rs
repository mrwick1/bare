//! The model of find confidence: logistic regression on the nine binned find features (`snap::Features::binned`). It decides whether a
//! unique winner is safe to recommend. For now it runs in shadow mode: its verdict goes to the debug output of a find and never to
//! `match_status`. `BARE_FIND_MODEL=off` turns it off. The weights come from `tools/train-find-confidence.py`.
use std::sync::OnceLock;

/// The feature layout of the model: the nine bins of `ranktext::BIN_EDGES`, in order.
pub const SCHEMA: u32 = 1;
/// The version of the ranking that made the training data: the weights 1, 2 and 3 and the rule of `ranktext::status`.
pub const RANKER: u32 = 1;
pub const FEATURES: usize = 9;

pub struct Model {
    pub job: &'static str,
    pub schema: u32,
    pub ranker: u32,
    pub weights: [f32; FEATURES],
    pub bias: f32,
    /// A unique winner is `supported` when its score is at least this.
    pub threshold: f32,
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

/// The score of a bin vector. It uses no heap.
pub fn score(bins: &[u8; FEATURES]) -> f32 {
    let mut z = MODEL.bias;
    for (w, &b) in MODEL.weights.iter().zip(bins) {
        z += w * b as f32;
    }
    z
}

/// The verdict of the model and its score. No name match is `insufficient_evidence` and a tie is `ambiguous`, as in the rule. Only a
/// unique winner depends on the weights.
pub fn verdict(any_name: bool, tied_best: usize, bins: &[u8; FEATURES]) -> (&'static str, f32) {
    let z = score(bins);
    let status = if !any_name {
        "insufficient_evidence"
    } else if tied_best == 1 && z >= MODEL.threshold {
        "supported"
    } else {
        "ambiguous"
    };
    (status, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_match_this_build() {
        assert_eq!((MODEL.schema, MODEL.ranker), (SCHEMA, RANKER));
        assert_eq!(MODEL.job, "find-confidence");
        assert!(MODEL.weights.iter().all(|w| w.is_finite()) && MODEL.bias.is_finite() && MODEL.threshold.is_finite());
        assert_eq!(crate::snap::Features::BINS, FEATURES);
    }

    #[test]
    fn the_sign_constraints_hold() {
        assert!(MODEL.weights[3] >= 0.0, "margin");
        assert!(MODEL.weights[4] <= 0.0, "tied-best count");
        assert!(MODEL.weights[7] >= 0.0, "exact name");
    }

    #[test]
    fn a_missing_name_and_a_tie_do_not_depend_on_the_weights() {
        assert_eq!(verdict(false, 0, &[0; FEATURES]).0, "insufficient_evidence");
        assert_eq!(verdict(true, 2, &[6; FEATURES]).0, "ambiguous");
        assert_eq!(verdict(true, 3, &[0; FEATURES]).0, "ambiguous");
    }

    #[test]
    fn a_unique_winner_is_supported_from_the_threshold_up() {
        let (status, z) = verdict(true, 1, &[0; FEATURES]);
        assert_eq!(z, MODEL.bias);
        assert_eq!(status == "supported", MODEL.bias >= MODEL.threshold);
    }
}
