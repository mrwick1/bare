//! Optional local weights and numeric feedback for ranked find.
use bare_drive::snap::MatchInfo;
use serde_json::{Value, json};
use std::io::{self, Write};

/// The structured part of a ranked find. The feature vector of the planned model shows only with `BARE_FIND_DEBUG` set.
pub(crate) fn status(info: &MatchInfo) -> Value {
    let mut out = json!({"match_status": info.status, "top_score": info.top_score});
    if !info.candidates.is_empty() {
        out["candidates"] = info.candidates.iter().map(|(r, name, place)| json!({"ref": format!("e{r}"), "name": name, "context": place})).collect();
    }
    if std::env::var_os("BARE_FIND_DEBUG").is_some_and(|v| !v.is_empty()) {
        let f = &info.features;
        out["features"] = json!({
            "role_overlap": f.role_overlap, "name_overlap": f.name_overlap, "context_overlap": f.context_overlap,
            "margin": f.margin, "tied_best": f.tied_best, "candidates": f.candidates, "coverage": f.coverage, "exact_name": f.exact_name as u8,
            "extra_words": f.extra_words,
            "bins": f.binned(),
        });
        if let Some((model, score)) = info.model {
            out["shadow"] = json!({"rule": info.status, "model": model, "score": score});
        }
    }
    out
}

pub(crate) fn weights() -> Result<[f64; 3], String> {
    let Some(path) = std::env::var_os("BARE_RANK_MODEL") else {
        return Ok([1.0, 2.0, 3.0]);
    };
    let data = std::fs::read(path).map_err(|e| format!("cannot read BARE_RANK_MODEL: {}", e.kind()))?;
    let weights: [f64; 3] = serde_json::from_slice(&data).map_err(|_| "BARE_RANK_MODEL must contain three numeric weights")?;
    if weights.iter().any(|w| !w.is_finite() || w.abs() > 100.0) {
        return Err("BARE_RANK_MODEL weights must be finite and between -100 and 100".into());
    }
    Ok(weights)
}

pub(crate) fn record(selected: [f64; 3], rejected: Option<[f64; 3]>) -> io::Result<()> {
    let Some(path) = std::env::var_os("BARE_RANK_FEEDBACK") else {
        return Ok(());
    };
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let line = serde_json::json!({"selected": selected, "rejected": rejected});
    options.open(path)?.write_all(format!("{line}\n").as_bytes())
}
