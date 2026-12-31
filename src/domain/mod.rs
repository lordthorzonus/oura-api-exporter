//! Oura data as the exporters see it, and how it is built from Oura's API documents (the
//! `TryFrom` impls at the bottom of each file, with shared helpers in [`convert`]). The API types in
//! `crate::oura::model` know nothing of this module.
//!
//! Values carry units from [`units`]. Daily values are keyed by Oura's `day`, a date in
//! the person's local time; exporters decide how to place a day on a timeline.

pub mod activity;
pub mod bedtime;
pub mod convert;
pub mod heart;
pub mod readiness;
pub mod ring;
pub mod sleep;
pub mod spo2;
pub mod stress;
pub mod units;

use activity::{Activity, ActivityClass, MetSample};
use bedtime::SleepTime;
use heart::{CardiovascularAge, HeartRate, Hrv, Vo2Max};
use readiness::Readiness;
use ring::RingBattery;
use sleep::{DailySleep, Sleep, SleepPhase};
use spo2::Spo2;
use stress::{Resilience, Stress};

/// Everything fetched for one person in one poll window.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct OuraBatch {
    pub heart_rates: Vec<HeartRate>,
    pub hrvs: Vec<Hrv>,
    pub sleeps: Vec<Sleep>,
    pub sleep_phases: Vec<SleepPhase>,
    pub daily_sleeps: Vec<DailySleep>,
    pub readiness: Vec<Readiness>,
    pub activities: Vec<Activity>,
    pub mets: Vec<MetSample>,
    pub activity_classes: Vec<ActivityClass>,
    pub stress: Vec<Stress>,
    pub spo2: Vec<Spo2>,
    pub resilience: Vec<Resilience>,
    pub cardiovascular_ages: Vec<CardiovascularAge>,
    pub vo2_maxes: Vec<Vo2Max>,
    pub sleep_times: Vec<SleepTime>,
    pub ring_batteries: Vec<RingBattery>,
}

