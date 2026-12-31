use crate::config::Person;
use crate::domain::stress::{Resilience, ResilienceContributor, Stress};
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day};

impl Group for Stress {
    const NAME: &'static str = "stress";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Stress>> {
        vec![
            Sensor::measurement("high_stress_time", "High stress time", |s: &Stress| {
                s.stress_high
            })
            .icon("mdi:head-alert"),
            Sensor::measurement("high_recovery_time", "High recovery time", |s: &Stress| {
                s.recovery_high
            })
            .icon("mdi:head-heart"),
            Sensor::enumeration("stress_summary", "Stress summary", |s: &Stress| s.summary)
                .icon("mdi:head-heart"),
        ]
    }
}

impl Group for Resilience {
    const NAME: &'static str = "resilience";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Resilience>> {
        let mut sensors = vec![
            Sensor::enumeration("resilience", "Resilience", |r: &Resilience| Some(r.level))
                .icon("mdi:shield-check"),
        ];
        sensors.extend(Sensor::contributors(
            "resilience",
            &ResilienceContributor::ALL,
            ResilienceContributor::as_str,
            |contributor| format!("Resilience {}", label(contributor)),
            |r: &Resilience| &r.contributors,
        ));
        sensors
    }
}

fn label(contributor: ResilienceContributor) -> &'static str {
    match contributor {
        ResilienceContributor::SleepRecovery => "sleep recovery",
        ResilienceContributor::DaytimeRecovery => "daytime recovery",
        ResilienceContributor::Stress => "stress",
    }
}
