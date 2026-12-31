use std::fmt;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use thiserror::Error;

use super::OuraBatch;
use super::activity::ActivityParts;
use super::sleep::{SleepParts, SleepType};
use super::units::{OutOfRange, Score};
use crate::oura::model::{OuraResponses, Sample};

/// A document that was left out of the batch, and why.
#[derive(Debug, Error, PartialEq)]
#[error("{document}: {error}")]
pub struct ConvertError {
    pub document: String,
    pub error: InvalidValue,
}

/// Why a document could not be converted.
#[derive(Debug, Error, PartialEq)]
pub enum InvalidValue {
    #[error(transparent)]
    OutOfRange(#[from] OutOfRange),

    #[error("unknown code '{0}'")]
    UnknownCode(char),

    #[error("invalid sample interval {0}")]
    InvalidSampleInterval(f64),

    #[error("{0} is outside the years 1677 to 2262 that databases store")]
    UnstorableTime(DateTime<Utc>),

    #[error("day {0} is outside the years 1677 to 2262 that databases store")]
    UnstorableDay(NaiveDate),

    #[error(
        "{slots} values every {step} from {start} run outside the years 1677 to 2262 that databases store"
    )]
    UnstorableSeries {
        start: DateTime<Utc>,
        step: TimeDelta,
        slots: usize,
    },
}

impl OuraBatch {
    /// Converts everything fetched for one poll window. A document that fails to convert
    /// is left out and its error returned, so one bad document does not drop the rest.
    pub fn from_oura(responses: &OuraResponses) -> (OuraBatch, Vec<ConvertError>) {
        let OuraResponses {
            heart_rates,
            sleeps,
            daily_sleeps,
            daily_readiness,
            daily_activities,
            daily_stress,
            daily_spo2,
            daily_resilience,
            cardiovascular_ages,
            vo2_maxes,
            sleep_times,
            ring_batteries,
        } = responses;
        let mut errors = Vec::new();

        let kept_sleeps = sleeps.iter().filter(|document| {
            !document
                .sleep_type
                .as_deref()
                .is_some_and(|kind| SleepType::from(kind).is_removed())
        });
        let sleep_parts: Vec<SleepParts> = convert_each(kept_sleeps, &mut errors);
        let activity_parts: Vec<ActivityParts> = convert_each(daily_activities, &mut errors);

        let mut batch = OuraBatch {
            heart_rates: convert_each(heart_rates, &mut errors),
            daily_sleeps: convert_each(daily_sleeps, &mut errors),
            readiness: convert_each(daily_readiness, &mut errors),
            stress: convert_each(daily_stress, &mut errors),
            spo2: convert_each(daily_spo2, &mut errors),
            resilience: convert_each(daily_resilience, &mut errors),
            cardiovascular_ages: convert_each(cardiovascular_ages, &mut errors),
            vo2_maxes: convert_each(vo2_maxes, &mut errors),
            sleep_times: convert_each(sleep_times, &mut errors),
            ring_batteries: convert_each(ring_batteries, &mut errors),
            ..OuraBatch::default()
        };
        for parts in sleep_parts {
            batch.sleeps.push(parts.sleep);
            batch.heart_rates.extend(parts.heart_rates);
            batch.hrvs.extend(parts.hrvs);
            batch.sleep_phases.extend(parts.sleep_phases);
        }
        for parts in activity_parts {
            batch.activities.push(parts.activity);
            batch.mets.extend(parts.mets);
            batch.activity_classes.extend(parts.classes);
        }

        (batch, errors)
    }
}

/// Converts each document, adding the document's name to the error of one that fails.
fn convert_each<'a, D, T>(
    documents: impl IntoIterator<Item = &'a D>,
    errors: &mut Vec<ConvertError>,
) -> Vec<T>
where
    D: fmt::Display + 'a,
    T: TryFrom<&'a D, Error = InvalidValue>,
{
    documents
        .into_iter()
        .filter_map(|document| match T::try_from(document) {
            Ok(value) => Some(value),
            Err(error) => {
                errors.push(ConvertError {
                    document: document.to_string(),
                    error,
                });
                None
            }
        })
        .collect()
}

const FIVE_MINUTES: TimeDelta = TimeDelta::minutes(5);

/// A non-negative number of seconds.
pub(super) fn seconds(value: i64) -> Result<TimeDelta, OutOfRange> {
    TimeDelta::try_seconds(value)
        .filter(|duration| *duration >= TimeDelta::zero())
        .ok_or_else(|| OutOfRange::new(value))
}

/// Keeps only the contributors Oura reported, checking each is a valid score.
pub(super) fn contributors<C>(
    values: impl IntoIterator<Item = (C, Option<i64>)>,
) -> Result<Vec<(C, Score)>, OutOfRange> {
    values
        .into_iter()
        .filter_map(|(contributor, value)| {
            value.map(|value| Score::try_from(value).map(|score| (contributor, score)))
        })
        .collect()
}

