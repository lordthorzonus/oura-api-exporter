//! Sleep periods, their phases and the daily sleep score.

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};

use super::convert::{
    InvalidValue, contributors, expand_codes, expand_sample, seconds, storable, storable_day,
};
use super::heart::{HeartRate, HeartRateSource, Hrv};
use super::units::{BeatsPerMinute, BreathsPerMinute, Milliseconds, Percent, Score};
use crate::oura::model::sleep::{DailySleepDocument, SleepDocument};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepType {
    Deleted,
    Sleep,
    LongSleep,
    LateNap,
    /// A period Oura detected and the user rejected as sleep.
    Rest,
    Unknown,
}

impl SleepType {
    pub fn as_str(self) -> &'static str {
        match self {
            SleepType::Deleted => "deleted",
            SleepType::Sleep => "sleep",
            SleepType::LongSleep => "long_sleep",
            SleepType::LateNap => "late_nap",
            SleepType::Rest => "rest",
            SleepType::Unknown => "unknown",
        }
    }

    /// Periods the user deleted or rejected are not sleep, so they are never exported.
    pub fn is_removed(self) -> bool {
        matches!(self, SleepType::Deleted | SleepType::Rest)
    }
}

/// Summary of one sleep period.
#[derive(Debug, Clone, PartialEq)]
pub struct Sleep {
    pub sleep_type: SleepType,
    pub day: NaiveDate,
    pub bedtime_start: DateTime<Utc>,
    pub bedtime_end: DateTime<Utc>,
    pub total_sleep: Option<TimeDelta>,
    pub deep_sleep: Option<TimeDelta>,
    pub light_sleep: Option<TimeDelta>,
    pub rem_sleep: Option<TimeDelta>,
    pub awake: Option<TimeDelta>,
    pub time_in_bed: TimeDelta,
    /// Time it took to fall asleep.
    pub latency: Option<TimeDelta>,
    pub efficiency: Option<Percent>,
    pub average_breath: Option<BreathsPerMinute>,
    pub average_heart_rate: Option<BeatsPerMinute>,
    pub average_hrv: Option<Milliseconds>,
    pub lowest_heart_rate: Option<BeatsPerMinute>,
    pub restless_periods: Option<i64>,
    /// Score points this period added to the day's readiness.
    pub readiness_score_delta: Option<i64>,
    /// Score points this period added to the day's sleep score.
    pub sleep_score_delta: Option<i64>,
    pub low_battery_alert: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepStage {
    Deep,
    Light,
    Rem,
    Awake,
}

impl SleepStage {
    /// Oura's own encoding in `sleep_phase_5_min`.
    pub fn level(self) -> i64 {
        match self {
            SleepStage::Deep => 1,
            SleepStage::Light => 2,
            SleepStage::Rem => 3,
            SleepStage::Awake => 4,
        }
    }
}

/// The sleep stage for one 5-minute slot.
#[derive(Debug, Clone, PartialEq)]
pub struct SleepPhase {
    pub timestamp: DateTime<Utc>,
    pub stage: SleepStage,
    pub sleep_type: SleepType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepScoreContributor {
    DeepSleep,
    Efficiency,
    Latency,
    RemSleep,
    Restfulness,
    Timing,
    TotalSleep,
}

impl SleepScoreContributor {
    /// Every known value.
    pub const ALL: [SleepScoreContributor; 7] = [
        SleepScoreContributor::DeepSleep,
        SleepScoreContributor::Efficiency,
        SleepScoreContributor::Latency,
        SleepScoreContributor::RemSleep,
        SleepScoreContributor::Restfulness,
        SleepScoreContributor::Timing,
        SleepScoreContributor::TotalSleep,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SleepScoreContributor::DeepSleep => "deep_sleep",
            SleepScoreContributor::Efficiency => "efficiency",
            SleepScoreContributor::Latency => "latency",
            SleepScoreContributor::RemSleep => "rem_sleep",
            SleepScoreContributor::Restfulness => "restfulness",
            SleepScoreContributor::Timing => "timing",
            SleepScoreContributor::TotalSleep => "total_sleep",
        }
    }
}

/// The day's sleep score, as shown in the Oura app.
#[derive(Debug, Clone, PartialEq)]
pub struct DailySleep {
    pub day: NaiveDate,
    pub score: Option<Score>,
    /// Only the contributors Oura reported.
    pub contributors: Vec<(SleepScoreContributor, Score)>,
}

// Built from Oura API documents.

impl From<&str> for SleepType {
    fn from(value: &str) -> SleepType {
        match value {
            "deleted" => SleepType::Deleted,
            "sleep" => SleepType::Sleep,
            "long_sleep" => SleepType::LongSleep,
            "late_nap" => SleepType::LateNap,
            "rest" => SleepType::Rest,
            _ => SleepType::Unknown,
        }
    }
}

/// Everything one sleep document contains.
#[derive(Debug, PartialEq)]
pub(crate) struct SleepParts {
    pub sleep: Sleep,
    pub heart_rates: Vec<HeartRate>,
    pub hrvs: Vec<Hrv>,
    pub sleep_phases: Vec<SleepPhase>,
}

/// Converts any period, including ones the user removed; `OuraBatch::from_oura`
/// leaves those out first.
impl TryFrom<&SleepDocument> for SleepParts {
    type Error = InvalidValue;

