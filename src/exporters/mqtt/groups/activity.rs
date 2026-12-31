use crate::config::Person;
use crate::domain::activity::{Activity, ActivityContributor};
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day};

impl Group for Activity {
    const NAME: &'static str = "activity";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(_: &Person) -> Vec<Sensor<Activity>> {
        let mut sensors = vec![
            Sensor::measurement("activity_score", "Activity score", |a: &Activity| a.score)
                .icon("mdi:run"),
            Sensor::measurement("steps", "Steps", |a: &Activity| Some(a.steps)).icon("mdi:walk"),
            Sensor::measurement("active_calories", "Active calories", |a: &Activity| {
                Some(a.active_energy)
            })
            .icon("mdi:fire"),
            Sensor::measurement("total_calories", "Total calories", |a: &Activity| {
                Some(a.total_energy)
            })
            .icon("mdi:fire"),
            Sensor::measurement("walking_distance", "Walking distance", |a: &Activity| {
                Some(a.equivalent_walking_distance)
            }),
            Sensor::measurement(
                "high_activity_time",
                "High activity time",
                |a: &Activity| Some(a.high_activity),
            )
            .icon("mdi:run-fast"),
            Sensor::measurement(
                "medium_activity_time",
                "Medium activity time",
                |a: &Activity| Some(a.medium_activity),
            )
            .icon("mdi:run"),
            Sensor::measurement("low_activity_time", "Low activity time", |a: &Activity| {
                Some(a.low_activity)
            })
            .icon("mdi:walk"),
            Sensor::measurement("sedentary_time", "Sedentary time", |a: &Activity| {
                Some(a.sedentary)
            })
            .icon("mdi:seat-recline-normal"),
            Sensor::measurement("average_met", "Average MET", |a: &Activity| {
                Some(a.average_met)
            }),
            Sensor::count("inactivity_alerts", "Inactivity alerts", |a: &Activity| {
                Some(a.inactivity_alerts)
            })
            .icon("mdi:bell-alert"),
        ];
        sensors.extend(Sensor::contributors(
            "activity",
            &ActivityContributor::ALL,
            ActivityContributor::as_str,
            |contributor| format!("Activity {}", label(contributor)),
            |a: &Activity| &a.contributors,
        ));
        sensors
    }
}

fn label(contributor: ActivityContributor) -> &'static str {
    match contributor {
        ActivityContributor::MeetDailyTargets => "meet daily targets",
        ActivityContributor::MoveEveryHour => "move every hour",
        ActivityContributor::RecoveryTime => "recovery time",
        ActivityContributor::StayActive => "stay active",
        ActivityContributor::TrainingFrequency => "training frequency",
        ActivityContributor::TrainingVolume => "training volume",
    }
}
