//! Evidence values used to describe pending violations in notifications.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observation {
    Domain {
        host: String,
        start_utc_ms: i64,
        end_utc_ms: i64,
    },
    External {
        name: String,
        interrupted: bool,
    },
}
