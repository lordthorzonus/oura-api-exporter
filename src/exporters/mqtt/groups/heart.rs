use crate::config::Person;
use crate::domain::heart::{CardiovascularAge, HeartRate, Hrv, Vo2Max};
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day, rfc3339};

/// The newest heart rate. Oura syncs late, so it can be hours old; `measured_at` says when.
impl Group for HeartRate {
    const NAME: &'static str = "heart_rate";
    const OBSERVED: Observed = Observed::MeasuredAt;

    fn observed(&self) -> String {
        rfc3339(self.timestamp)
    }

    fn sensors(_: &Person) -> Vec<Sensor<HeartRate>> {
        vec![
            Sensor::measurement("heart_rate", "Heart rate", |h: &HeartRate| Some(h.bpm))
                .icon("mdi:heart-pulse"),
            Sensor::enumeration("heart_rate_source", "Heart rate source", |h: &HeartRate| {
                Some(h.source)
            })
            .icon("mdi:heart-pulse")
            .diagnostic(),
        ]
    }
}

impl Group for Hrv {
    const NAME: &'static str = "hrv";
    const OBSERVED: Observed = Observed::MeasuredAt;

    fn observed(&self) -> String {
        rfc3339(self.timestamp)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Hrv>> {
        vec![Sensor::measurement("hrv", "HRV", |h: &Hrv| Some(h.hrv)).icon("mdi:heart-flash")]
    }
}

impl Group for CardiovascularAge {
    const NAME: &'static str = "cardiovascular_age";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<CardiovascularAge>> {
        vec![
            Sensor::measurement(
                "cardiovascular_age",
                "Cardiovascular age",
                |c: &CardiovascularAge| c.vascular_age,
            )
            .icon("mdi:heart-cog"),
            Sensor::measurement(
                "pulse_wave_velocity",
                "Pulse wave velocity",
                |c: &CardiovascularAge| c.pulse_wave_velocity,
            )
            .icon("mdi:heart-cog"),
        ]
    }
}

impl Group for Vo2Max {
    const NAME: &'static str = "vo2_max";
    const OBSERVED: Observed = Observed::MeasuredAt;

    fn observed(&self) -> String {
        rfc3339(self.timestamp)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Vo2Max>> {
        vec![
            Sensor::measurement("vo2_max", "VO2max", |v: &Vo2Max| Some(v.vo2_max))
                .icon("mdi:lungs"),
        ]
    }
}
