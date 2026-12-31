//! The Oura API endpoints the exporter calls, and the document type each returns.

use std::fmt;

use serde::de::DeserializeOwned;

use super::model::activity::DailyActivityDocument;
use super::model::bedtime::SleepTimeDocument;
use super::model::heart::{CardiovascularAgeDocument, HeartRateRow, Vo2MaxDocument};
use super::model::readiness::DailyReadinessDocument;
use super::model::ring::{RingBatteryRow, RingConfigurationDocument};
use super::model::sleep::{DailySleepDocument, SleepDocument};
use super::model::spo2::DailySpo2Document;
use super::model::stress::{DailyResilienceDocument, DailyStressDocument};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Endpoint {
    HeartRate,
    RingBatteryLevel,
    Sleep,
    DailySleep,
    DailyReadiness,
    DailyActivity,
    DailyStress,
    DailySpo2,
    DailyResilience,
    DailyCardiovascularAge,
    Vo2Max,
    SleepTime,
    RingConfiguration,
}

impl Endpoint {
    /// Oura's name for the endpoint, the last segment of its path. Used in logs and metric
    /// labels.
    pub fn name(self) -> &'static str {
        match self {
            Endpoint::HeartRate => "heartrate",
            Endpoint::RingBatteryLevel => "ring_battery_level",
            Endpoint::Sleep => "sleep",
            Endpoint::DailySleep => "daily_sleep",
            Endpoint::DailyReadiness => "daily_readiness",
            Endpoint::DailyActivity => "daily_activity",
            Endpoint::DailyStress => "daily_stress",
            Endpoint::DailySpo2 => "daily_spo2",
            Endpoint::DailyResilience => "daily_resilience",
            Endpoint::DailyCardiovascularAge => "daily_cardiovascular_age",
            Endpoint::Vo2Max => "vO2_max",
            Endpoint::SleepTime => "sleep_time",
            Endpoint::RingConfiguration => "ring_configuration",
        }
    }

    /// Relative to the API base URL.
    pub fn path(self) -> String {
        format!("v2/usercollection/{}", self.name())
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How an endpoint selects documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeQuery {
    /// `start_date` and `end_date`, matched against the document's `day`.
    ByDay,
    /// `start_datetime` and `end_datetime`, at most 30 days apart.
    ByTime,
}

/// A document type and the endpoint that returns it, so a fetch cannot be paired with the
/// wrong endpoint.
pub trait Collection: DeserializeOwned {
    const ENDPOINT: Endpoint;
    const QUERY: RangeQuery;
}

/// A document type whose endpoint takes no range and returns every document.
pub trait UnrangedCollection: DeserializeOwned {
    const ENDPOINT: Endpoint;
}

impl UnrangedCollection for RingConfigurationDocument {
    const ENDPOINT: Endpoint = Endpoint::RingConfiguration;
}

impl Collection for HeartRateRow {
    const ENDPOINT: Endpoint = Endpoint::HeartRate;
    const QUERY: RangeQuery = RangeQuery::ByTime;
}

impl Collection for RingBatteryRow {
    const ENDPOINT: Endpoint = Endpoint::RingBatteryLevel;
    const QUERY: RangeQuery = RangeQuery::ByTime;
}

impl Collection for SleepDocument {
    const ENDPOINT: Endpoint = Endpoint::Sleep;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for DailySleepDocument {
    const ENDPOINT: Endpoint = Endpoint::DailySleep;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for DailyReadinessDocument {
    const ENDPOINT: Endpoint = Endpoint::DailyReadiness;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for DailyActivityDocument {
    const ENDPOINT: Endpoint = Endpoint::DailyActivity;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for DailyStressDocument {
    const ENDPOINT: Endpoint = Endpoint::DailyStress;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for DailySpo2Document {
    const ENDPOINT: Endpoint = Endpoint::DailySpo2;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for DailyResilienceDocument {
    const ENDPOINT: Endpoint = Endpoint::DailyResilience;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for CardiovascularAgeDocument {
    const ENDPOINT: Endpoint = Endpoint::DailyCardiovascularAge;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for Vo2MaxDocument {
    const ENDPOINT: Endpoint = Endpoint::Vo2Max;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}

impl Collection for SleepTimeDocument {
    const ENDPOINT: Endpoint = Endpoint::SleepTime;
    const QUERY: RangeQuery = RangeQuery::ByDay;
}
