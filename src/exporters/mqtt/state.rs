//! State and availability messages.

use serde_json::{Map, Value};

use super::MqttMessage;
use super::groups::{GroupVisitor, Latest};
use super::sensor::Group;
use super::topics::Topics;
use crate::config::{Person, PersonId};

/// One retained message per group that has a value. Groups without one keep their last
/// retained state.
pub fn states(person: &Person, topics: &Topics, latest: &Latest<'_>) -> Vec<MqttMessage> {
    let mut collector = States {
        person,
        topics,
        messages: Vec::new(),
    };
    latest.visit(&mut collector);
    collector.messages
}

struct States<'a> {
    person: &'a Person,
    topics: &'a Topics,
    messages: Vec<MqttMessage>,
}

impl GroupVisitor for States<'_> {
    fn group<T: Group>(&mut self, value: Option<&T>) {
        let Some(value) = value else { return };
        self.messages.push(MqttMessage {
            topic: self.topics.state(&self.person.id, T::NAME),
            payload: Value::Object(state(self.person, value)).to_string(),
            retain: true,
        });
    }
}

fn state<T: Group>(person: &Person, value: &T) -> Map<String, Value> {
    let mut state = Map::new();
    state.insert(T::OBSERVED.key().to_owned(), Value::from(value.observed()));
    for sensor in T::sensors(person) {
        let value = sensor.state(value);
        state.insert(sensor.key, value);
    }
    state
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Online,
    Offline,
}

impl Availability {
    fn payload(self) -> &'static str {
        match self {
            Availability::Online => "online",
            Availability::Offline => "offline",
        }
    }
}

pub fn person_availability(
    person: &PersonId,
    topics: &Topics,
    availability: Availability,
) -> MqttMessage {
    MqttMessage {
        topic: topics.availability(person),
        payload: availability.payload().to_owned(),
        retain: true,
    }
}

pub fn exporter_status(topics: &Topics, availability: Availability) -> MqttMessage {
    MqttMessage {
        topic: topics.exporter_status(),
        payload: availability.payload().to_owned(),
        retain: true,
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
    use serde_json::json;

    use super::*;
    use crate::domain::OuraBatch;
    use crate::domain::bedtime::{BedtimeWindow, SleepTime, SleepTimeStatus};
    use crate::domain::readiness::{Readiness, ReadinessContributor};
    use crate::domain::ring::RingBattery;
    use crate::domain::units::{Percent, Score};

    fn person() -> Person {
        Person {
            id: PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        }
    }

    fn topics() -> Topics {
        Topics::new("homeassistant", "oura")
    }

    fn day(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn utc(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().to_utc()
    }

    fn readiness(on: &str, score: f64) -> Readiness {
        Readiness {
            day: day(on),
            score: Score::try_from(score).ok(),
            temperature_deviation: None,
            temperature_trend_deviation: None,
            contributors: vec![(
                ReadinessContributor::HrvBalance,
                Score::try_from(80.0).unwrap(),
            )],
        }
    }

    fn payload(message: &MqttMessage) -> Value {
        serde_json::from_str(&message.payload).unwrap()
    }

    #[test]
    fn only_groups_with_a_value_get_a_message_and_the_newest_day_wins() {
        let batch = OuraBatch {
            readiness: vec![readiness("2024-06-02", 85.0), readiness("2024-06-01", 60.0)],
            ..OuraBatch::default()
        };

        let messages = states(&person(), &topics(), &Latest::from(&batch));

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].topic, "oura/alice/readiness");
        assert!(messages[0].retain);
        let state = payload(&messages[0]);
        assert_eq!(state["day"], "2024-06-02");
        assert_eq!(state["readiness_score"], json!(85.0));
        assert_eq!(state["readiness_hrv_balance"], json!(80.0));
        // Not reported, so unknown in Home Assistant rather than missing from the template.
        assert_eq!(state["readiness_sleep_balance"], Value::Null);
    }

    #[test]
    fn bedtime_window_is_placed_at_local_midnight() {
        let batch = OuraBatch {
            sleep_times: vec![SleepTime {
                day: day("2024-06-02"),
                window: Some(BedtimeWindow {
                    start_offset: TimeDelta::hours(-1),
                    end_offset: TimeDelta::minutes(15),
                }),
                recommendation: None,
                status: Some(SleepTimeStatus::OptimalFound),
            }],
            ..OuraBatch::default()
        };

        let messages = states(&person(), &topics(), &Latest::from(&batch));

        assert_eq!(
            payload(&messages[0]),
            json!({
                "day": "2024-06-02",
                "recommended_bedtime_start": "2024-06-01T20:00:00Z",
                "recommended_bedtime_end": "2024-06-01T21:15:00Z",
                "bedtime_status": "optimal_found",
                "bedtime_recommendation": null,
            })
        );
    }

    #[test]
    fn ring_battery_uses_on_and_off_for_binary_sensors() {
        let batch = OuraBatch {
            ring_batteries: vec![RingBattery {
                timestamp: utc("2024-06-02T10:00:00Z"),
                level: Percent::try_from(67.0).unwrap(),
                charging: Some(false),
                in_charger: None,
            }],
            ..OuraBatch::default()
        };

        let messages = states(&person(), &topics(), &Latest::from(&batch));

        assert_eq!(
            payload(&messages[0]),
            json!({
                "measured_at": "2024-06-02T10:00:00Z",
                "ring_battery": 67.0,
                "ring_charging": "OFF",
                "ring_in_charger": null,
            })
        );
    }
}
