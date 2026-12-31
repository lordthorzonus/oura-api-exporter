//! The entities each domain type shows in Home Assistant, one file per domain topic.

mod activity;
mod bedtime;
mod heart;
mod readiness;
mod ring;
mod sleep;
mod spo2;
mod stress;

use super::sensor::Group;
use crate::domain::OuraBatch;
use crate::domain::activity::Activity;
use crate::domain::bedtime::SleepTime;
use crate::domain::heart::{CardiovascularAge, HeartRate, Hrv, Vo2Max};
use crate::domain::readiness::Readiness;
use crate::domain::ring::RingBattery;
use crate::domain::sleep::{DailySleep, Sleep, SleepType};
use crate::domain::spo2::Spo2;
use crate::domain::stress::{Resilience, Stress};

/// Visits every group, with its newest value when there is one.
pub trait GroupVisitor {
    fn group<T: Group>(&mut self, value: Option<&T>);
}

/// The newest value of each type Home Assistant shows. Home Assistant shows current values;
/// the history is in VictoriaMetrics.
#[derive(Debug, Default)]
pub struct Latest<'a> {
    pub heart_rate: Option<&'a HeartRate>,
    pub hrv: Option<&'a Hrv>,
    pub sleep: Option<&'a Sleep>,
    pub daily_sleep: Option<&'a DailySleep>,
    pub readiness: Option<&'a Readiness>,
    pub activity: Option<&'a Activity>,
    pub stress: Option<&'a Stress>,
    pub spo2: Option<&'a Spo2>,
    pub resilience: Option<&'a Resilience>,
    pub cardiovascular_age: Option<&'a CardiovascularAge>,
    pub vo2_max: Option<&'a Vo2Max>,
    pub sleep_time: Option<&'a SleepTime>,
    pub ring_battery: Option<&'a RingBattery>,
}

impl<'a> From<&'a OuraBatch> for Latest<'a> {
    fn from(batch: &'a OuraBatch) -> Latest<'a> {
        // No `..`: a new field in OuraBatch fails to compile here until MQTT decides on it.
        let OuraBatch {
            heart_rates,
            hrvs,
            sleeps,
            // Series without a meaningful current value.
            sleep_phases: _,
            mets: _,
            activity_classes: _,
            daily_sleeps,
            readiness,
            activities,
            stress,
            spo2,
            resilience,
            cardiovascular_ages,
            vo2_maxes,
            sleep_times,
            ring_batteries,
        } = batch;

        Latest {
            heart_rate: heart_rates.iter().max_by_key(|value| value.timestamp),
            hrv: hrvs.iter().max_by_key(|value| value.timestamp),
            // Naps would replace the night's numbers, so only the main sleep counts.
            sleep: sleeps
                .iter()
                .filter(|sleep| sleep.sleep_type == SleepType::LongSleep)
                .max_by_key(|sleep| sleep.bedtime_end),
            daily_sleep: daily_sleeps.iter().max_by_key(|value| value.day),
            readiness: readiness.iter().max_by_key(|value| value.day),
            activity: activities.iter().max_by_key(|value| value.day),
            stress: stress.iter().max_by_key(|value| value.day),
            spo2: spo2.iter().max_by_key(|value| value.day),
            resilience: resilience.iter().max_by_key(|value| value.day),
            cardiovascular_age: cardiovascular_ages.iter().max_by_key(|value| value.day),
            vo2_max: vo2_maxes.iter().max_by_key(|value| value.timestamp),
            sleep_time: sleep_times.iter().max_by_key(|value| value.day),
            ring_battery: ring_batteries.iter().max_by_key(|value| value.timestamp),
        }
    }
}

impl Latest<'_> {
    /// The one list of groups: discovery visits it without values, state with them.
    pub fn visit(&self, visitor: &mut impl GroupVisitor) {
        let Latest {
            heart_rate,
            hrv,
            sleep,
            daily_sleep,
            readiness,
            activity,
            stress,
            spo2,
            resilience,
            cardiovascular_age,
            vo2_max,
            sleep_time,
            ring_battery,
        } = self;

        visitor.group(*readiness);
        visitor.group(*daily_sleep);
        visitor.group(*sleep);
        visitor.group(*sleep_time);
        visitor.group(*activity);
        visitor.group(*stress);
        visitor.group(*resilience);
        visitor.group(*spo2);
        visitor.group(*heart_rate);
        visitor.group(*hrv);
        visitor.group(*cardiovascular_age);
        visitor.group(*vo2_max);
        visitor.group(*ring_battery);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::config::{Person, PersonId};

    /// Collects each group's name, attribute key and sensor keys.
    #[derive(Default)]
    struct Keys(Vec<(&'static str, &'static str, Vec<String>)>);

    impl GroupVisitor for Keys {
        fn group<T: Group>(&mut self, _: Option<&T>) {
            let person = Person {
                id: PersonId::parse("alice").unwrap(),
                name: "Alice".to_owned(),
                timezone: chrono_tz::Europe::Helsinki,
            };
            let keys = T::sensors(&person)
                .into_iter()
                .map(|sensor| sensor.key)
                .collect();
            self.0.push((T::NAME, T::OBSERVED.key(), keys));
        }
    }

    fn keys() -> Keys {
        let mut keys = Keys::default();
        Latest::default().visit(&mut keys);
        keys
    }

    #[test]
    fn group_names_are_unique() {
        let keys = keys();
        let names: BTreeSet<_> = keys.0.iter().map(|(name, _, _)| name).collect();
        assert_eq!(names.len(), keys.0.len());
    }

    /// Keys are entity ids, so they must be unique across groups, and must not hide the
    /// group's `day` or `measured_at` attribute in the state JSON.
    #[test]
    fn sensor_keys_are_unique_across_groups() {
        let keys = keys();
        let all: Vec<&String> = keys.0.iter().flat_map(|(_, _, sensors)| sensors).collect();
        let unique: BTreeSet<_> = all.iter().collect();
        assert_eq!(unique.len(), all.len());

        for (name, observed, sensors) in &keys.0 {
            assert!(
                !sensors.iter().any(|key| key == observed),
                "{name} has a sensor named like its {observed} attribute"
            );
        }
    }
}
