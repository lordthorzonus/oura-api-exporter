use std::fmt;

use chrono::NaiveDate;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct DailyReadinessDocument {
    pub day: NaiveDate,
    pub score: Option<i64>,
    pub temperature_deviation: Option<f64>,
    pub temperature_trend_deviation: Option<f64>,
    pub contributors: ReadinessContributors,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReadinessContributors {
    pub activity_balance: Option<i64>,
    pub body_temperature: Option<i64>,
    pub hrv_balance: Option<i64>,
    pub previous_day_activity: Option<i64>,
    pub previous_night: Option<i64>,
    pub recovery_index: Option<i64>,
    pub resting_heart_rate: Option<i64>,
    pub sleep_balance: Option<i64>,
    pub sleep_regularity: Option<i64>,
}

/// Names the document in conversion errors.
impl fmt::Display for DailyReadinessDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "readiness of {}", self.day)
    }
}
