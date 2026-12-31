use crate::config::Person;
use crate::domain::readiness::{Readiness, ReadinessContributor};
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day};

impl Group for Readiness {
    const NAME: &'static str = "readiness";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Readiness>> {
        let mut sensors = vec![
            Sensor::measurement("readiness_score", "Readiness score", |r: &Readiness| {
                r.score
            })
            .icon("mdi:gauge"),
            Sensor::measurement(
                "temperature_deviation",
                "Temperature deviation",
                |r: &Readiness| r.temperature_deviation,
            )
            .icon("mdi:thermometer"),
            Sensor::measurement(
                "temperature_trend_deviation",
                "Temperature trend deviation",
                |r: &Readiness| r.temperature_trend_deviation,
            )
            .icon("mdi:thermometer"),
        ];
        sensors.extend(Sensor::contributors(
            "readiness",
            &ReadinessContributor::ALL,
            ReadinessContributor::as_str,
            |contributor| format!("Readiness {}", label(contributor)),
            |r: &Readiness| &r.contributors,
        ));
        sensors
    }
}

fn label(contributor: ReadinessContributor) -> &'static str {
    match contributor {
        ReadinessContributor::ActivityBalance => "activity balance",
        ReadinessContributor::BodyTemperature => "body temperature",
        ReadinessContributor::HrvBalance => "HRV balance",
        ReadinessContributor::PreviousDayActivity => "previous day activity",
        ReadinessContributor::PreviousNight => "previous night",
        ReadinessContributor::RecoveryIndex => "recovery index",
        ReadinessContributor::RestingHeartRate => "resting heart rate",
        ReadinessContributor::SleepBalance => "sleep balance",
        ReadinessContributor::SleepRegularity => "sleep regularity",
    }
}
