use num_traits::ToPrimitive as _;

/// Per-day progress reported by the core for an in-flight multi-day query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QueryProgress {
    /// Completed logical days so far.
    pub done: u32,
    /// Total logical days in the query.
    pub total: u32,
}

impl QueryProgress {
    /// Completed days clamped so display never exceeds `total`.
    #[must_use]
    pub const fn clamped_done(self) -> u32 {
        if self.done > self.total {
            self.total
        } else {
            self.done
        }
    }

    /// Completion fraction in `0.0..=1.0` for rendering a determinate progress bar.
    #[must_use]
    pub fn fraction(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (f64::from(self.clamped_done()) / f64::from(self.total))
            .to_f32()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

impl From<quartz_protocol::Progress> for QueryProgress {
    fn from(progress: quartz_protocol::Progress) -> Self {
        Self {
            done: progress.done.min(progress.total),
            total: progress.total,
        }
    }
}