/// VictoriaMetrics and InfluxDB store nanoseconds since 1970 in an i64, from 1677-09-21 to
/// 2262-04-11. A value outside that range could not be written, and would fail the
/// write of the whole batch.
fn is_storable(timestamp: DateTime<Utc>) -> bool {
    timestamp.timestamp_nanos_opt().is_some()
}

pub(super) fn storable(timestamp: DateTime<Utc>) -> Result<DateTime<Utc>, InvalidValue> {
    if is_storable(timestamp) {
        Ok(timestamp)
    } else {
        Err(InvalidValue::UnstorableTime(timestamp))
    }
}

/// Daily values are placed at the day's local midnight, and a recommended bedtime up to a
/// day from it; three days on each side cover both in any time zone.
pub(super) fn storable_day(day: NaiveDate) -> Result<NaiveDate, InvalidValue> {
    const MARGIN: TimeDelta = TimeDelta::days(3);
    let midnight = day.and_time(NaiveTime::MIN).and_utc();
    let fits = [
        midnight.checked_sub_signed(MARGIN),
        midnight.checked_add_signed(MARGIN),
    ]
    .into_iter()
    .all(|edge| edge.is_some_and(is_storable));
    if fits {
        Ok(day)
    } else {
        Err(InvalidValue::UnstorableDay(day))
    }
}

/// Checks the first and last of `slots` timestamps `step` apart, so every one between
/// them is storable too.
fn storable_series(
    start: DateTime<Utc>,
    step: TimeDelta,
    slots: usize,
) -> Result<(), InvalidValue> {
    let Some(last_slot) = slots.checked_sub(1) else {
        return Ok(());
    };
    let last = i32::try_from(last_slot)
        .ok()
        .and_then(|slot| step.checked_mul(slot))
        .and_then(|span| start.checked_add_signed(span));
    if is_storable(start) && last.is_some_and(is_storable) {
        Ok(())
    } else {
        Err(InvalidValue::UnstorableSeries { start, step, slots })
    }
}

/// `start`, then every `step` after it.
fn every(start: DateTime<Utc>, step: TimeDelta) -> impl Iterator<Item = DateTime<Utc>> {
    std::iter::successors(Some(start), move |timestamp| {
        timestamp.checked_add_signed(step)
    })
}

/// Pairs each non-null item with its timestamp. Null items still take up their slot.
pub(super) fn expand_sample(sample: &Sample) -> Result<Vec<(DateTime<Utc>, f64)>, InvalidValue> {
    let step = std::time::Duration::try_from_secs_f64(sample.interval)
        .ok()
        .and_then(|duration| TimeDelta::from_std(duration).ok())
        .filter(|step| !step.is_zero())
        .ok_or(InvalidValue::InvalidSampleInterval(sample.interval))?;
    let start = sample.timestamp.to_utc();
    storable_series(start, step, sample.items.len())?;

    Ok(every(start, step)
        .zip(&sample.items)
        .filter_map(|(timestamp, item)| item.map(|value| (timestamp, value)))
        .collect())
}

/// Decodes a string with one code character per 5-minute slot.
pub(super) fn expand_codes<T: TryFrom<char, Error = InvalidValue>>(
    codes: &str,
    start: DateTime<Utc>,
) -> Result<Vec<(DateTime<Utc>, T)>, InvalidValue> {
    storable_series(start, FIVE_MINUTES, codes.chars().count())?;
    every(start, FIVE_MINUTES)
        .zip(codes.chars())
        .map(|(timestamp, code)| T::try_from(code).map(|value| (timestamp, value)))
        .collect()
}

#[cfg(test)]
pub(super) mod test_support {
    use chrono::{DateTime, FixedOffset, NaiveDate, Utc};

    use crate::domain::units::Score;

    pub fn utc(timestamp: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(timestamp).unwrap().to_utc()
    }

    pub fn local(timestamp: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(timestamp).unwrap()
    }

