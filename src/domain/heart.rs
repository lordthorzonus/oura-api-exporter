//! Heart rate, heart rate variability and Oura's heart health estimates.

use chrono::{DateTime, NaiveDate, Utc};

use super::convert::{InvalidValue, storable, storable_day};
use super::units::{
    BeatsPerMinute, MetersPerSecond, MillilitersPerKilogramMinute, Milliseconds, Years,
};
use crate::oura::model::heart::{CardiovascularAgeDocument, HeartRateRow, Vo2MaxDocument};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeartRateSource {
    Awake,
    Workout,
    Rest,
    Sleep,
    Live,
    Session,
    /// A value added to the API after this code was written.
    Unknown,
}

impl HeartRateSource {
    /// Every known value, without `Unknown`.
    pub const ALL: [HeartRateSource; 6] = [
        HeartRateSource::Awake,
        HeartRateSource::Workout,
        HeartRateSource::Rest,
        HeartRateSource::Sleep,
        HeartRateSource::Live,
        HeartRateSource::Session,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            HeartRateSource::Awake => "awake",
            HeartRateSource::Workout => "workout",
            HeartRateSource::Rest => "rest",
            HeartRateSource::Sleep => "sleep",
            HeartRateSource::Live => "live",
            HeartRateSource::Session => "session",
            HeartRateSource::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HeartRate {
    pub timestamp: DateTime<Utc>,
    pub bpm: BeatsPerMinute,
    pub source: HeartRateSource,
}

/// Heart rate variability (RMSSD), measured during sleep.
#[derive(Debug, Clone, PartialEq)]
pub struct Hrv {
    pub timestamp: DateTime<Utc>,
    pub hrv: Milliseconds,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardiovascularAge {
    pub day: NaiveDate,
    pub vascular_age: Option<Years>,
    pub pulse_wave_velocity: Option<MetersPerSecond>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Vo2Max {
    pub day: NaiveDate,
    /// When Oura made the estimate.
    pub timestamp: DateTime<Utc>,
    pub vo2_max: MillilitersPerKilogramMinute,
}

// Built from Oura API documents.

impl From<&str> for HeartRateSource {
    fn from(value: &str) -> HeartRateSource {
        match value {
            "awake" => HeartRateSource::Awake,
            "workout" => HeartRateSource::Workout,
            "rest" => HeartRateSource::Rest,
            "sleep" => HeartRateSource::Sleep,
            "live" => HeartRateSource::Live,
            "session" => HeartRateSource::Session,
            _ => HeartRateSource::Unknown,
        }
    }
}

impl TryFrom<&HeartRateRow> for HeartRate {
    type Error = InvalidValue;

    fn try_from(row: &HeartRateRow) -> Result<HeartRate, InvalidValue> {
        Ok(HeartRate {
            timestamp: storable(row.timestamp)?,
            bpm: BeatsPerMinute::try_from(row.bpm)?,
            source: HeartRateSource::from(row.source.as_str()),
        })
    }
}

impl TryFrom<&Vo2MaxDocument> for Vo2Max {
    type Error = InvalidValue;

    fn try_from(document: &Vo2MaxDocument) -> Result<Vo2Max, InvalidValue> {
        Ok(Vo2Max {
            day: storable_day(document.day)?,
            timestamp: storable(document.timestamp.to_utc())?,
            vo2_max: MillilitersPerKilogramMinute::try_from(document.vo2_max)?,
        })
    }
}

impl TryFrom<&CardiovascularAgeDocument> for CardiovascularAge {
    type Error = InvalidValue;

    fn try_from(document: &CardiovascularAgeDocument) -> Result<CardiovascularAge, InvalidValue> {
        Ok(CardiovascularAge {
            day: storable_day(document.day)?,
            vascular_age: document.vascular_age.map(Years),
            pulse_wave_velocity: document.pulse_wave_velocity.map(MetersPerSecond),
        })
    }
}
