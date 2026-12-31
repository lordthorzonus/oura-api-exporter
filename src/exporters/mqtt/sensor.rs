//! Home Assistant entities, declared once per domain type. Discovery and state are both
//! generated from the same [`Sensor`] list, so a state key and the template that reads it
//! cannot drift apart.

use chrono::{DateTime, NaiveDate, SecondsFormat, TimeDelta, Utc};
use serde::Serialize;
use serde_json::Value;

use crate::config::Person;
use crate::domain::units::{
    BeatsPerMinute, BreathsPerMinute, CelsiusDelta, EventsPerHour, Kilocalories, MetMinutes,
    MetabolicEquivalent, Meters, MetersPerSecond, MillilitersPerKilogramMinute, Milliseconds,
    Percent, Score, Steps, Years,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SensorDeviceClass {
    Battery,
    Distance,
    Duration,
    Speed,
    Timestamp,
    Enum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BinarySensorDeviceClass {
    BatteryCharging,
    Plug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityCategory {
    Diagnostic,
}

/// What a sensor reports. Each kind allows only the discovery options Home Assistant
/// accepts for it.
#[derive(Debug, Clone, PartialEq)]
pub enum SensorKind {
    /// A number with `state_class: measurement`, so Home Assistant keeps statistics.
    Measurement {
        unit: Option<&'static str>,
        device_class: Option<SensorDeviceClass>,
        precision: Option<u8>,
    },
    Timestamp,
    Enum {
        options: Vec<&'static str>,
    },
    Binary {
        device_class: BinarySensorDeviceClass,
    },
}

type Read<T> = Box<dyn Fn(&T) -> Option<Value>>;

pub struct Sensor<T> {
    /// The state JSON key and the entity's ids, such as `readiness_score` for
    /// `sensor.oura_juuso_readiness_score`. Unique across all groups.
    pub key: String,
    pub name: String,
    pub kind: SensorKind,
    pub icon: Option<&'static str>,
    pub category: Option<EntityCategory>,
    read: Read<T>,
}

impl<T: 'static> Sensor<T> {
    /// Unit, device class and precision come from `U`, so they match the value.
    pub fn measurement<U: HomeAssistantUnit>(
        key: impl Into<String>,
        name: impl Into<String>,
        read: impl Fn(&T) -> Option<U> + 'static,
    ) -> Sensor<T> {
        Sensor::new(
            key,
            name,
            SensorKind::Measurement {
                unit: U::UNIT,
                device_class: U::DEVICE_CLASS,
                precision: U::PRECISION,
            },
            move |value| read(value).map(U::state),
        )
    }

    /// A plain count, such as inactivity alerts.
    pub fn count(
        key: impl Into<String>,
        name: impl Into<String>,
        read: impl Fn(&T) -> Option<i64> + 'static,
    ) -> Sensor<T> {
        Sensor::new(
            key,
            name,
            SensorKind::Measurement {
                unit: None,
                device_class: None,
                precision: Some(0),
            },
            move |value| read(value).map(Value::from),
        )
    }

    pub fn battery(
        key: impl Into<String>,
        name: impl Into<String>,
        read: impl Fn(&T) -> Option<Percent> + 'static,
    ) -> Sensor<T> {
        Sensor::new(
            key,
            name,
            SensorKind::Measurement {
                unit: Percent::UNIT,
                device_class: Some(SensorDeviceClass::Battery),
                precision: Percent::PRECISION,
            },
            move |value| read(value).map(Percent::state),
        )
    }

    pub fn timestamp(
        key: impl Into<String>,
        name: impl Into<String>,
        read: impl Fn(&T) -> Option<DateTime<Utc>> + 'static,
    ) -> Sensor<T> {
        Sensor::new(key, name, SensorKind::Timestamp, move |value| {
            read(value).map(|timestamp| Value::from(rfc3339(timestamp)))
        })
    }

    /// Values Home Assistant does not know, such as `Unknown`, become an unknown state.
    pub fn enumeration<E: HomeAssistantEnum>(
        key: impl Into<String>,
        name: impl Into<String>,
        read: impl Fn(&T) -> Option<E> + 'static,
    ) -> Sensor<T> {
        Sensor::new(
            key,
            name,
            SensorKind::Enum {
                options: E::ALL.iter().map(|value| value.option()).collect(),
            },
            move |value| {
                read(value)
                    .and_then(E::known)
                    .map(|e| Value::from(e.option()))
            },
        )
    }

    pub fn binary(
        key: impl Into<String>,
        name: impl Into<String>,
        device_class: BinarySensorDeviceClass,
        read: impl Fn(&T) -> Option<bool> + 'static,
    ) -> Sensor<T> {
        Sensor::new(
            key,
            name,
            SensorKind::Binary { device_class },
            move |value| read(value).map(|on| Value::from(if on { "ON" } else { "OFF" })),
        )
    }

    /// One sensor per contributor, read from the reported contributors. A contributor
    /// Oura did not report becomes an unknown state.
    pub fn contributors<C>(
        prefix: &'static str,
        all: &[C],
        key: fn(C) -> &'static str,
        name: impl Fn(C) -> String,
        contributors: fn(&T) -> &[(C, Score)],
    ) -> Vec<Sensor<T>>
    where
        C: Copy + PartialEq + 'static,
    {
        all.iter()
            .map(|&contributor| {
                let key = format!("{prefix}_{}", key(contributor));
                Sensor::measurement(key, name(contributor), move |value: &T| {
                    contributors(value)
                        .iter()
                        .find(|(reported, _)| *reported == contributor)
                        .map(|(_, score)| *score)
                })
            })
            .collect()
    }

    pub fn icon(self, icon: &'static str) -> Sensor<T> {
        Sensor {
            icon: Some(icon),
            ..self
        }
    }

    pub fn diagnostic(self) -> Sensor<T> {
        Sensor {
            category: Some(EntityCategory::Diagnostic),
            ..self
        }
    }

    /// The state JSON value. `null` becomes an unknown state in Home Assistant.
    pub fn state(&self, value: &T) -> Value {
        (self.read)(value).unwrap_or(Value::Null)
    }

    fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        kind: SensorKind,
        read: impl Fn(&T) -> Option<Value> + 'static,
    ) -> Sensor<T> {
        Sensor {
            key: key.into(),
            name: name.into(),
            kind,
            icon: None,
            category: None,
            read: Box::new(read),
        }
    }
}

/// What a group's state says it describes, shown as an attribute on every entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observed {
    /// The day Oura assigned, for daily values.
    Day,
    /// When the value was measured.
    MeasuredAt,
}

