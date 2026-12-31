//! Home Assistant device discovery: one retained message per person listing all entities.
//! See <https://www.home-assistant.io/integrations/mqtt/#device-discovery-payload>.

use std::collections::BTreeMap;

use serde::Serialize;

use super::MqttMessage;
use super::groups::{GroupVisitor, Latest};
use super::sensor::{
    BinarySensorDeviceClass, EntityCategory, Group, SensorDeviceClass, SensorKind,
};
use super::topics::{Topics, device_id};
use crate::config::Person;
use crate::domain::ring::Ring;

#[derive(Debug, Serialize)]
struct DeviceDiscovery {
    device: Device,
    origin: Origin,
    availability: Vec<Availability>,
    availability_mode: &'static str,
    components: BTreeMap<String, Component>,
}

#[derive(Debug, Serialize)]
struct Device {
    identifiers: Vec<String>,
    name: String,
    manufacturer: &'static str,
    model: String,
    /// The ring's firmware.
    #[serde(skip_serializing_if = "Option::is_none")]
    sw_version: Option<String>,
    /// The ring's design, color and size.
    #[serde(skip_serializing_if = "Option::is_none")]
    hw_version: Option<String>,
}

#[derive(Debug, Serialize)]
struct Origin {
    name: &'static str,
    sw_version: &'static str,
}

#[derive(Debug, Serialize)]
struct Availability {
    topic: String,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Platform {
    Sensor,
    BinarySensor,
}

impl Platform {
    fn as_str(self) -> &'static str {
        match self {
            Platform::Sensor => "sensor",
            Platform::BinarySensor => "binary_sensor",
        }
    }
}

#[derive(Debug, Serialize)]
struct Component {
    platform: Platform,
    unique_id: String,
    default_entity_id: String,
    name: String,
    state_topic: String,
    value_template: String,
    json_attributes_topic: String,
    json_attributes_template: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_class: Option<DeviceClass>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit_of_measurement: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state_class: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    suggested_display_precision: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Vec<&'static str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entity_category: Option<EntityCategory>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum DeviceClass {
    Sensor(SensorDeviceClass),
    BinarySensor(BinarySensorDeviceClass),
}

/// The person's discovery message, built from every group's sensors. The device shows the
/// person's ring once it is known.
#[expect(
    clippy::expect_used,
    reason = "the payload has only strings, numbers and string-keyed maps"
)]
pub fn discovery(person: &Person, ring: Option<&Ring>, topics: &Topics) -> MqttMessage {
    let mut collector = Components {
        person,
        topics,
        components: BTreeMap::new(),
    };
    Latest::default().visit(&mut collector);

    let payload = DeviceDiscovery {
        device: Device {
            identifiers: vec![device_id(&person.id)],
            name: format!("Oura {}", person.name),
            manufacturer: "Oura",
            model: ring.map_or_else(|| "Oura Ring".to_owned(), Ring::model),
            sw_version: ring.and_then(|ring| ring.firmware_version.clone()),
            hw_version: ring.and_then(Ring::appearance),
        },
        origin: Origin {
            name: env!("CARGO_PKG_NAME"),
            sw_version: env!("CARGO_PKG_VERSION"),
        },
        availability: vec![
            Availability {
                topic: topics.exporter_status(),
            },
            Availability {
                topic: topics.availability(&person.id),
            },
        ],
        // Unavailable when the exporter is down or the person's account is disconnected.
        availability_mode: "all",
        components: collector.components,
    };

    MqttMessage {
        topic: topics.discovery(&person.id),
        payload: serde_json::to_string(&payload).expect("discovery payloads always serialize"),
        retain: true,
    }
}

struct Components<'a> {
    person: &'a Person,
    topics: &'a Topics,
    components: BTreeMap<String, Component>,
}

