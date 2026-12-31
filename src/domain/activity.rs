//! Daily activity, MET per minute and activity level per 5 minutes.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};

use super::convert::{
    InvalidValue, contributors, expand_codes, expand_sample, seconds, storable_day,
};
use super::units::{Kilocalories, MetMinutes, MetabolicEquivalent, Meters, Score, Steps};
use crate::oura::model::activity::DailyActivityDocument;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityContributor {
    MeetDailyTargets,
    MoveEveryHour,
    RecoveryTime,
    StayActive,
    TrainingFrequency,
    TrainingVolume,
}

impl ActivityContributor {
    /// Every known value.
    pub const ALL: [ActivityContributor; 6] = [
        ActivityContributor::MeetDailyTargets,
        ActivityContributor::MoveEveryHour,
        ActivityContributor::RecoveryTime,
        ActivityContributor::StayActive,
        ActivityContributor::TrainingFrequency,
        ActivityContributor::TrainingVolume,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ActivityContributor::MeetDailyTargets => "meet_daily_targets",
            ActivityContributor::MoveEveryHour => "move_every_hour",
            ActivityContributor::RecoveryTime => "recovery_time",
            ActivityContributor::StayActive => "stay_active",
            ActivityContributor::TrainingFrequency => "training_frequency",
            ActivityContributor::TrainingVolume => "training_volume",
        }
    }
}

/// One activity day, a 24-hour period starting at 4 a.m. local time.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    pub day: NaiveDate,
    pub score: Option<Score>,
    /// Only the contributors Oura reported.
    pub contributors: Vec<(ActivityContributor, Score)>,
    pub steps: Steps,
    pub active_energy: Kilocalories,
    pub total_energy: Kilocalories,
    pub target_energy: Kilocalories,
    pub equivalent_walking_distance: Meters,
    pub target_distance: Meters,
    pub distance_to_target: Meters,
    pub high_activity: TimeDelta,
    pub medium_activity: TimeDelta,
    pub low_activity: TimeDelta,
    pub sedentary: TimeDelta,
    pub resting: TimeDelta,
    pub non_wear: TimeDelta,
    pub high_activity_met: MetMinutes,
    pub medium_activity_met: MetMinutes,
    pub low_activity_met: MetMinutes,
    pub sedentary_met: MetMinutes,
    pub average_met: MetabolicEquivalent,
    pub inactivity_alerts: i64,
}

/// Metabolic equivalent for one minute.
#[derive(Debug, Clone, PartialEq)]
pub struct MetSample {
    pub timestamp: DateTime<Utc>,
    pub met: MetabolicEquivalent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityLevel {
    NonWear,
    Rest,
    Inactive,
    Low,
    Medium,
    High,
}

impl ActivityLevel {
    /// Oura's own encoding in `class_5_min`.
    pub fn level(self) -> i64 {
        match self {
            ActivityLevel::NonWear => 0,
            ActivityLevel::Rest => 1,
            ActivityLevel::Inactive => 2,
            ActivityLevel::Low => 3,
            ActivityLevel::Medium => 4,
            ActivityLevel::High => 5,
        }
    }
}

/// Activity level for one 5-minute slot.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityClass {
    pub timestamp: DateTime<Utc>,
    pub level: ActivityLevel,
}

// Built from Oura API documents.

/// Everything one activity document contains.
#[derive(Debug, PartialEq)]
pub(crate) struct ActivityParts {
    pub activity: Activity,
    pub mets: Vec<MetSample>,
    pub classes: Vec<ActivityClass>,
}

impl TryFrom<&DailyActivityDocument> for ActivityParts {
    type Error = InvalidValue;

    fn try_from(document: &DailyActivityDocument) -> Result<ActivityParts, InvalidValue> {
        Ok(ActivityParts {
            activity: summary(document)?,
            mets: mets(document)?,
            classes: classes(document)?,
        })
    }
}

/// MET of each minute of the day.
fn mets(document: &DailyActivityDocument) -> Result<Vec<MetSample>, InvalidValue> {
    Ok(expand_sample(&document.met)?
        .into_iter()
        .map(|(timestamp, met)| MetSample {
            timestamp,
            met: MetabolicEquivalent(met),
        })
        .collect())
}

/// The activity level of each 5 minutes, from the activity day's 4 a.m. start.
fn classes(document: &DailyActivityDocument) -> Result<Vec<ActivityClass>, InvalidValue> {
    let Some(codes) = &document.class_5_min else {
        return Ok(Vec::new());
    };
    Ok(expand_codes(codes, document.timestamp.to_utc())?
        .into_iter()
        .map(|(timestamp, level)| ActivityClass { timestamp, level })
        .collect())
}