    fn try_from(document: &SleepDocument) -> Result<SleepParts, InvalidValue> {
        let sleep_type = document
            .sleep_type
            .as_deref()
            .map(SleepType::from)
            .unwrap_or(SleepType::Unknown);

        Ok(SleepParts {
            sleep: summary(document, sleep_type)?,
            heart_rates: heart_rates(document)?,
            hrvs: hrvs(document)?,
            sleep_phases: sleep_phases(document, sleep_type)?,
        })
    }
}

/// Heart rate during the period, every 5 minutes.
fn heart_rates(document: &SleepDocument) -> Result<Vec<HeartRate>, InvalidValue> {
    let Some(sample) = &document.heart_rate else {
        return Ok(Vec::new());
    };
    Ok(expand_sample(sample)?
        .into_iter()
        .map(|(timestamp, bpm)| HeartRate {
            timestamp,
            bpm: BeatsPerMinute(bpm),
            source: HeartRateSource::Sleep,
        })
        .collect())
}

/// HRV during the period, every 5 minutes.
fn hrvs(document: &SleepDocument) -> Result<Vec<Hrv>, InvalidValue> {
    let Some(sample) = &document.hrv else {
        return Ok(Vec::new());
    };
    Ok(expand_sample(sample)?
        .into_iter()
        .map(|(timestamp, ms)| Hrv {
            timestamp,
            hrv: Milliseconds(ms),
        })
        .collect())
}

/// The sleep stage of each 5 minutes, from bedtime on.
fn sleep_phases(
    document: &SleepDocument,
    sleep_type: SleepType,
) -> Result<Vec<SleepPhase>, InvalidValue> {
    let Some(codes) = &document.sleep_phase_5_min else {
        return Ok(Vec::new());
    };
    Ok(expand_codes(codes, document.bedtime_start.to_utc())?
        .into_iter()
        .map(|(timestamp, stage)| SleepPhase {
            timestamp,
            stage,
            sleep_type,
        })
        .collect())
}

fn summary(document: &SleepDocument, sleep_type: SleepType) -> Result<Sleep, InvalidValue> {
    Ok(Sleep {
        sleep_type,
        day: storable_day(document.day)?,
        bedtime_start: storable(document.bedtime_start.to_utc())?,
        bedtime_end: storable(document.bedtime_end.to_utc())?,
        total_sleep: document.total_sleep_duration.map(seconds).transpose()?,
        deep_sleep: document.deep_sleep_duration.map(seconds).transpose()?,
        light_sleep: document.light_sleep_duration.map(seconds).transpose()?,
        rem_sleep: document.rem_sleep_duration.map(seconds).transpose()?,
        awake: document.awake_time.map(seconds).transpose()?,
        time_in_bed: seconds(document.time_in_bed)?,
        latency: document.latency.map(seconds).transpose()?,
        efficiency: document.efficiency.map(Percent::try_from).transpose()?,
        average_breath: document.average_breath.map(BreathsPerMinute),
        average_heart_rate: document.average_heart_rate.map(BeatsPerMinute),
        average_hrv: document
            .average_hrv
            .map(Milliseconds::try_from)
            .transpose()?,
        lowest_heart_rate: document
            .lowest_heart_rate
            .map(BeatsPerMinute::try_from)
            .transpose()?,
        restless_periods: document.restless_periods,
        readiness_score_delta: document.readiness_score_delta,
        sleep_score_delta: document.sleep_score_delta,
        low_battery_alert: document.low_battery_alert,
    })
}

impl TryFrom<char> for SleepStage {
    type Error = InvalidValue;

