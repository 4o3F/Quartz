//! Validated local-clock offsets for logical days.

/// Validated local-clock offset defining the start of a logical day (03 §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayStartOffset(i64);
impl DayStartOffset {
    /// Missing settings use local midnight.
    pub const MIDNIGHT: Self = Self(0);
    /// 03 §1 limits the day start to local noon.
    pub const MAX_MINUTES: i64 = 720;
    /// Returns the local-clock offset in minutes.
    pub const fn minutes(self) -> i64 {
        self.0
    }
}
/// A logical-day offset outside the supported local-clock range.
#[derive(Debug, snafu::Snafu)]
#[snafu(display("day start offset must be between 0 and 720 minutes"))]
pub struct ParseDayStartOffsetError;
impl TryFrom<i64> for DayStartOffset {
    type Error = ParseDayStartOffsetError;
    fn try_from(minutes: i64) -> Result<Self, Self::Error> {
        if !(Self::MIDNIGHT.minutes()..=Self::MAX_MINUTES).contains(&minutes) {
            return Err(ParseDayStartOffsetError);
        }
        Ok(Self(minutes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_start_offset_accepts_midnight_through_noon() {
        for minutes in [0, 240, 720] {
            let offset = DayStartOffset::try_from(minutes).expect("valid offset");
            assert_eq!(offset.minutes(), minutes);
        }
        assert_eq!(
            DayStartOffset::try_from(0).expect("midnight offset"),
            DayStartOffset::MIDNIGHT
        );
    }

    #[test]
    fn day_start_offset_rejects_values_outside_midnight_through_noon() {
        for minutes in [i64::MIN, -1, 721, i64::MAX] {
            let error = DayStartOffset::try_from(minutes).expect_err("invalid offset");
            assert_eq!(
                error.to_string(),
                "day start offset must be between 0 and 720 minutes"
            );
        }
    }
}
