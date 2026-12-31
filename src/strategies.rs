//! Proptest strategies shared by the property tests of several modules.

use chrono::{DateTime, TimeDelta, Utc};
use proptest::prelude::*;

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// Any instant chrono can represent. The ends of its range, where date arithmetic overflows,
/// and the range line protocol nanoseconds can hold get extra weight.
pub fn any_timestamp() -> impl Strategy<Value = DateTime<Utc>> {
    let min = DateTime::<Utc>::MIN_UTC.timestamp_millis();
    let max = DateTime::<Utc>::MAX_UTC.timestamp_millis();
    let nanoseconds_limit = i64::MAX / 1_000_000;
    prop_oneof![
        min..=max,
        min..=min + 400 * DAY_MILLIS,
        max - 400 * DAY_MILLIS..=max,
        -nanoseconds_limit - DAY_MILLIS..=nanoseconds_limit + DAY_MILLIS,
    ]
    .prop_filter_map("within chrono's range", DateTime::from_timestamp_millis)
}

/// An instant from 1970 to 2100, the range real data and clocks are in.
pub fn timestamp() -> impl Strategy<Value = DateTime<Utc>> {
    (0..130 * 365 * DAY_MILLIS)
        .prop_filter_map("within chrono's range", DateTime::from_timestamp_millis)
}

/// A non-negative duration up to `max`.
pub fn duration_up_to(max: TimeDelta) -> impl Strategy<Value = TimeDelta> {
    (0..=max.num_milliseconds()).prop_map(TimeDelta::milliseconds)
}
