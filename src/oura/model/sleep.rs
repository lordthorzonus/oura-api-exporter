use std::fmt;

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::Deserialize;

use super::Sample;

/// One sleep period. Durations are in seconds.
#[derive(Debug, Clone, Deserialize)]
pub struct SleepDocument {
    pub id: String,
    pub average_breath: Option<f64>,
    pub average_heart_rate: Option<f64>,
    pub average_hrv: Option<i64>,
    pub awake_time: Option<i64>,
    pub bedtime_end: DateTime<FixedOffset>,
    pub bedtime_start: DateTime<FixedOffset>,
    pub day: NaiveDate,
    pub deep_sleep_duration: Option<i64>,
    pub efficiency: Option<i64>,
    pub heart_rate: Option<Sample>,
    pub hrv: Option<Sample>,
    pub latency: Option<i64>,
    pub light_sleep_duration: Option<i64>,
    pub low_battery_alert: bool,
    pub lowest_heart_rate: Option<i64>,
    pub readiness_score_delta: Option<i64>,
    pub rem_sleep_duration: Option<i64>,
    pub restless_periods: Option<i64>,
    pub sleep_phase_5_min: Option<String>,
    pub sleep_score_delta: Option<i64>,
    pub time_in_bed: i64,
    pub total_sleep_duration: Option<i64>,
    /// One of `deleted`, `sleep`, `long_sleep`, `late_nap`, `rest`; the domain decodes it.
    #[serde(rename = "type")]
    pub sleep_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DailySleepDocument {
    pub day: NaiveDate,
    pub score: Option<i64>,
    pub contributors: SleepScoreContributors,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SleepScoreContributors {
    pub deep_sleep: Option<i64>,
    pub efficiency: Option<i64>,
    pub latency: Option<i64>,
    pub rem_sleep: Option<i64>,
    pub restfulness: Option<i64>,
    pub timing: Option<i64>,
    pub total_sleep: Option<i64>,
}

/// Names the document in conversion errors.
impl fmt::Display for SleepDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sleep '{}'", self.id)
    }
}

/// Names the document in conversion errors.
impl fmt::Display for DailySleepDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "daily sleep of {}", self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_document_accepts_nulls_and_long_durations() {
        let json = r#"{
            "id": "s1",
            "average_breath": null,
            "average_heart_rate": null,
            "average_hrv": null,
            "awake_time": null,
            "bedtime_end": "2024-06-02T09:30:00+03:00",
            "bedtime_start": "2024-06-01T22:00:00+03:00",
            "day": "2024-06-02",
            "deep_sleep_duration": null,
            "efficiency": null,
            "heart_rate": null,
            "hrv": null,
            "latency": null,
            "light_sleep_duration": null,
            "low_battery_alert": false,
            "lowest_heart_rate": null,
            "movement_30_sec": null,
            "period": 0,
            "readiness": null,
            "readiness_score_delta": null,
            "rem_sleep_duration": null,
            "restless_periods": null,
            "sleep_phase_5_min": null,
            "sleep_score_delta": null,
            "time_in_bed": 41400,
            "total_sleep_duration": null,
            "type": null
        }"#;

        let document: SleepDocument = serde_json::from_str(json).unwrap();

        assert_eq!(document.time_in_bed, 41400);
        assert!(document.sleep_type.is_none());
        assert!(document.hrv.is_none());
    }
}