impl Observed {
    pub fn key(self) -> &'static str {
        match self {
            Observed::Day => "day",
            Observed::MeasuredAt => "measured_at",
        }
    }
}

/// A domain type shown in Home Assistant. Each group has its own retained state topic,
/// so a poll that has no value of this type leaves the last one in place.
pub trait Group: Sized + 'static {
    /// The state topic segment, such as `readiness`.
    const NAME: &'static str;
    const OBSERVED: Observed;

    fn observed(&self) -> String;

    /// The person is passed for values that depend on their time zone.
    fn sensors(person: &Person) -> Vec<Sensor<Self>>;
}

pub fn day(day: NaiveDate) -> String {
    day.to_string()
}

pub fn rfc3339(timestamp: DateTime<Utc>) -> String {
    timestamp.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// How a unit from `domain::units` is shown in Home Assistant.
pub trait HomeAssistantUnit: Copy {
    const UNIT: Option<&'static str>;
    const DEVICE_CLASS: Option<SensorDeviceClass> = None;
    /// Decimals Home Assistant shows by default.
    const PRECISION: Option<u8>;

    fn state(self) -> Value;
}

macro_rules! home_assistant_unit {
    ($unit:ty, $name:expr, $device_class:expr, $precision:expr, |$value:ident| $state:expr) => {
        impl HomeAssistantUnit for $unit {
            const UNIT: Option<&'static str> = $name;
            const DEVICE_CLASS: Option<SensorDeviceClass> = $device_class;
            const PRECISION: Option<u8> = $precision;

            fn state(self) -> Value {
                let $value = self;
                Value::from($state)
            }
        }
    };
}

home_assistant_unit!(Score, None, None, Some(0), |v| v.get());
home_assistant_unit!(Percent, Some("%"), None, Some(0), |v| v.get());
home_assistant_unit!(BeatsPerMinute, Some("bpm"), None, Some(0), |v| v.0);
home_assistant_unit!(Milliseconds, Some("ms"), None, Some(0), |v| v.0);
home_assistant_unit!(BreathsPerMinute, Some("breaths/min"), None, Some(1), |v| v
    .0);
// No temperature device class: Home Assistant would convert a deviation as an absolute
// temperature, so 0.2 °C would become 32.4 °F.
home_assistant_unit!(CelsiusDelta, Some("°C"), None, Some(1), |v| v.0);
home_assistant_unit!(Kilocalories, Some("kcal"), None, Some(0), |v| v.0);
home_assistant_unit!(
    Meters,
    Some("m"),
    Some(SensorDeviceClass::Distance),
    Some(0),
    |v| v.0
);
home_assistant_unit!(Steps, Some("steps"), None, Some(0), |v| v.0);
home_assistant_unit!(MetabolicEquivalent, Some("MET"), None, Some(1), |v| v.0);
home_assistant_unit!(MetMinutes, Some("MET·min"), None, Some(0), |v| v.0);
home_assistant_unit!(
    MillilitersPerKilogramMinute,
    Some("mL/kg/min"),
    None,
    Some(0),
    |v| v.0
);
home_assistant_unit!(
    MetersPerSecond,
    Some("m/s"),
    Some(SensorDeviceClass::Speed),
    Some(1),
    |v| v.0
);
home_assistant_unit!(Years, Some("years"), None, Some(0), |v| v.0);
home_assistant_unit!(EventsPerHour, Some("events/h"), None, Some(0), |v| v.0);

/// Durations are shown in minutes; the duration device class lets the user pick another
/// unit in Home Assistant.
impl HomeAssistantUnit for TimeDelta {
    const UNIT: Option<&'static str> = Some("min");
    const DEVICE_CLASS: Option<SensorDeviceClass> = Some(SensorDeviceClass::Duration);
    const PRECISION: Option<u8> = Some(0);

    fn state(self) -> Value {
        Value::from(self.as_seconds_f64() / 60.0)
    }
}

/// A domain enum shown as an `enum` sensor.
pub trait HomeAssistantEnum: Copy + 'static {
    /// The values Home Assistant accepts, from the domain's `ALL`.
    const ALL: &'static [Self];

    fn option(self) -> &'static str;

    /// `None` for values outside `ALL`, such as `Unknown`.
    fn known(self) -> Option<Self>;
}

