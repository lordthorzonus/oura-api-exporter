use std::fmt;

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::Deserialize;

use super::Sample;

/// A 24-hour period starting at 4 a.m. local time. Durations are in seconds.
#[derive(Debug, Clone, Deserialize)]
pub struct DailyActivityDocument {
    pub day: NaiveDate,
    /// The 4 a.m. start of the period, with the local offset.
    pub timestamp: DateTime<FixedOffset>,
    pub score: Option<i64>,
    pub contributors: ActivityContributors,
    pub active_calories: i64,
    pub average_met_minutes: f64,
    pub class_5_min: Option<String>,
    pub equivalent_walking_distance: i64,
    pub high_activity_met_minutes: i64,
    pub high_activity_time: i64,
    pub inactivity_alerts: i64,
    pub low_activity_met_minutes: i64,
    pub low_activity_time: i64,
    pub medium_activity_met_minutes: i64,
    pub medium_activity_time: i64,
    pub met: Sample,
    pub meters_to_target: i64,
    pub non_wear_time: i64,
    pub resting_time: i64,
    pub sedentary_met_minutes: i64,
    pub sedentary_time: i64,
    pub steps: i64,
    pub target_calories: i64,
    pub target_meters: i64,
    pub total_calories: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ActivityContributors {
    pub meet_daily_targets: Option<i64>,
    pub move_every_hour: Option<i64>,
    pub recovery_time: Option<i64>,
    pub stay_active: Option<i64>,
    pub training_frequency: Option<i64>,
    pub training_volume: Option<i64>,
}

/// Names the document in conversion errors.
impl fmt::Display for DailyActivityDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "activity of {}", self.day)
    }
}
