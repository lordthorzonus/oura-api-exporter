use std::fmt;

use chrono::NaiveDate;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct SleepTimeDocument {
    pub day: NaiveDate,
    pub optimal_bedtime: Option<SleepTimeWindow>,
    /// One of `improve_efficiency`, `earlier_bedtime`, `later_bedtime`,
    /// `earlier_wake_up_time`, `later_wake_up_time`, `follow_optimal_bedtime`; the domain
    /// decodes it.
    pub recommendation: Option<String>,
    /// One of `not_enough_nights`, `not_enough_recent_nights`, `bad_sleep_quality`,
    /// `only_recommended_found`, `optimal_found`; the domain decodes it.
    pub status: Option<String>,
}

/// Offsets are seconds from local midnight of the document's `day`; negative values are
/// the evening before.
#[derive(Debug, Clone, Deserialize)]
pub struct SleepTimeWindow {
    pub start_offset: i64,
    pub end_offset: i64,
}

/// Names the document in conversion errors.
impl fmt::Display for SleepTimeDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sleep time of {}", self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_time_accepts_nulls() {
        let sleep_time: SleepTimeDocument = serde_json::from_str(
            r#"{"id": "y", "day": "2026-12-26", "optimal_bedtime": null, "recommendation": null, "status": "not_enough_nights"}"#,
        )
        .unwrap();

        assert!(sleep_time.optimal_bedtime.is_none());
        assert_eq!(sleep_time.status.as_deref(), Some("not_enough_nights"));
    }
}
