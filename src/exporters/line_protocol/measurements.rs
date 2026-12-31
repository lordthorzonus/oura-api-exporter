//! The measurements each domain type produces.

use chrono::{DateTime, TimeDelta, Utc};

use super::line::{FieldValue, Line, ToLineProtocol, seconds};
use crate::config::Person;
use crate::domain::OuraBatch;
use crate::domain::activity::{Activity, ActivityClass, MetSample};
use crate::domain::bedtime::SleepTime;
use crate::domain::heart::{CardiovascularAge, HeartRate, Hrv, Vo2Max};
use crate::domain::readiness::Readiness;
use crate::domain::ring::RingBattery;
use crate::domain::sleep::{DailySleep, Sleep, SleepPhase};
use crate::domain::spo2::Spo2;
use crate::domain::stress::{Resilience, Stress};
use crate::exporters::local_midnight;

impl ToLineProtocol for OuraBatch {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        // No `..`: a new field in OuraBatch fails to compile here until it is exported.
        let OuraBatch {
            heart_rates,
            hrvs,
            sleeps,
            sleep_phases,
            daily_sleeps,
            readiness,
            activities,
            mets,
            activity_classes,
            stress,
            spo2,
            resilience,
            cardiovascular_ages,
            vo2_maxes,
            sleep_times,
            ring_batteries,
        } = self;

        let mut lines = Vec::new();
        lines.extend(heart_rates.to_lines(person));
        lines.extend(hrvs.to_lines(person));
        lines.extend(sleeps.to_lines(person));
        lines.extend(sleep_phases.to_lines(person));
        lines.extend(daily_sleeps.to_lines(person));
        lines.extend(readiness.to_lines(person));
        lines.extend(activities.to_lines(person));
        lines.extend(mets.to_lines(person));
        lines.extend(activity_classes.to_lines(person));
        lines.extend(stress.to_lines(person));
        lines.extend(spo2.to_lines(person));
        lines.extend(resilience.to_lines(person));
        lines.extend(cardiovascular_ages.to_lines(person));
        lines.extend(vo2_maxes.to_lines(person));
        lines.extend(sleep_times.to_lines(person));
        lines.extend(ring_batteries.to_lines(person));
        lines
    }
}

/// One line per contributor, so contributors become one series with a `contributor`
/// label.
fn contributor_lines<'a, C: Copy, V: Copy + Into<FieldValue>>(
    measurement: &'static str,
    person: &'a Person,
    timestamp: DateTime<Utc>,
    contributors: &[(C, V)],
    name: fn(C) -> &'static str,
) -> Vec<Line<'a>> {
    contributors
        .iter()
        .map(|(contributor, score)| {
            Line::new(measurement, timestamp)
                .tag("person", person.id.as_str())
                .tag("contributor", name(*contributor))
                .field("score", *score)
        })
        .collect()
}

impl ToLineProtocol for HeartRate {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_heart_rate", self.timestamp)
            .tag("person", person.id.as_str())
            .tag("source", self.source.as_str())
            .field("bpm", self.bpm)]
    }
}

impl ToLineProtocol for Hrv {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_hrv", self.timestamp)
            .tag("person", person.id.as_str())
            .field("ms", self.hrv)]
    }
}

