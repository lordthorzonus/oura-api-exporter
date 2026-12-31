//! Oura's recommended bedtime.

use chrono::{NaiveDate, TimeDelta};

use super::convert::{InvalidValue, storable_day};
use super::units::OutOfRange;
use crate::oura::model::bedtime::SleepTimeDocument;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepTimeRecommendation {
    ImproveEfficiency,
    EarlierBedtime,
    LaterBedtime,
    EarlierWakeUpTime,
    LaterWakeUpTime,
    FollowOptimalBedtime,
    Unknown,
}

impl SleepTimeRecommendation {
    /// Every known value, without `Unknown`.
    pub const ALL: [SleepTimeRecommendation; 6] = [
        SleepTimeRecommendation::ImproveEfficiency,
        SleepTimeRecommendation::EarlierBedtime,
        SleepTimeRecommendation::LaterBedtime,
        SleepTimeRecommendation::EarlierWakeUpTime,
        SleepTimeRecommendation::LaterWakeUpTime,
        SleepTimeRecommendation::FollowOptimalBedtime,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SleepTimeRecommendation::ImproveEfficiency => "improve_efficiency",
            SleepTimeRecommendation::EarlierBedtime => "earlier_bedtime",
            SleepTimeRecommendation::LaterBedtime => "later_bedtime",
            SleepTimeRecommendation::EarlierWakeUpTime => "earlier_wake_up_time",
            SleepTimeRecommendation::LaterWakeUpTime => "later_wake_up_time",
            SleepTimeRecommendation::FollowOptimalBedtime => "follow_optimal_bedtime",
            SleepTimeRecommendation::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepTimeStatus {
    NotEnoughNights,
    NotEnoughRecentNights,
    BadSleepQuality,
    OnlyRecommendedFound,
    OptimalFound,
    Unknown,
}

impl SleepTimeStatus {
    /// Every known value, without `Unknown`.
    pub const ALL: [SleepTimeStatus; 5] = [
        SleepTimeStatus::NotEnoughNights,
        SleepTimeStatus::NotEnoughRecentNights,
        SleepTimeStatus::BadSleepQuality,
        SleepTimeStatus::OnlyRecommendedFound,
        SleepTimeStatus::OptimalFound,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SleepTimeStatus::NotEnoughNights => "not_enough_nights",
            SleepTimeStatus::NotEnoughRecentNights => "not_enough_recent_nights",
            SleepTimeStatus::BadSleepQuality => "bad_sleep_quality",
            SleepTimeStatus::OnlyRecommendedFound => "only_recommended_found",
            SleepTimeStatus::OptimalFound => "optimal_found",
            SleepTimeStatus::Unknown => "unknown",
        }
    }
}

/// When to go to bed, relative to local midnight of the day; negative is the evening
/// before. Both offsets are within a day of midnight.
#[derive(Debug, Clone, PartialEq)]
pub struct BedtimeWindow {
    pub start_offset: TimeDelta,
    pub end_offset: TimeDelta,
}

/// Oura's recommended bedtime for one day.
#[derive(Debug, Clone, PartialEq)]
pub struct SleepTime {
    pub day: NaiveDate,
    pub window: Option<BedtimeWindow>,
    pub recommendation: Option<SleepTimeRecommendation>,
    pub status: Option<SleepTimeStatus>,
}

// Built from Oura API documents.

impl From<&str> for SleepTimeRecommendation {
    fn from(value: &str) -> SleepTimeRecommendation {
        match value {
            "improve_efficiency" => SleepTimeRecommendation::ImproveEfficiency,
            "earlier_bedtime" => SleepTimeRecommendation::EarlierBedtime,
            "later_bedtime" => SleepTimeRecommendation::LaterBedtime,
            "earlier_wake_up_time" => SleepTimeRecommendation::EarlierWakeUpTime,
            "later_wake_up_time" => SleepTimeRecommendation::LaterWakeUpTime,
            "follow_optimal_bedtime" => SleepTimeRecommendation::FollowOptimalBedtime,
            _ => SleepTimeRecommendation::Unknown,
        }
    }
}

impl From<&str> for SleepTimeStatus {
    fn from(value: &str) -> SleepTimeStatus {
        match value {
            "not_enough_nights" => SleepTimeStatus::NotEnoughNights,
            "not_enough_recent_nights" => SleepTimeStatus::NotEnoughRecentNights,
            "bad_sleep_quality" => SleepTimeStatus::BadSleepQuality,
            "only_recommended_found" => SleepTimeStatus::OnlyRecommendedFound,
            "optimal_found" => SleepTimeStatus::OptimalFound,
            _ => SleepTimeStatus::Unknown,
        }
    }
}

impl TryFrom<&SleepTimeDocument> for SleepTime {
    type Error = InvalidValue;

    fn try_from(document: &SleepTimeDocument) -> Result<SleepTime, InvalidValue> {
        // A bedtime more than a day from midnight would belong to another day.
        let offset = |seconds| {
            TimeDelta::try_seconds(seconds)
                .filter(|offset| offset.abs() <= TimeDelta::days(1))
                .ok_or_else(|| OutOfRange::new(seconds))
        };

        let window = document
            .optimal_bedtime
            .as_ref()
            .map(|window| -> Result<BedtimeWindow, OutOfRange> {
                Ok(BedtimeWindow {
                    start_offset: offset(window.start_offset)?,
                    end_offset: offset(window.end_offset)?,
                })
            })
            .transpose()?;

        Ok(SleepTime {
            day: storable_day(document.day)?,
            window,
            recommendation: document
                .recommendation
                .as_deref()
                .map(SleepTimeRecommendation::from),
            status: document.status.as_deref().map(SleepTimeStatus::from),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::test_support::day;
    use crate::oura::model::bedtime::SleepTimeWindow;

    fn document(start_offset: i64) -> SleepTimeDocument {
        SleepTimeDocument {
            day: day("2024-06-02"),
            optimal_bedtime: Some(SleepTimeWindow {
                start_offset,
                end_offset: 900,
            }),
            recommendation: None,
            status: Some("optimal_found".to_owned()),
        }
    }

    #[test]
    fn window_offsets_become_durations() {
        let window = SleepTime::try_from(&document(-3600))
            .unwrap()
            .window
            .unwrap();

        assert_eq!(window.start_offset, TimeDelta::hours(-1));
        assert_eq!(window.end_offset, TimeDelta::minutes(15));
    }

    #[test]
    fn offsets_beyond_a_day_are_errors() {
        assert!(SleepTime::try_from(&document(-90_000)).is_err());
    }
}
