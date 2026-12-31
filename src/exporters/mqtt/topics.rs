//! Every MQTT topic the exporter uses.

use crate::config::PersonId;

#[derive(Debug, Clone)]
pub struct Topics {
    discovery_prefix: String,
    base: String,
}

impl Topics {
    pub fn new(discovery_prefix: &str, base: &str) -> Topics {
        Topics {
            discovery_prefix: discovery_prefix.trim_end_matches('/').to_owned(),
            base: base.trim_end_matches('/').to_owned(),
        }
    }

    /// One device discovery message per person.
    pub fn discovery(&self, person: &PersonId) -> String {
        format!(
            "{}/device/{}/config",
            self.discovery_prefix,
            device_id(person)
        )
    }

    /// Home Assistant's birth and last will, `online` when it (re)starts.
    pub fn home_assistant_status(&self) -> String {
        format!("{}/status", self.discovery_prefix)
    }

    /// The exporter's own availability, with `offline` as its last will.
    pub fn exporter_status(&self) -> String {
        format!("{}/status", self.base)
    }

    /// `offline` while the person has no Oura account connected.
    pub fn availability(&self, person: &PersonId) -> String {
        format!("{}/{person}/availability", self.base)
    }

    pub fn state(&self, person: &PersonId, group: &str) -> String {
        format!("{}/{person}/{group}", self.base)
    }
}

/// Also the prefix of every unique id and entity id of the person.
pub fn device_id(person: &PersonId) -> String {
    format!("oura_{person}")
}