macro_rules! home_assistant_enum {
    ($enum:ty) => {
        impl HomeAssistantEnum for $enum {
            const ALL: &'static [Self] = &<$enum>::ALL;

            fn option(self) -> &'static str {
                self.as_str()
            }

            fn known(self) -> Option<Self> {
                <$enum>::ALL.contains(&self).then_some(self)
            }
        }
    };
}

home_assistant_enum!(crate::domain::heart::HeartRateSource);
home_assistant_enum!(crate::domain::stress::StressSummary);
home_assistant_enum!(crate::domain::stress::ResilienceLevel);
home_assistant_enum!(crate::domain::bedtime::SleepTimeStatus);
home_assistant_enum!(crate::domain::bedtime::SleepTimeRecommendation);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::stress::StressSummary;

    struct Example {
        sleep: Option<TimeDelta>,
        summary: StressSummary,
    }

    #[test]
    fn measurement_takes_unit_and_device_class_from_the_value_type() {
        let sensor = Sensor::measurement("total", "Total sleep", |e: &Example| e.sleep);
        let example = Example {
            sleep: Some(TimeDelta::minutes(90)),
            summary: StressSummary::Normal,
        };

        assert_eq!(
            sensor.kind,
            SensorKind::Measurement {
                unit: Some("min"),
                device_class: Some(SensorDeviceClass::Duration),
                precision: Some(0),
            }
        );
        assert_eq!(sensor.state(&example), Value::from(90.0));
    }

    #[test]
    fn missing_values_and_unknown_enum_values_are_null() {
        let duration = Sensor::measurement("total", "Total sleep", |e: &Example| e.sleep);
        let summary =
            Sensor::enumeration("summary", "Stress summary", |e: &Example| Some(e.summary));
        let example = Example {
            sleep: None,
            summary: StressSummary::Unknown,
        };

        assert_eq!(duration.state(&example), Value::Null);
        assert_eq!(summary.state(&example), Value::Null);
        assert_eq!(
            summary.kind,
            SensorKind::Enum {
                options: vec!["restored", "normal", "stressful"]
            }
        );
    }
}
