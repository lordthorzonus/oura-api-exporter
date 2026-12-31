//! The daily readiness score.

use chrono::NaiveDate;

use super::convert::{InvalidValue, contributors, storable_day};
use super::units::{CelsiusDelta, Score};
use crate::oura::model::readiness::DailyReadinessDocument;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadinessContributor {
    ActivityBalance,
    BodyTemperature,
    HrvBalance,
    PreviousDayActivity,
    PreviousNight,
    RecoveryIndex,
    RestingHeartRate,
    SleepBalance,
    SleepRegularity,
}

impl ReadinessContributor {
    /// Every known value.
    pub const ALL: [ReadinessContributor; 9] = [
        ReadinessContributor::ActivityBalance,
        ReadinessContributor::BodyTemperature,
        ReadinessContributor::HrvBalance,
        ReadinessContributor::PreviousDayActivity,
        ReadinessContributor::PreviousNight,
        ReadinessContributor::RecoveryIndex,
        ReadinessContributor::RestingHeartRate,
        ReadinessContributor::SleepBalance,
        ReadinessContributor::SleepRegularity,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ReadinessContributor::ActivityBalance => "activity_balance",
            ReadinessContributor::BodyTemperature => "body_temperature",
            ReadinessContributor::HrvBalance => "hrv_balance",
            ReadinessContributor::PreviousDayActivity => "previous_day_activity",
            ReadinessContributor::PreviousNight => "previous_night",
            ReadinessContributor::RecoveryIndex => "recovery_index",
            ReadinessContributor::RestingHeartRate => "resting_heart_rate",
            ReadinessContributor::SleepBalance => "sleep_balance",
            ReadinessContributor::SleepRegularity => "sleep_regularity",
        }
    }
}

/// The day's readiness, as shown in the Oura app.
#[derive(Debug, Clone, PartialEq)]
pub struct Readiness {
    pub day: NaiveDate,
    pub score: Option<Score>,
    pub temperature_deviation: Option<CelsiusDelta>,
    pub temperature_trend_deviation: Option<CelsiusDelta>,
    /// Only the contributors Oura reported.
    pub contributors: Vec<(ReadinessContributor, Score)>,
}

// Built from Oura API documents.

impl TryFrom<&DailyReadinessDocument> for Readiness {
    type Error = InvalidValue;

    fn try_from(document: &DailyReadinessDocument) -> Result<Readiness, InvalidValue> {
        let values = &document.contributors;
        Ok(Readiness {
            day: storable_day(document.day)?,
            score: document.score.map(Score::try_from).transpose()?,
            temperature_deviation: document.temperature_deviation.map(CelsiusDelta),
            temperature_trend_deviation: document.temperature_trend_deviation.map(CelsiusDelta),
            contributors: contributors([
                (
                    ReadinessContributor::ActivityBalance,
                    values.activity_balance,
                ),
                (
                    ReadinessContributor::BodyTemperature,
                    values.body_temperature,
                ),
                (ReadinessContributor::HrvBalance, values.hrv_balance),
                (
                    ReadinessContributor::PreviousDayActivity,
                    values.previous_day_activity,
                ),
                (ReadinessContributor::PreviousNight, values.previous_night),
                (ReadinessContributor::RecoveryIndex, values.recovery_index),
                (
                    ReadinessContributor::RestingHeartRate,
                    values.resting_heart_rate,
                ),
                (ReadinessContributor::SleepBalance, values.sleep_balance),
                (
                    ReadinessContributor::SleepRegularity,
                    values.sleep_regularity,
                ),
            ])?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::test_support::{day, score_of};
    use crate::oura::model::readiness::ReadinessContributors;

    #[test]
    fn keeps_only_reported_contributors() {
        let document = DailyReadinessDocument {
            day: day("2024-06-02"),
            score: Some(85),
            temperature_deviation: Some(0.2),
            temperature_trend_deviation: None,
            contributors: ReadinessContributors {
                hrv_balance: Some(80),
                sleep_regularity: Some(70),
                ..ReadinessContributors::default()
            },
        };

        let readiness = Readiness::try_from(&document).unwrap();

        assert_eq!(readiness.score, Some(score_of(85.0)));
        assert_eq!(
            readiness.contributors,
            vec![
                (ReadinessContributor::HrvBalance, score_of(80.0)),
                (ReadinessContributor::SleepRegularity, score_of(70.0)),
            ]
        );
    }
}
