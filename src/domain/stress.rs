//! Daytime stress and resilience.

use chrono::{NaiveDate, TimeDelta};

use super::convert::{InvalidValue, seconds, storable_day};
use super::units::Score;
use crate::oura::model::stress::{DailyResilienceDocument, DailyStressDocument};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StressSummary {
    Restored,
    Normal,
    Stressful,
    Unknown,
}

impl StressSummary {
    /// Every known value, without `Unknown`.
    pub const ALL: [StressSummary; 3] = [
        StressSummary::Restored,
        StressSummary::Normal,
        StressSummary::Stressful,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            StressSummary::Restored => "restored",
            StressSummary::Normal => "normal",
            StressSummary::Stressful => "stressful",
            StressSummary::Unknown => "unknown",
        }
    }

    /// Ordered from least to most stress, for graphing.
    pub fn level(self) -> Option<i64> {
        match self {
            StressSummary::Restored => Some(1),
            StressSummary::Normal => Some(2),
            StressSummary::Stressful => Some(3),
            StressSummary::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stress {
    pub day: NaiveDate,
    /// Time spent in high stress.
    pub stress_high: Option<TimeDelta>,
    /// Time spent in high recovery.
    pub recovery_high: Option<TimeDelta>,
    pub summary: Option<StressSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResilienceLevel {
    Limited,
    Adequate,
    Solid,
    Strong,
    Exceptional,
    Unknown,
}

impl ResilienceLevel {
    /// Every known value, without `Unknown`.
    pub const ALL: [ResilienceLevel; 5] = [
        ResilienceLevel::Limited,
        ResilienceLevel::Adequate,
        ResilienceLevel::Solid,
        ResilienceLevel::Strong,
        ResilienceLevel::Exceptional,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ResilienceLevel::Limited => "limited",
            ResilienceLevel::Adequate => "adequate",
            ResilienceLevel::Solid => "solid",
            ResilienceLevel::Strong => "strong",
            ResilienceLevel::Exceptional => "exceptional",
            ResilienceLevel::Unknown => "unknown",
        }
    }

    /// Ordered from lowest to highest, for graphing.
    pub fn level(self) -> Option<i64> {
        match self {
            ResilienceLevel::Limited => Some(1),
            ResilienceLevel::Adequate => Some(2),
            ResilienceLevel::Solid => Some(3),
            ResilienceLevel::Strong => Some(4),
            ResilienceLevel::Exceptional => Some(5),
            ResilienceLevel::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResilienceContributor {
    SleepRecovery,
    DaytimeRecovery,
    Stress,
}

impl ResilienceContributor {
    /// Every known value.
    pub const ALL: [ResilienceContributor; 3] = [
        ResilienceContributor::SleepRecovery,
        ResilienceContributor::DaytimeRecovery,
        ResilienceContributor::Stress,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ResilienceContributor::SleepRecovery => "sleep_recovery",
            ResilienceContributor::DaytimeRecovery => "daytime_recovery",
            ResilienceContributor::Stress => "stress",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resilience {
    pub day: NaiveDate,
    pub level: ResilienceLevel,
    pub contributors: Vec<(ResilienceContributor, Score)>,
}

// Built from Oura API documents.

impl From<&str> for StressSummary {
    fn from(value: &str) -> StressSummary {
        match value {
            "restored" => StressSummary::Restored,
            "normal" => StressSummary::Normal,
            "stressful" => StressSummary::Stressful,
            _ => StressSummary::Unknown,
        }
    }
}

impl From<&str> for ResilienceLevel {
    fn from(value: &str) -> ResilienceLevel {
        match value {
            "limited" => ResilienceLevel::Limited,
            "adequate" => ResilienceLevel::Adequate,
            "solid" => ResilienceLevel::Solid,
            "strong" => ResilienceLevel::Strong,
            "exceptional" => ResilienceLevel::Exceptional,
            _ => ResilienceLevel::Unknown,
        }
    }
}

impl TryFrom<&DailyStressDocument> for Stress {
    type Error = InvalidValue;

    fn try_from(document: &DailyStressDocument) -> Result<Stress, InvalidValue> {
        Ok(Stress {
            day: storable_day(document.day)?,
            stress_high: document.stress_high.map(seconds).transpose()?,
            recovery_high: document.recovery_high.map(seconds).transpose()?,
            summary: document.day_summary.as_deref().map(StressSummary::from),
        })
    }
}

impl TryFrom<&DailyResilienceDocument> for Resilience {
    type Error = InvalidValue;

    fn try_from(document: &DailyResilienceDocument) -> Result<Resilience, InvalidValue> {
        let values = &document.contributors;
        let contributor = |contributor: ResilienceContributor, value: f64| {
            Score::try_from(value).map(|score| (contributor, score))
        };
        Ok(Resilience {
            day: storable_day(document.day)?,
            level: ResilienceLevel::from(document.level.as_str()),
            contributors: vec![
                contributor(ResilienceContributor::SleepRecovery, values.sleep_recovery)?,
                contributor(
                    ResilienceContributor::DaytimeRecovery,
                    values.daytime_recovery,
                )?,
                contributor(ResilienceContributor::Stress, values.stress)?,
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::test_support::day;
    use crate::oura::model::stress::ResilienceContributors;

    #[test]
    fn resilience_keeps_level_and_checks_contributors() {
        let document = DailyResilienceDocument {
            day: day("2024-06-02"),
            level: "solid".to_owned(),
            contributors: ResilienceContributors {
                sleep_recovery: 60.5,
                daytime_recovery: 40.0,
                stress: 30.0,
            },
        };

        let resilience = Resilience::try_from(&document).unwrap();
        assert_eq!(resilience.level.level(), Some(3));
        assert_eq!(resilience.contributors.len(), 3);

        let invalid = DailyResilienceDocument {
            contributors: ResilienceContributors {
                stress: 120.0,
                ..document.contributors.clone()
            },
            ..document
        };
        assert!(Resilience::try_from(&invalid).is_err());
    }
}
