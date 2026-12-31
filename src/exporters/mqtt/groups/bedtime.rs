use chrono::TimeDelta;

use crate::config::Person;
use crate::domain::bedtime::SleepTime;
use crate::exporters::local_midnight;
use crate::exporters::mqtt::sensor::{Group, Observed, Sensor, day};

impl Group for SleepTime {
    const NAME: &'static str = "bedtime";
    const OBSERVED: Observed = Observed::Day;

    fn observed(&self) -> String {
        day(self.day)
    }

    fn sensors(person: &Person) -> Vec<Sensor<SleepTime>> {
        let timezone = person.timezone;
        // Offsets are within a day of midnight, so adding them cannot overflow.
        let at = move |sleep_time: &SleepTime, offset: TimeDelta| {
            local_midnight(sleep_time.day, timezone) + offset
        };

        vec![
            Sensor::timestamp(
                "recommended_bedtime_start",
                "Recommended bedtime start",
                move |s: &SleepTime| s.window.as_ref().map(|window| at(s, window.start_offset)),
            )
            .icon("mdi:bed-clock"),
            Sensor::timestamp(
                "recommended_bedtime_end",
                "Recommended bedtime end",
                move |s: &SleepTime| s.window.as_ref().map(|window| at(s, window.end_offset)),
            )
            .icon("mdi:bed-clock"),
            Sensor::enumeration("bedtime_status", "Bedtime status", |s: &SleepTime| s.status)
                .icon("mdi:bed-clock"),
            Sensor::enumeration(
                "bedtime_recommendation",
                "Bedtime recommendation",
                |s: &SleepTime| s.recommendation,
            )
            .icon("mdi:bed-clock"),
        ]
    }
}