    fn try_from(code: char) -> Result<SleepStage, InvalidValue> {
        match code {
            '1' => Ok(SleepStage::Deep),
            '2' => Ok(SleepStage::Light),
            '3' => Ok(SleepStage::Rem),
            '4' => Ok(SleepStage::Awake),
            _ => Err(InvalidValue::UnknownCode(code)),
        }
    }
}

impl TryFrom<&DailySleepDocument> for DailySleep {
    type Error = InvalidValue;

    fn try_from(document: &DailySleepDocument) -> Result<DailySleep, InvalidValue> {
        let values = &document.contributors;
        Ok(DailySleep {
            day: storable_day(document.day)?,
            score: document.score.map(Score::try_from).transpose()?,
            contributors: contributors([
                (SleepScoreContributor::DeepSleep, values.deep_sleep),
                (SleepScoreContributor::Efficiency, values.efficiency),
                (SleepScoreContributor::Latency, values.latency),
                (SleepScoreContributor::RemSleep, values.rem_sleep),
                (SleepScoreContributor::Restfulness, values.restfulness),
                (SleepScoreContributor::Timing, values.timing),
                (SleepScoreContributor::TotalSleep, values.total_sleep),
            ])?,
        })
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::domain::convert::test_support::{day, local, score_of, utc};
    use crate::domain::units::OutOfRange;
    use crate::oura::model::OuraResponses;
    use crate::oura::model::Sample;
    use crate::oura::model::sleep::SleepScoreContributors;

    fn fixture() -> SleepDocument {
        SleepDocument {
            id: "sleep-1".to_owned(),
            average_breath: Some(14.5),
            average_heart_rate: Some(52.1),
            average_hrv: Some(60),
            awake_time: Some(1800),
            bedtime_end: local("2024-06-02T07:00:00+03:00"),
            bedtime_start: local("2024-06-01T23:00:00+03:00"),
            day: day("2024-06-02"),
            deep_sleep_duration: Some(5400),
            efficiency: Some(90),
            heart_rate: None,
            hrv: None,
            latency: Some(600),
            light_sleep_duration: Some(14400),
            low_battery_alert: false,
            lowest_heart_rate: Some(45),
            readiness_score_delta: None,
            rem_sleep_duration: Some(7200),
            restless_periods: Some(200),
            sleep_phase_5_min: None,
            sleep_score_delta: None,
            time_in_bed: 28800,
            total_sleep_duration: Some(27000),
            sleep_type: Some("long_sleep".to_owned()),
        }
    }

    #[test]
    fn expands_heart_rate_and_hrv_samples_skipping_nulls() {
        let document = SleepDocument {
            heart_rate: Some(Sample {
                interval: 300.0,
                items: vec![Some(50.0), None, Some(52.0)],
                timestamp: local("2024-06-01T23:00:00+03:00"),
            }),
            hrv: Some(Sample {
                interval: 300.0,
                items: vec![None, Some(70.0)],
                timestamp: local("2024-06-01T23:00:00+03:00"),
            }),
            ..fixture()
        };

        let parts = SleepParts::try_from(&document).unwrap();

        assert_eq!(
            parts.heart_rates,
            vec![
                HeartRate {
                    timestamp: utc("2024-06-01T20:00:00Z"),
                    bpm: BeatsPerMinute(50.0),
                    source: HeartRateSource::Sleep,
                },
                HeartRate {
                    timestamp: utc("2024-06-01T20:10:00Z"),
                    bpm: BeatsPerMinute(52.0),
                    source: HeartRateSource::Sleep,
                },
            ]
        );
        assert_eq!(
            parts.hrvs,
            vec![Hrv {
                timestamp: utc("2024-06-01T20:05:00Z"),
                hrv: Milliseconds(70.0),
            }]
        );
    }

    #[test]
    fn rejects_zero_sample_interval() {
        let document = SleepDocument {
            hrv: Some(Sample {
                interval: 0.0,
                items: vec![Some(70.0)],
                timestamp: local("2024-06-01T23:00:00+03:00"),
            }),
            ..fixture()
        };

        assert_eq!(
            SleepParts::try_from(&document),
            Err(InvalidValue::InvalidSampleInterval(0.0))
        );
    }

    #[test]
    fn sleep_phases_start_at_bedtime_in_five_minute_steps() {
        let document = SleepDocument {
            sleep_phase_5_min: Some("1234".to_owned()),
            ..fixture()
        };

        let phases = SleepParts::try_from(&document).unwrap().sleep_phases;

        let stages: Vec<_> = phases.iter().map(|phase| phase.stage).collect();
        assert_eq!(
            stages,
            vec![
                SleepStage::Deep,
                SleepStage::Light,
                SleepStage::Rem,
                SleepStage::Awake
            ]
        );
        assert_eq!(phases[0].timestamp, utc("2024-06-01T20:00:00Z"));
        assert_eq!(phases[3].timestamp, utc("2024-06-01T20:15:00Z"));
    }

    #[test]
    fn unknown_sleep_phase_code_is_an_error() {
        let document = SleepDocument {
            sleep_phase_5_min: Some("12x".to_owned()),
            ..fixture()
        };

        assert_eq!(
            SleepParts::try_from(&document),
            Err(InvalidValue::UnknownCode('x'))
        );
    }

    #[test]
    fn summary_gets_units() {
        let sleep = SleepParts::try_from(&fixture()).unwrap().sleep;

        assert_eq!(sleep.time_in_bed, TimeDelta::hours(8));
        assert_eq!(sleep.efficiency.map(Percent::get), Some(90.0));
        assert_eq!(sleep.lowest_heart_rate, Some(BeatsPerMinute(45.0)));
        assert_eq!(sleep.average_hrv, Some(Milliseconds(60.0)));
    }

    #[test]
    fn out_of_range_values_are_errors() {
        let document = SleepDocument {
            efficiency: Some(101),
            ..fixture()
        };
        assert_eq!(
            SleepParts::try_from(&document),
            Err(InvalidValue::OutOfRange(OutOfRange::new(101)))
        );

        let negative = SleepDocument {
            time_in_bed: -1,
            ..fixture()
        };
        assert!(SleepParts::try_from(&negative).is_err());
    }

    #[test]
    fn batch_leaves_out_deleted_and_rejected_periods() {
        let responses = OuraResponses {
            sleeps: ["deleted", "rest", "long_sleep"]
                .into_iter()
                .map(|sleep_type| SleepDocument {
                    sleep_type: Some(sleep_type.to_owned()),
                    ..fixture()
                })
                .collect(),
            ..OuraResponses::default()
        };

        let (batch, errors) = crate::domain::OuraBatch::from_oura(&responses);

        assert!(errors.is_empty());
        assert_eq!(batch.sleeps.len(), 1);
        assert_eq!(batch.sleeps[0].sleep_type, SleepType::LongSleep);
    }

    #[test]
    fn daily_sleep_keeps_only_reported_contributors() {
        let document = DailySleepDocument {
            day: day("2024-06-02"),
            score: Some(68),
            contributors: SleepScoreContributors {
                timing: Some(81),
                ..SleepScoreContributors::default()
            },
        };

        assert_eq!(
            DailySleep::try_from(&document),
            Ok(DailySleep {
                day: day("2024-06-02"),
                score: Some(score_of(68.0)),
                contributors: vec![(SleepScoreContributor::Timing, score_of(81.0))],
            })
        );
    }
}
