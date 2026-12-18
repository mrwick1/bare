//! Re-compaction of a fragmented heap during a long idle period (`Browser::idle_collect`), when the cold spill is off.
//!
//! The idle collection moves the sparse blocks once per idle period. A page that goes on working while the user is away (Teams
//! builds its stores in a worker) allocates and frees again, and its heap maps about twice its live bytes some minutes later. A
//! second moving collection then gives about 230 MiB back on Teams (docs/internal/progress). It runs when the heap maps much more
//! than it keeps live, not on a timer:
//!
//! - `mapped >= ratio * live` and `mapped - live >= slack` (`BARE_FRAG_RATIO`, 1.5; `BARE_FRAG_SLACK_MIB`, 32);
//! - the last moving collection of the realm was at least `cooldown` ago (`BARE_FRAG_COOLDOWN_S`, 60), so a page that churns
//!   does not pause again and again;
//! - at most `max` re-compactions in one idle period (`BARE_FRAG_MAX`, 3), unless the heap mapped `regrow` more bytes since the
//!   last one (`BARE_FRAG_REGROW_MIB`, 64). An input or a navigation starts a new idle period.

use std::time::{Duration, Instant};

const MIB: usize = 1 << 20;

/// The thresholds of the re-compaction.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frag {
    pub ratio: f64,
    pub slack: usize,
    pub cooldown: Duration,
    pub max: u32,
    pub regrow: usize,
}

impl Frag {
    /// The thresholds from the environment, read once.
    pub(crate) fn env() -> Frag {
        static F: std::sync::LazyLock<Frag> = std::sync::LazyLock::new(|| {
            let get = |k: &str, d: f64| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v >= 0.0).unwrap_or(d);
            Frag {
                ratio: get("BARE_FRAG_RATIO", 1.5),
                slack: (get("BARE_FRAG_SLACK_MIB", 32.0) * MIB as f64) as usize,
                cooldown: Duration::from_secs_f64(get("BARE_FRAG_COOLDOWN_S", 60.0)),
                max: get("BARE_FRAG_MAX", 3.0) as u32,
                regrow: (get("BARE_FRAG_REGROW_MIB", 64.0) * MIB as f64) as usize,
            }
        });
        *F
    }

    /// Does a heap that maps `mapped` bytes and kept `live` bytes compact again `now`?
    pub(crate) fn due(&self, mapped: usize, live: usize, st: &FragState, now: Instant) -> bool {
        mapped >= live.saturating_add(self.slack)
            && mapped as f64 >= self.ratio * live as f64
            && st.last.is_none_or(|t| now >= t + self.cooldown)
            && (st.n < self.max || mapped >= st.mapped_after.saturating_add(self.regrow))
    }
}

/// The re-compactions of one realm.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FragState {
    /// The last moving collection: the idle collection or a re-compaction.
    pub last: Option<Instant>,
    /// Re-compactions in this idle period.
    pub n: u32,
    /// The mapped bytes after the last re-compaction.
    pub mapped_after: usize,
}

impl FragState {
    /// A new idle period: its idle collection moved the cells just now.
    pub(crate) fn start(&mut self, now: Instant) {
        *self = FragState { last: Some(now), n: 0, mapped_after: 0 };
    }

    /// A re-compaction ran `now` and left `mapped` bytes.
    pub(crate) fn done(&mut self, now: Instant, mapped: usize) {
        self.last = Some(now);
        self.n += 1;
        self.mapped_after = mapped;
    }
}