fn summary(document: &DailyActivityDocument) -> Result<Activity, InvalidValue> {
    let values = &document.contributors;

    Ok(Activity {
        day: storable_day(document.day)?,
        score: document.score.map(Score::try_from).transpose()?,
        contributors: contributors([
            (
                ActivityContributor::MeetDailyTargets,
                values.meet_daily_targets,
            ),
            (ActivityContributor::MoveEveryHour, values.move_every_hour),
            (ActivityContributor::RecoveryTime, values.recovery_time),
            (ActivityContributor::StayActive, values.stay_active),
            (
                ActivityContributor::TrainingFrequency,
                values.training_frequency,
            ),
            (ActivityContributor::TrainingVolume, values.training_volume),
        ])?,
        steps: Steps(document.steps),
        active_energy: Kilocalories(document.active_calories),
        total_energy: Kilocalories(document.total_calories),
        target_energy: Kilocalories(document.target_calories),
        equivalent_walking_distance: Meters(document.equivalent_walking_distance),
        target_distance: Meters(document.target_meters),
        distance_to_target: Meters(document.meters_to_target),
        high_activity: seconds(document.high_activity_time)?,
        medium_activity: seconds(document.medium_activity_time)?,
        low_activity: seconds(document.low_activity_time)?,
        sedentary: seconds(document.sedentary_time)?,
        resting: seconds(document.resting_time)?,
        non_wear: seconds(document.non_wear_time)?,
        high_activity_met: MetMinutes::try_from(document.high_activity_met_minutes)?,
        medium_activity_met: MetMinutes::try_from(document.medium_activity_met_minutes)?,
        low_activity_met: MetMinutes::try_from(document.low_activity_met_minutes)?,
        sedentary_met: MetMinutes::try_from(document.sedentary_met_minutes)?,
        // Oura calls it `average_met_minutes`, but it is the day's average MET level.
        average_met: MetabolicEquivalent(document.average_met_minutes),
        inactivity_alerts: document.inactivity_alerts,
    })
}

impl TryFrom<char> for ActivityLevel {
    type Error = InvalidValue;

    fn try_from(code: char) -> Result<ActivityLevel, InvalidValue> {
        match code {
            '0' => Ok(ActivityLevel::NonWear),
            '1' => Ok(ActivityLevel::Rest),
            '2' => Ok(ActivityLevel::Inactive),
            '3' => Ok(ActivityLevel::Low),
            '4' => Ok(ActivityLevel::Medium),
            '5' => Ok(ActivityLevel::High),
            _ => Err(InvalidValue::UnknownCode(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::test_support::{day, local, score_of, utc};
    use crate::oura::model::Sample;
    use crate::oura::model::activity::ActivityContributors;

    fn fixture() -> DailyActivityDocument {
        DailyActivityDocument {
            day: day("2024-06-02"),
            timestamp: local("2024-06-02T04:00:00+03:00"),
            score: Some(89),
            contributors: ActivityContributors {
                stay_active: Some(67),
                ..ActivityContributors::default()
            },
            active_calories: 128,
            average_met_minutes: 1.25,
            class_5_min: Some("015".to_owned()),
            equivalent_walking_distance: 2262,
            high_activity_met_minutes: 9,
            high_activity_time: 60,
            inactivity_alerts: 0,
            low_activity_met_minutes: 51,
            low_activity_time: 3900,
            medium_activity_met_minutes: 35,
            medium_activity_time: 660,
            met: Sample {
                interval: 60.0,
                items: vec![Some(0.9), Some(1.1)],
                timestamp: local("2024-06-02T04:00:00+03:00"),
            },
            meters_to_target: 6700,
            non_wear_time: 0,
            resting_time: 23220,
            sedentary_met_minutes: 2,
            sedentary_time: 7740,
            steps: 994,
            target_calories: 500,
            target_meters: 9000,
            total_calories: 2132,
        }
    }

    #[test]
    fn expands_met_per_minute_and_classes_from_4am() {
        let parts = ActivityParts::try_from(&fixture()).unwrap();

        assert_eq!(
            parts.activity.contributors,
            vec![(ActivityContributor::StayActive, score_of(67.0))]
        );
        assert_eq!(
            parts.mets,
            vec![
                MetSample {
                    timestamp: utc("2024-06-02T01:00:00Z"),
                    met: MetabolicEquivalent(0.9),
                },
                MetSample {
                    timestamp: utc("2024-06-02T01:01:00Z"),
                    met: MetabolicEquivalent(1.1),
                },
            ]
        );
        assert_eq!(
            parts.classes,
            vec![
                ActivityClass {
                    timestamp: utc("2024-06-02T01:00:00Z"),
                    level: ActivityLevel::NonWear,
                },
                ActivityClass {
                    timestamp: utc("2024-06-02T01:05:00Z"),
                    level: ActivityLevel::Rest,
                },
                ActivityClass {
                    timestamp: utc("2024-06-02T01:10:00Z"),
                    level: ActivityLevel::High,
                },
            ]
        );
    }
}