impl OuraBatch {
    /// The number of values of every type.
    pub fn len(&self) -> usize {
        // No `..`: a new field fails to compile here until it is counted.
        let OuraBatch {
            heart_rates,
            hrvs,
            sleeps,
            sleep_phases,
            daily_sleeps,
            readiness,
            activities,
            mets,
            activity_classes,
            stress,
            spo2,
            resilience,
            cardiovascular_ages,
            vo2_maxes,
            sleep_times,
            ring_batteries,
        } = self;
        [
            heart_rates.len(),
            hrvs.len(),
            sleeps.len(),
            sleep_phases.len(),
            daily_sleeps.len(),
            readiness.len(),
            activities.len(),
            mets.len(),
            activity_classes.len(),
            stress.len(),
            spo2.len(),
            resilience.len(),
            cardiovascular_ages.len(),
            vo2_maxes.len(),
            sleep_times.len(),
            ring_batteries.len(),
        ]
        .into_iter()
        .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::activity::ActivityContributor;
    use super::bedtime::{SleepTimeRecommendation, SleepTimeStatus};
    use super::heart::HeartRateSource;
    use super::readiness::ReadinessContributor;
    use super::sleep::{SleepScoreContributor, SleepType};
    use super::stress::{ResilienceContributor, ResilienceLevel, StressSummary};

    /// `position` matches every variant, so a new variant fails to compile here until it
    /// is placed; the assertion then fails until it is added to `ALL`.
    fn assert_all<T: Copy>(all: &[T], count: usize, position: fn(T) -> Option<usize>) {
        let positions: Vec<_> = all.iter().map(|value| position(*value)).collect();
        let expected: Vec<_> = (0..count).map(Some).collect();
        assert_eq!(positions, expected);
    }

    #[test]
    fn oura_values_decode_to_the_variant_with_that_name() {
        for value in HeartRateSource::ALL {
            assert_eq!(HeartRateSource::from(value.as_str()), value);
        }
        for value in SleepTimeRecommendation::ALL {
            assert_eq!(SleepTimeRecommendation::from(value.as_str()), value);
        }
        for value in SleepTimeStatus::ALL {
            assert_eq!(SleepTimeStatus::from(value.as_str()), value);
        }
        for value in StressSummary::ALL {
            assert_eq!(StressSummary::from(value.as_str()), value);
        }
        for value in ResilienceLevel::ALL {
            assert_eq!(ResilienceLevel::from(value.as_str()), value);
        }
        for value in [
            SleepType::Deleted,
            SleepType::Sleep,
            SleepType::LongSleep,
            SleepType::LateNap,
            SleepType::Rest,
        ] {
            assert_eq!(SleepType::from(value.as_str()), value);
        }
    }

    #[test]
    fn values_added_to_the_api_later_are_unknown() {
        assert_eq!(
            HeartRateSource::from("something_new"),
            HeartRateSource::Unknown
        );
        assert_eq!(SleepType::from("something_new"), SleepType::Unknown);
    }

    #[test]
    fn all_lists_every_known_variant_in_order() {
        assert_all(&HeartRateSource::ALL, 6, |value| match value {
            HeartRateSource::Awake => Some(0),
            HeartRateSource::Workout => Some(1),
            HeartRateSource::Rest => Some(2),
            HeartRateSource::Sleep => Some(3),
            HeartRateSource::Live => Some(4),
            HeartRateSource::Session => Some(5),
            HeartRateSource::Unknown => None,
        });
        assert_all(&SleepScoreContributor::ALL, 7, |value| match value {
            SleepScoreContributor::DeepSleep => Some(0),
            SleepScoreContributor::Efficiency => Some(1),
            SleepScoreContributor::Latency => Some(2),
            SleepScoreContributor::RemSleep => Some(3),
            SleepScoreContributor::Restfulness => Some(4),
            SleepScoreContributor::Timing => Some(5),
            SleepScoreContributor::TotalSleep => Some(6),
        });
        assert_all(&ReadinessContributor::ALL, 9, |value| match value {
            ReadinessContributor::ActivityBalance => Some(0),
            ReadinessContributor::BodyTemperature => Some(1),
            ReadinessContributor::HrvBalance => Some(2),
            ReadinessContributor::PreviousDayActivity => Some(3),
            ReadinessContributor::PreviousNight => Some(4),
            ReadinessContributor::RecoveryIndex => Some(5),
            ReadinessContributor::RestingHeartRate => Some(6),
            ReadinessContributor::SleepBalance => Some(7),
            ReadinessContributor::SleepRegularity => Some(8),
        });
        assert_all(&ActivityContributor::ALL, 6, |value| match value {
            ActivityContributor::MeetDailyTargets => Some(0),
            ActivityContributor::MoveEveryHour => Some(1),
            ActivityContributor::RecoveryTime => Some(2),
            ActivityContributor::StayActive => Some(3),
            ActivityContributor::TrainingFrequency => Some(4),
            ActivityContributor::TrainingVolume => Some(5),
        });
        assert_all(&StressSummary::ALL, 3, |value| match value {
            StressSummary::Restored => Some(0),
            StressSummary::Normal => Some(1),
            StressSummary::Stressful => Some(2),
            StressSummary::Unknown => None,
        });
        assert_all(&ResilienceLevel::ALL, 5, |value| match value {
            ResilienceLevel::Limited => Some(0),
            ResilienceLevel::Adequate => Some(1),
            ResilienceLevel::Solid => Some(2),
            ResilienceLevel::Strong => Some(3),
            ResilienceLevel::Exceptional => Some(4),
            ResilienceLevel::Unknown => None,
        });
        assert_all(&ResilienceContributor::ALL, 3, |value| match value {
            ResilienceContributor::SleepRecovery => Some(0),
            ResilienceContributor::DaytimeRecovery => Some(1),
            ResilienceContributor::Stress => Some(2),
        });
        assert_all(&SleepTimeRecommendation::ALL, 6, |value| match value {
            SleepTimeRecommendation::ImproveEfficiency => Some(0),
            SleepTimeRecommendation::EarlierBedtime => Some(1),
            SleepTimeRecommendation::LaterBedtime => Some(2),
            SleepTimeRecommendation::EarlierWakeUpTime => Some(3),
            SleepTimeRecommendation::LaterWakeUpTime => Some(4),
            SleepTimeRecommendation::FollowOptimalBedtime => Some(5),
            SleepTimeRecommendation::Unknown => None,
        });
        assert_all(&SleepTimeStatus::ALL, 5, |value| match value {
            SleepTimeStatus::NotEnoughNights => Some(0),
            SleepTimeStatus::NotEnoughRecentNights => Some(1),
            SleepTimeStatus::BadSleepQuality => Some(2),
            SleepTimeStatus::OnlyRecommendedFound => Some(3),
            SleepTimeStatus::OptimalFound => Some(4),
            SleepTimeStatus::Unknown => None,
        });
    }
}
