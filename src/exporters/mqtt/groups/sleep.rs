use crate::config::Person;
use crate::domain::sleep::{DailySleep, Sleep, SleepScoreContributor};
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day};

/// The last long sleep.
impl Group for Sleep {
    const NAME: &'static str = "sleep";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Sleep>> {
        vec![
            Sensor::measurement("sleep_total", "Total sleep", |s: &Sleep| s.total_sleep)
                .icon("mdi:sleep"),
            Sensor::measurement("sleep_deep", "Deep sleep", |s: &Sleep| s.deep_sleep)
                .icon("mdi:sleep"),
            Sensor::measurement("sleep_rem", "REM sleep", |s: &Sleep| s.rem_sleep)
                .icon("mdi:sleep"),
            Sensor::measurement("sleep_light", "Light sleep", |s: &Sleep| s.light_sleep)
                .icon("mdi:sleep"),
            Sensor::measurement("sleep_awake", "Awake time", |s: &Sleep| s.awake)
                .icon("mdi:sleep-off"),
            Sensor::measurement("time_in_bed", "Time in bed", |s: &Sleep| {
                Some(s.time_in_bed)
            })
            .icon("mdi:bed"),
            Sensor::measurement("sleep_latency", "Sleep latency", |s: &Sleep| s.latency)
                .icon("mdi:timer-sand"),
            Sensor::measurement("sleep_efficiency", "Sleep efficiency", |s: &Sleep| {
                s.efficiency
            })
            .icon("mdi:percent"),
            Sensor::measurement("sleep_average_hrv", "Sleep average HRV", |s: &Sleep| {
                s.average_hrv
            })
            .icon("mdi:heart-flash"),
            Sensor::measurement(
                "sleep_average_heart_rate",
                "Sleep average heart rate",
                |s: &Sleep| s.average_heart_rate,
            )
            .icon("mdi:heart-pulse"),
            Sensor::measurement("lowest_heart_rate", "Lowest heart rate", |s: &Sleep| {
                s.lowest_heart_rate
            })
            .icon("mdi:heart-pulse"),
            Sensor::measurement("breathing_rate", "Breathing rate", |s: &Sleep| {
                s.average_breath
            })
            .icon("mdi:lungs"),
            Sensor::timestamp("bedtime_start", "Bedtime start", |s: &Sleep| {
                Some(s.bedtime_start)
            })
            .icon("mdi:bed-clock"),
            Sensor::timestamp("bedtime_end", "Bedtime end", |s: &Sleep| {
                Some(s.bedtime_end)
            })
            .icon("mdi:weather-sunset-up"),
        ]
    }
}

impl Group for DailySleep {
    const NAME: &'static str = "sleep_score";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<DailySleep>> {
        let mut sensors = vec![
            Sensor::measurement("sleep_score", "Sleep score", |s: &DailySleep| s.score)
                .icon("mdi:sleep"),
        ];
        sensors.extend(Sensor::contributors(
            "sleep_score",
            &SleepScoreContributor::ALL,
            SleepScoreContributor::as_str,
            |contributor| format!("Sleep score {}", label(contributor)),
            |s: &DailySleep| &s.contributors,
        ));
        sensors
    }
}

fn label(contributor: SleepScoreContributor) -> &'static str {
    match contributor {
        SleepScoreContributor::DeepSleep => "deep sleep",
        SleepScoreContributor::Efficiency => "efficiency",
        SleepScoreContributor::Latency => "latency",
        SleepScoreContributor::RemSleep => "REM sleep",
        SleepScoreContributor::Restfulness => "restfulness",
        SleepScoreContributor::Timing => "timing",
        SleepScoreContributor::TotalSleep => "total sleep",
    }
}
