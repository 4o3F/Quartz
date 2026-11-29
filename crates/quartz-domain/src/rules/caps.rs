use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;

/// Optional per-session limits, in integer milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecedentCaps {
    /// Maximum duration of one uninterrupted matching span.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuous_ms: Option<NonZeroU64>,
    /// Maximum total matching duration within one session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cumulative_ms: Option<NonZeroU64>,
}
impl PrecedentCaps {
    /// Checks that limits fit the capture clock's signed millisecond range.
    pub fn is_valid(self) -> bool {
        [self.continuous_ms, self.cumulative_ms]
            .into_iter()
            .flatten()
            .all(|v| i64::try_from(v.get()).is_ok())
    }
    /// Whether neither optional limit was supplied.
    pub fn is_empty(self) -> bool {
        self.continuous_ms.is_none() && self.cumulative_ms.is_none()
    }
}

/// Matching time consumed by one precedent in one session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrecedentUsage {
    continuous_ms: u64,
    cumulative_ms: u64,
}
impl PrecedentUsage {
    /// Remaining duration that this precedent may allow in the current span.
    pub fn remaining(self, caps: PrecedentCaps) -> u64 {
        caps.continuous_ms
            .map_or(u64::MAX, |v| v.get().saturating_sub(self.continuous_ms))
            .min(
                caps.cumulative_ms
                    .map_or(u64::MAX, |v| v.get().saturating_sub(self.cumulative_ms)),
            )
    }
    /// Accounts for a matching span and returns its allowed prefix duration.
    pub fn consume(&mut self, caps: PrecedentCaps, duration_ms: u64) -> u64 {
        let allowed = duration_ms.min(self.remaining(caps));
        self.continuous_ms = self.continuous_ms.saturating_add(duration_ms);
        self.cumulative_ms = self.cumulative_ms.saturating_add(duration_ms);
        allowed
    }
    /// Ends a matching span while retaining the session's cumulative consumption.
    pub fn interrupt(&mut self) {
        self.continuous_ms = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_caps_clip_prefixes_and_only_continuous_usage_resets() {
        let caps = PrecedentCaps {
            continuous_ms: NonZeroU64::new(300),
            cumulative_ms: NonZeroU64::new(500),
        };
        let mut usage = PrecedentUsage::default();
        assert_eq!(usage.consume(caps, 200), 200);
        assert_eq!(usage.consume(caps, 200), 100);
        usage.interrupt();
        assert_eq!(usage.consume(caps, 200), 100);
        usage.interrupt();
        assert_eq!(usage.consume(caps, 100), 0);
        assert_eq!(PrecedentUsage::default().consume(caps, 200), 200);
    }
    #[test]
    fn absent_caps_and_overflow_are_bounded() {
        let mut usage = PrecedentUsage::default();
        assert_eq!(usage.consume(PrecedentCaps::default(), u64::MAX), u64::MAX);
        usage.consume(PrecedentCaps::default(), u64::MAX);
        assert!(
            !PrecedentCaps {
                continuous_ms: NonZeroU64::new(u64::MAX),
                cumulative_ms: None
            }
            .is_valid()
        );
    }
}
