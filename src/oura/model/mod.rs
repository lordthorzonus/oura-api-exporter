//! Response types of the Oura API v2, following openapi 1.44. Fields the spec marks as
//! nullable are `Option`, so one incomplete document does not fail a whole page.
//!
//! The files follow `domain`'s split by topic.

pub mod activity;
pub mod bedtime;
pub mod heart;
pub mod readiness;
pub mod ring;
pub mod sleep;
pub mod spo2;
pub mod stress;

use chrono::{DateTime, FixedOffset};
use serde::Deserialize;

use activity::DailyActivityDocument;
use bedtime::SleepTimeDocument;
use heart::{CardiovascularAgeDocument, HeartRateRow, Vo2MaxDocument};
use readiness::DailyReadinessDocument;
use ring::RingBatteryRow;
use sleep::{DailySleepDocument, SleepDocument};
use spo2::DailySpo2Document;
use stress::{DailyResilienceDocument, DailyStressDocument};

#[derive(Debug, Deserialize)]
pub struct Page<T> {
    pub data: Vec<T>,
    #[serde(default)]
    pub next_token: Option<String>,
}

/// Everything one poll fetches for one person.
#[derive(Debug, Default, Clone)]
pub struct OuraResponses {
    pub heart_rates: Vec<HeartRateRow>,
    pub sleeps: Vec<SleepDocument>,
    pub daily_sleeps: Vec<DailySleepDocument>,
    pub daily_readiness: Vec<DailyReadinessDocument>,
    pub daily_activities: Vec<DailyActivityDocument>,
    pub daily_stress: Vec<DailyStressDocument>,
    pub daily_spo2: Vec<DailySpo2Document>,
    pub daily_resilience: Vec<DailyResilienceDocument>,
    pub cardiovascular_ages: Vec<CardiovascularAgeDocument>,
    pub vo2_maxes: Vec<Vo2MaxDocument>,
    pub sleep_times: Vec<SleepTimeDocument>,
    pub ring_batteries: Vec<RingBatteryRow>,
}

/// A series of evenly spaced measurements starting at `timestamp`.
#[derive(Debug, Clone, Deserialize)]
pub struct Sample {
    /// Seconds between items.
    pub interval: f64,
    pub items: Vec<Option<f64>>,
    pub timestamp: DateTime<FixedOffset>,
}
