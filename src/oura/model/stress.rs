use std::fmt;

use chrono::NaiveDate;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct DailyStressDocument {
    pub day: NaiveDate,
    /// One of `restored`, `normal`, `stressful`; the domain decodes it.
    pub day_summary: Option<String>,
    /// Seconds.
    pub recovery_high: Option<i64>,
    /// Seconds.
    pub stress_high: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DailyResilienceDocument {
    pub day: NaiveDate,
    /// One of `limited`, `adequate`, `solid`, `strong`, `exceptional`; the domain decodes it.
    pub level: String,
    pub contributors: ResilienceContributors,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ResilienceContributors {
    pub sleep_recovery: f64,
    pub daytime_recovery: f64,
    pub stress: f64,
}

/// Names the document in conversion errors.
impl fmt::Display for DailyStressDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "stress of {}", self.day)
    }
}

/// Names the document in conversion errors.
impl fmt::Display for DailyResilienceDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "resilience of {}", self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_stress_accepts_nulls() {
        let stress: DailyStressDocument = serde_json::from_str(
            r#"{"id": "x", "day": "2026-12-30", "day_summary": null, "recovery_high": 1800, "stress_high": null}"#,
        )
        .unwrap();

        assert_eq!(stress.recovery_high, Some(1800));
        assert!(stress.day_summary.is_none());
    }
}
