use crate::config::Person;
use crate::domain::spo2::Spo2;
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day};

impl Group for Spo2 {
    const NAME: &'static str = "spo2";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Spo2>> {
        vec![
            Sensor::measurement("spo2", "SpO2", |s: &Spo2| s.average).icon("mdi:water-percent"),
            Sensor::measurement(
                "breathing_disturbance_index",
                "Breathing disturbance index",
                |s: &Spo2| s.breathing_disturbance_index,
            )
            .icon("mdi:lungs"),
        ]
    }
}