/// Stamped at wake-up, when the period's numbers are known.
impl ToLineProtocol for Sleep {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_sleep", self.bedtime_end)
            .tag("person", person.id.as_str())
            .tag("type", self.sleep_type.as_str())
            .optional_field("total_seconds", self.total_sleep.map(seconds))
            .optional_field("deep_seconds", self.deep_sleep.map(seconds))
            .optional_field("light_seconds", self.light_sleep.map(seconds))
            .optional_field("rem_seconds", self.rem_sleep.map(seconds))
            .optional_field("awake_seconds", self.awake.map(seconds))
            .field("time_in_bed_seconds", seconds(self.time_in_bed))
            .optional_field("latency_seconds", self.latency.map(seconds))
            .optional_field("efficiency_percent", self.efficiency)
            .optional_field("average_breath_per_minute", self.average_breath)
            .optional_field("average_heart_rate_bpm", self.average_heart_rate)
            .optional_field("average_hrv_ms", self.average_hrv)
            .optional_field("lowest_heart_rate_bpm", self.lowest_heart_rate)
            .optional_field("restless_periods", self.restless_periods)
            .optional_field("readiness_score_delta", self.readiness_score_delta)
            .optional_field("score_delta", self.sleep_score_delta)
            .field("low_battery_alert", self.low_battery_alert)
            .field(
                "bedtime_start_timestamp_seconds",
                self.bedtime_start.timestamp(),
            )
            .field(
                "bedtime_end_timestamp_seconds",
                self.bedtime_end.timestamp(),
            )]
    }
}

/// Shares the `oura_sleep` measurement, so the series is `oura_sleep_phase`.
impl ToLineProtocol for SleepPhase {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_sleep", self.timestamp)
            .tag("person", person.id.as_str())
            .tag("type", self.sleep_type.as_str())
            .field("phase", self.stage.level())]
    }
}

impl ToLineProtocol for DailySleep {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        let timestamp = local_midnight(self.day, person.timezone);
        let score = Line::new("oura_daily_sleep", timestamp)
            .tag("person", person.id.as_str())
            .optional_field("score", self.score);

        std::iter::once(score).chain(contributor_lines(
            "oura_daily_sleep_contributor",
            person,
            timestamp,
            &self.contributors,
            |contributor| contributor.as_str(),
        ))
    }
}

impl ToLineProtocol for Readiness {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        let timestamp = local_midnight(self.day, person.timezone);
        let summary = Line::new("oura_readiness", timestamp)
            .tag("person", person.id.as_str())
            .optional_field("score", self.score)
            .optional_field("temperature_deviation_celsius", self.temperature_deviation)
            .optional_field(
                "temperature_trend_deviation_celsius",
                self.temperature_trend_deviation,
            );

        std::iter::once(summary).chain(contributor_lines(
            "oura_readiness_contributor",
            person,
            timestamp,
            &self.contributors,
            |contributor| contributor.as_str(),
        ))
    }
}

impl ToLineProtocol for Activity {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        let timestamp = local_midnight(self.day, person.timezone);
        let summary = Line::new("oura_activity", timestamp)
            .tag("person", person.id.as_str())
            .optional_field("score", self.score)
            .field("steps", self.steps)
            .field("active_kcal", self.active_energy)
            .field("total_kcal", self.total_energy)
            .field("target_kcal", self.target_energy)
            .field(
                "equivalent_walking_distance_meters",
                self.equivalent_walking_distance,
            )
            .field("target_meters", self.target_distance)
            .field("meters_to_target", self.distance_to_target)
            .field("high_seconds", seconds(self.high_activity))
            .field("medium_seconds", seconds(self.medium_activity))
            .field("low_seconds", seconds(self.low_activity))
            .field("sedentary_seconds", seconds(self.sedentary))
            .field("resting_seconds", seconds(self.resting))
            .field("non_wear_seconds", seconds(self.non_wear))
            .field("high_met_minutes", self.high_activity_met)
            .field("medium_met_minutes", self.medium_activity_met)
            .field("low_met_minutes", self.low_activity_met)
            .field("sedentary_met_minutes", self.sedentary_met)
            .field("average_met", self.average_met)
            .field("inactivity_alerts", self.inactivity_alerts);

        std::iter::once(summary).chain(contributor_lines(
            "oura_activity_contributor",
            person,
            timestamp,
            &self.contributors,
            |contributor| contributor.as_str(),
        ))
    }
}

/// Shares the `oura_activity` measurement, so the series is `oura_activity_met`.
impl ToLineProtocol for MetSample {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_activity", self.timestamp)
            .tag("person", person.id.as_str())
            .field("met", self.met)]
    }
}

