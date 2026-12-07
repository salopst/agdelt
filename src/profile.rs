use std::time::{Duration, Instant};

/// Opt-in startup latency profiler enabled via `AGDELT_PROFILE_STARTUP=1`.
/// When disabled, every `mark()` call is a single branch-predicted `None` check.
#[derive(Debug, Clone)]
pub struct StartupProfiler {
    start: Option<Instant>,
    marks: Vec<(&'static str, Duration)>,
    reported: bool,
    exit_after_first_frame: bool,
}

impl StartupProfiler {
    pub fn from_env() -> Self {
        let enabled = std::env::var("AGDELT_PROFILE_STARTUP")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let exit_after_first_frame = enabled
            && std::env::var("AGDELT_PROFILE_EXIT")
                .ok()
                .is_some_and(|v| !v.is_empty() && v != "0");
        Self {
            start: if enabled { Some(Instant::now()) } else { None },
            marks: if enabled {
                Vec::with_capacity(12)
            } else {
                Vec::new()
            },
            reported: false,
            exit_after_first_frame,
        }
    }

    pub fn mark(&mut self, label: &'static str) {
        if let Some(start) = self.start
            && !self.reported
        {
            self.marks.push((label, start.elapsed()));
        }
    }

    pub fn should_exit_after_first_frame(&self) -> bool {
        self.exit_after_first_frame
    }

    /// Emit the one-time startup breakdown to stderr once the first frame is presented.
    pub fn report_once(&mut self) {
        if self.reported || self.start.is_none() {
            return;
        }
        self.reported = true;
        let mut prev = Duration::ZERO;
        eprintln!("agdelt startup profile:");
        for (label, total) in &self.marks {
            let delta = total.saturating_sub(prev);
            eprintln!(
                "  {label:<24} {:>7.2} ms  (+{:>6.2} ms)",
                total.as_secs_f64() * 1000.0,
                delta.as_secs_f64() * 1000.0,
            );
            prev = *total;
        }
    }
}