impl GroupVisitor for Components<'_> {
    fn group<T: Group>(&mut self, _: Option<&T>) {
        let device = device_id(&self.person.id);
        let state_topic = self.topics.state(&self.person.id, T::NAME);
        let observed = T::OBSERVED.key();

        for sensor in T::sensors(self.person) {
            let id = sensor.key.clone();
            let platform = match sensor.kind {
                SensorKind::Binary { .. } => Platform::BinarySensor,
                SensorKind::Measurement { .. }
                | SensorKind::Timestamp
                | SensorKind::Enum { .. } => Platform::Sensor,
            };
            let (device_class, unit, state_class, precision, options) = match sensor.kind {
                SensorKind::Measurement {
                    unit,
                    device_class,
                    precision,
                } => (
                    device_class.map(DeviceClass::Sensor),
                    unit,
                    Some("measurement"),
                    precision,
                    None,
                ),
                SensorKind::Timestamp => (
                    Some(DeviceClass::Sensor(SensorDeviceClass::Timestamp)),
                    None,
                    None,
                    None,
                    None,
                ),
                SensorKind::Enum { options } => (
                    Some(DeviceClass::Sensor(SensorDeviceClass::Enum)),
                    None,
                    None,
                    None,
                    Some(options),
                ),
                SensorKind::Binary { device_class } => (
                    Some(DeviceClass::BinarySensor(device_class)),
                    None,
                    None,
                    None,
                    None,
                ),
            };

            let component = Component {
                platform,
                unique_id: format!("{device}_{id}"),
                default_entity_id: format!("{}.{device}_{id}", platform.as_str()),
                name: sensor.name,
                state_topic: state_topic.clone(),
                // JSON null renders as `None`, which Home Assistant shows as unknown.
                value_template: format!("{{{{ value_json.{id} }}}}"),
                json_attributes_topic: state_topic.clone(),
                json_attributes_template: format!(
                    "{{{{ {{'{observed}': value_json.{observed}}} | tojson }}}}"
                ),
                device_class,
                unit_of_measurement: unit,
                state_class,
                suggested_display_precision: precision,
                options,
                icon: sensor.icon,
                entity_category: sensor.category,
            };
            // Ids are unique; `groups` tests that.
            self.components.insert(id, component);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::config::PersonId;

    fn person() -> Person {
        Person {
            id: PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        }
    }

    fn payload() -> Value {
        let message = discovery(&person(), None, &Topics::new("homeassistant", "oura"));
        assert_eq!(message.topic, "homeassistant/device/oura_alice/config");
        assert!(message.retain);
        serde_json::from_str(&message.payload).unwrap()
    }

    #[test]
    fn device_and_availability() {
        let payload = payload();

        assert_eq!(
            payload["device"],
            json!({"identifiers": ["oura_alice"], "name": "Oura Alice", "manufacturer": "Oura", "model": "Oura Ring"})
        );
        assert_eq!(
            payload["availability"],
            json!([{"topic": "oura/status"}, {"topic": "oura/alice/availability"}])
        );
        assert_eq!(payload["availability_mode"], "all");
    }

    #[test]
    fn device_shows_the_ring() {
        let ring = Ring {
            hardware_type: Some("gen4".to_owned()),
            design: Some("horizon".to_owned()),
            color: Some("stealth_black".to_owned()),
            firmware_version: Some("2.14.0".to_owned()),
            size: Some(11),
            set_up_at: None,
        };
        let message = discovery(
            &person(),
            Some(&ring),
            &Topics::new("homeassistant", "oura"),
        );
        let payload: Value = serde_json::from_str(&message.payload).unwrap();

        assert_eq!(
            payload["device"],
            json!({
                "identifiers": ["oura_alice"],
                "name": "Oura Alice",
                "manufacturer": "Oura",
                "model": "Oura Ring Gen4",
                "sw_version": "2.14.0",
                "hw_version": "Horizon, stealth black, size 11"
            })
        );
    }

    #[test]
    fn measurement_component() {
        assert_eq!(
            payload()["components"]["readiness_score"],
            json!({
                "platform": "sensor",
                "unique_id": "oura_alice_readiness_score",
                "default_entity_id": "sensor.oura_alice_readiness_score",
                "name": "Readiness score",
                "state_topic": "oura/alice/readiness",
                "value_template": "{{ value_json.readiness_score }}",
                "json_attributes_topic": "oura/alice/readiness",
                "json_attributes_template": "{{ {'day': value_json.day} | tojson }}",
                "state_class": "measurement",
                "suggested_display_precision": 0,
                "icon": "mdi:gauge",
            })
        );
    }

    #[test]
    fn duration_enum_and_binary_components() {
        let components = &payload()["components"];

        assert_eq!(components["sleep_total"]["device_class"], "duration");
        assert_eq!(components["sleep_total"]["unit_of_measurement"], "min");
        assert_eq!(components["stress_summary"]["device_class"], "enum");
        assert_eq!(
            components["stress_summary"]["options"],
            json!(["restored", "normal", "stressful"])
        );
        assert!(components["stress_summary"].get("state_class").is_none());
        assert_eq!(components["ring_charging"]["platform"], "binary_sensor");
        assert_eq!(
            components["ring_charging"]["default_entity_id"],
            "binary_sensor.oura_alice_ring_charging"
        );
        assert_eq!(
            components["ring_charging"]["device_class"],
            "battery_charging"
        );
        assert_eq!(components["ring_battery"]["entity_category"], "diagnostic");
    }

    #[test]
    fn one_entity_per_contributor() {
        let components = payload()["components"].as_object().unwrap().clone();
        let count = |prefix: &str| {
            components
                .keys()
                .filter(|id| id.starts_with(prefix))
                .count()
        };

        assert_eq!(
            components["readiness_hrv_balance"]["name"],
            "Readiness HRV balance"
        );
        // Score and nine contributors.
        assert_eq!(count("readiness_"), 10);
        assert_eq!(count("sleep_score"), 8);
        assert_eq!(count("resilience_"), 3);
    }
}