/// Shares the `oura_activity` measurement, so the series is `oura_activity_class`.
impl ToLineProtocol for ActivityClass {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_activity", self.timestamp)
            .tag("person", person.id.as_str())
            .field("class", self.level.level())]
    }
}

impl ToLineProtocol for Stress {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [
            Line::new("oura_stress", local_midnight(self.day, person.timezone))
                .tag("person", person.id.as_str())
                .optional_field("high_seconds", self.stress_high.map(seconds))
                .optional_field("recovery_high_seconds", self.recovery_high.map(seconds))
                .optional_field(
                    "day_summary",
                    self.summary.and_then(|summary| summary.level()),
                ),
        ]
    }
}

impl ToLineProtocol for Spo2 {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [
            Line::new("oura_spo2", local_midnight(self.day, person.timezone))
                .tag("person", person.id.as_str())
                .optional_field("average_percent", self.average)
                .optional_field(
                    "breathing_disturbance_index",
                    self.breathing_disturbance_index,
                ),
        ]
    }
}

impl ToLineProtocol for Resilience {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        let timestamp = local_midnight(self.day, person.timezone);
        let level = Line::new("oura_resilience", timestamp)
            .tag("person", person.id.as_str())
            .optional_field("level", self.level.level());

        std::iter::once(level).chain(contributor_lines(
            "oura_resilience_contributor",
            person,
            timestamp,
            &self.contributors,
            |contributor| contributor.as_str(),
        ))
    }
}

impl ToLineProtocol for CardiovascularAge {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new(
            "oura_cardiovascular",
            local_midnight(self.day, person.timezone),
        )
        .tag("person", person.id.as_str())
        .optional_field("age_years", self.vascular_age)
        .optional_field(
            "pulse_wave_velocity_meters_per_second",
            self.pulse_wave_velocity,
        )]
    }
}

impl ToLineProtocol for Vo2Max {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_vo2_max", self.timestamp)
            .tag("person", person.id.as_str())
            .field("ml_per_kg_minute", self.vo2_max)]
    }
}

/// The window is written both as offsets from local midnight, for graphing bedtime
/// consistency, and as absolute timestamps.
impl ToLineProtocol for SleepTime {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        let midnight = local_midnight(self.day, person.timezone);
        let window = self.window.as_ref();
        // Offsets are within a day of midnight, so adding them cannot overflow.
        let at = |offset: TimeDelta| (midnight + offset).timestamp();

        [Line::new("oura_sleep_time", midnight)
            .tag("person", person.id.as_str())
            .tag(
                "status",
                self.status.map_or("none", |status| status.as_str()),
            )
            .tag(
                "recommendation",
                self.recommendation
                    .map_or("none", |recommendation| recommendation.as_str()),
            )
            .field("window_available", window.is_some())
            .optional_field(
                "window_start_offset_seconds",
                window.map(|window| seconds(window.start_offset)),
            )
            .optional_field(
                "window_end_offset_seconds",
                window.map(|window| seconds(window.end_offset)),
            )
            .optional_field(
                "window_start_timestamp_seconds",
                window.map(|window| at(window.start_offset)),
            )
            .optional_field(
                "window_end_timestamp_seconds",
                window.map(|window| at(window.end_offset)),
            )]
    }
}