    pub fn day(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    pub fn score_of(value: f64) -> Score {
        Score::try_from(value).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::test_support::utc;
    use super::*;
    use crate::domain::sleep::SleepStage;
    use crate::oura::model::ring::RingBatteryRow;
    use crate::strategies::{any_timestamp, timestamp};

    fn battery(level: i64) -> RingBatteryRow {
        RingBatteryRow {
            timestamp: utc("2024-06-01T10:00:00Z"),
            level,
            charging: None,
            in_charger: None,
        }
    }

    #[test]
    fn batch_keeps_good_documents_when_one_fails() {
        let responses = OuraResponses {
            ring_batteries: vec![battery(101), battery(80)],
            ..OuraResponses::default()
        };

        let (batch, errors) = OuraBatch::from_oura(&responses);

        assert_eq!(batch.ring_batteries.len(), 1);
        assert_eq!(
            errors,
            vec![ConvertError {
                document: "ring battery at 2024-06-01 10:00:00 UTC".to_owned(),
                error: InvalidValue::OutOfRange(OutOfRange::new(101)),
            }]
        );
    }

    #[test]
    fn days_are_storable_three_days_inside_the_nanosecond_range() {
        // i64 nanoseconds run from 1677-09-21T00:12:43Z to 2262-04-11T23:47:16Z.
        let day = |value: &str| value.parse::<NaiveDate>().unwrap();
        assert!(storable_day(day("1677-09-24")).is_err());
        assert!(storable_day(day("1677-09-25")).is_ok());
        assert!(storable_day(day("2262-04-08")).is_ok());
        assert_eq!(
            storable_day(day("2262-04-09")),
            Err(InvalidValue::UnstorableDay(day("2262-04-09")))
        );
    }

    fn sample(start: DateTime<Utc>, interval: f64, items: &[Option<f64>]) -> Sample {
        Sample {
            interval,
            items: items.to_vec(),
            timestamp: start.fixed_offset(),
        }
    }

    proptest! {
        #[test]
        fn sample_items_keep_their_slot_and_nulls_are_left_out(
            start in timestamp(),
            seconds in 1..=3600i32,
            items in proptest::collection::vec(proptest::option::of(-1e6..1e6f64), 0..300),
        ) {
            let step = TimeDelta::seconds(i64::from(seconds));
            let expected: Vec<(DateTime<Utc>, f64)> = items
                .iter()
                .enumerate()
                .filter_map(|(slot, item)| {
                    let slot = i32::try_from(slot).unwrap();
                    item.map(|value| (start + step * slot, value))
                })
                .collect();

            prop_assert_eq!(expand_sample(&sample(start, f64::from(seconds), &items)), Ok(expected));
        }

        #[test]
        fn any_sample_expands_completely_or_reports_why_not(
            start in any_timestamp(),
            interval in any::<f64>(),
            items in proptest::collection::vec(proptest::option::of(any::<f64>()), 0..50),
        ) {
            match expand_sample(&sample(start, interval, &items)) {
                Ok(expanded) => {
                    prop_assert!(interval > 0.0);
                    // Bits, as NaN is not equal to itself.
                    let values: Vec<u64> = expanded.iter().map(|(_, value)| value.to_bits()).collect();
                    let items: Vec<u64> = items.iter().flatten().map(|value| value.to_bits()).collect();
                    prop_assert_eq!(values, items);
                    prop_assert!(expanded.iter().all(|(timestamp, _)| is_storable(*timestamp)));
                    prop_assert!(expanded.first().is_none_or(|(first, _)| *first >= start));
                    prop_assert!(expanded.windows(2).all(|pair| pair[0].0 < pair[1].0));
                }
                Err(InvalidValue::InvalidSampleInterval(reported)) => {
                    prop_assert_eq!(reported.to_bits(), interval.to_bits());
                    // From a millisecond to a year, every interval is accepted.
                    prop_assert!(!(1e-3..=3.2e7).contains(&interval));
                }
                Err(InvalidValue::UnstorableSeries { start: reported, slots, .. }) => {
                    prop_assert_eq!(reported, start);
                    prop_assert_eq!(slots, items.len());
                }
                Err(error) => prop_assert!(false, "unexpected error {}", error),
            }
        }

        #[test]
        fn a_series_is_storable_when_its_first_and_last_values_are(
            start in any_timestamp(),
            seconds in 1..=3600i64,
            slots in 0..2000usize,
        ) {
            let step = TimeDelta::seconds(seconds);
            let every_slot_fits = every(start, step)
                .take(slots)
                .filter(|timestamp| is_storable(*timestamp))
                .count()
                == slots;
            prop_assert_eq!(storable_series(start, step, slots).is_ok(), every_slot_fits);
        }

        #[test]
        fn codes_take_five_minutes_each_and_an_unknown_one_fails(
            start in timestamp(),
            codes in prop_oneof!["[1-4]{0,300}", "[0-9a-z]{0,300}"],
        ) {
            let expanded = expand_codes::<SleepStage>(&codes, start);

            match codes.chars().find(|code| SleepStage::try_from(*code).is_err()) {
                Some(unknown) => prop_assert_eq!(expanded, Err(InvalidValue::UnknownCode(unknown))),
                None => {
                    let expanded = expanded.unwrap();
                    prop_assert_eq!(expanded.len(), codes.chars().count());
                    for (slot, (timestamp, _)) in expanded.iter().enumerate() {
                        prop_assert_eq!(*timestamp, start + FIVE_MINUTES * i32::try_from(slot).unwrap());
                    }
                }
            }
        }

        #[test]
        fn seconds_are_any_non_negative_duration_chrono_holds(value in any::<i64>()) {
            match seconds(value) {
                Ok(duration) => prop_assert_eq!(duration.num_seconds(), value),
                Err(error) => prop_assert_eq!(error, OutOfRange::new(value)),
            }
            prop_assert_eq!(seconds(value).is_ok(), (0..=i64::MAX / 1000).contains(&value));
        }
    }
}
