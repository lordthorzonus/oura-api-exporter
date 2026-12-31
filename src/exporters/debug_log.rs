//! Logs every exported item, for looking at real data without a database.

use std::fmt::Debug;

use tracing::info;

use crate::config::PersonId;
use crate::domain::OuraBatch;

/// Returns the number of items logged.
pub fn export(person: &PersonId, batch: &OuraBatch) -> usize {
    // No `..`: a new field in OuraBatch fails to compile here until it is logged.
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
    } = batch;

    [
        log_all(person, "heart_rate", heart_rates),
        log_all(person, "hrv", hrvs),
        log_all(person, "sleep", sleeps),
        log_all(person, "sleep_phase", sleep_phases),
        log_all(person, "daily_sleep", daily_sleeps),
        log_all(person, "readiness", readiness),
        log_all(person, "activity", activities),
        log_all(person, "met", mets),
        log_all(person, "activity_class", activity_classes),
        log_all(person, "stress", stress),
        log_all(person, "spo2", spo2),
        log_all(person, "resilience", resilience),
        log_all(person, "cardiovascular_age", cardiovascular_ages),
        log_all(person, "vo2_max", vo2_maxes),
        log_all(person, "sleep_time", sleep_times),
        log_all(person, "ring_battery", ring_batteries),
    ]
    .into_iter()
    .sum()
}

fn log_all<T: Debug>(person: &PersonId, kind: &'static str, items: &[T]) -> usize {
    for item in items {
        info!(target: "oura_export", %person, kind, ?item);
    }
    items.len()
}
