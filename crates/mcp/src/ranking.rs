//! Optional local weights and numeric feedback for ranked find.
use std::io::{self, Write};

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