impl ToLineProtocol for RingBattery {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        [Line::new("oura_ring_battery", self.timestamp)
            .tag("person", person.id.as_str())
            .field("percent", self.level)
            .optional_field("charging", self.charging)
            .optional_field("in_charger", self.in_charger)]
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate, TimeDelta, Utc};

    use super::super::line::render_text;
    use crate::config::{Person, PersonId};
    use crate::domain::OuraBatch;
    use crate::domain::bedtime::{BedtimeWindow, SleepTime, SleepTimeStatus};
    use crate::domain::heart::{HeartRate, HeartRateSource};
    use crate::domain::readiness::{Readiness, ReadinessContributor};
    use crate::domain::sleep::{SleepPhase, SleepStage, SleepType};
    use crate::domain::stress::{Stress, StressSummary};
    use crate::domain::units::{BeatsPerMinute, CelsiusDelta, Score};

    fn lines<T: super::super::line::ToLineProtocol + ?Sized>(
        person: &Person,
        value: &T,
    ) -> Vec<String> {
        let text = render_text(person, value, None).unwrap();
        let lines: Vec<String> = text.text.lines().map(str::to_owned).collect();
        assert_eq!(lines.len(), text.lines);
        lines
    }

    fn utc(timestamp: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(timestamp).unwrap().to_utc()
    }

    fn person() -> Person {
        Person {
            id: PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        }
    }

    /// Local midnight in Helsinki is 2024-06-01T21:00:00Z, 1717275600 seconds.
    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2024, 6, 2).unwrap()
    }

    #[test]
    fn heart_rate_and_sleep_phase() {
        let batch = OuraBatch {
            heart_rates: vec![HeartRate {
                timestamp: utc("2024-06-01T10:00:00Z"),
                bpm: BeatsPerMinute(61.0),
                source: HeartRateSource::Rest,
            }],
            sleep_phases: vec![SleepPhase {
                timestamp: utc("2024-06-01T22:00:00Z"),
                stage: SleepStage::Rem,
                sleep_type: SleepType::LongSleep,
            }],
            ..OuraBatch::default()
        };

        assert_eq!(
            lines(&person(), &batch),
            vec![
                "oura_heart_rate,person=alice,source=rest bpm=61 1717236000000000000",
                "oura_sleep,person=alice,type=long_sleep phase=3i 1717279200000000000",
            ]
        );
    }

    #[test]
    fn readiness_is_stamped_at_local_midnight_with_one_line_per_contributor() {
        let readiness = Readiness {
            day: day(),
            score: Score::try_from(85.0).ok(),
            temperature_deviation: None,
            temperature_trend_deviation: Some(CelsiusDelta(-0.25)),
            contributors: vec![(
                ReadinessContributor::HrvBalance,
                Score::try_from(80.0).unwrap(),
            )],
        };

        assert_eq!(
            lines(&person(), &readiness),
            vec![
                "oura_readiness,person=alice score=85,temperature_trend_deviation_celsius=-0.25 1717275600000000000",
                "oura_readiness_contributor,person=alice,contributor=hrv_balance score=80 1717275600000000000",
            ]
        );
    }

    #[test]
    fn readiness_without_values_renders_nothing() {
        let readiness = Readiness {
            day: day(),
            score: None,
            temperature_deviation: None,
            temperature_trend_deviation: None,
            contributors: vec![],
        };

        assert!(lines(&person(), &readiness).is_empty());
    }

    #[test]
    fn stress_summary_is_written_as_a_level() {
        let stress = Stress {
            day: day(),
            stress_high: Some(TimeDelta::minutes(15)),
            recovery_high: None,
            summary: Some(StressSummary::Stressful),
        };

        assert_eq!(
            lines(&person(), &stress),
            vec!["oura_stress,person=alice high_seconds=900i,day_summary=3i 1717275600000000000"]
        );
    }

    #[test]
    fn sleep_time_writes_offsets_and_timestamps() {
        let sleep_time = SleepTime {
            day: day(),
            window: Some(BedtimeWindow {
                start_offset: TimeDelta::hours(-1),
                end_offset: TimeDelta::minutes(15),
            }),
            recommendation: None,
            status: Some(SleepTimeStatus::OptimalFound),
        };

        assert_eq!(
            lines(&person(), &sleep_time),
            vec![
                "oura_sleep_time,person=alice,status=optimal_found,recommendation=none \
                 window_available=1i,window_start_offset_seconds=-3600i,window_end_offset_seconds=900i,\
                 window_start_timestamp_seconds=1717272000i,window_end_timestamp_seconds=1717276500i \
                 1717275600000000000"
            ]
        );
    }
}
