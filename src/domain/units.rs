//! Units of measurement, so a value always says what it is.
//!
//! Types with an invariant (`Score`, `Percent`) can only be built through `TryFrom`, which
//! checks it; the domain's `TryFrom` impls do that once, when a value is built. The rest wrap the number as
//! Oura reports it, and those Oura reports as integers convert from `i64` without loss.
//! Durations are `chrono::TimeDelta`.

use std::fmt;

use thiserror::Error;

/// The value does not fit the unit.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("value {0} is out of range")]
pub struct OutOfRange(String);

impl OutOfRange {
    pub fn new(value: impl fmt::Display) -> OutOfRange {
        OutOfRange(value.to_string())
    }
}

/// Every Oura integer fits in an i32, and every i32 converts to f64 without loss.
fn exact_f64(value: i64) -> Result<f64, OutOfRange> {
    i32::try_from(value)
        .map(f64::from)
        .map_err(|_| OutOfRange::new(value))
}

fn zero_to_hundred(value: f64) -> Result<f64, OutOfRange> {
    if (0.0..=100.0).contains(&value) {
        Ok(value)
    } else {
        Err(OutOfRange::new(value))
    }
}

/// An Oura score or score contributor, 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Score(f64);

impl TryFrom<f64> for Score {
    type Error = OutOfRange;

    fn try_from(value: f64) -> Result<Score, OutOfRange> {
        zero_to_hundred(value).map(Score)
    }
}

impl TryFrom<i64> for Score {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<Score, OutOfRange> {
        Score::try_from(exact_f64(value)?)
    }
}

impl Score {
    pub fn get(self) -> f64 {
        self.0
    }
}

/// A percentage, 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Percent(f64);

impl TryFrom<f64> for Percent {
    type Error = OutOfRange;

    fn try_from(value: f64) -> Result<Percent, OutOfRange> {
        zero_to_hundred(value).map(Percent)
    }
}

impl TryFrom<i64> for Percent {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<Percent, OutOfRange> {
        Percent::try_from(exact_f64(value)?)
    }
}

impl Percent {
    pub fn get(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct BeatsPerMinute(pub f64);

impl TryFrom<i64> for BeatsPerMinute {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<BeatsPerMinute, OutOfRange> {
        exact_f64(value).map(BeatsPerMinute)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Milliseconds(pub f64);

impl TryFrom<i64> for Milliseconds {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<Milliseconds, OutOfRange> {
        exact_f64(value).map(Milliseconds)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct BreathsPerMinute(pub f64);

/// A temperature difference, such as the deviation from a person's baseline.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct CelsiusDelta(pub f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kilocalories(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Meters(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Steps(pub i64);

/// Energy use relative to resting; 1 MET is sitting still.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MetabolicEquivalent(pub f64);

/// MET multiplied by minutes spent at that level.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MetMinutes(pub f64);

impl TryFrom<i64> for MetMinutes {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<MetMinutes, OutOfRange> {
        exact_f64(value).map(MetMinutes)
    }
}

/// VO2max: milliliters of oxygen per kilogram of body weight per minute.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MillilitersPerKilogramMinute(pub f64);

impl TryFrom<i64> for MillilitersPerKilogramMinute {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<MillilitersPerKilogramMinute, OutOfRange> {
        exact_f64(value).map(MillilitersPerKilogramMinute)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct MetersPerSecond(pub f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Years(pub i64);

/// Breathing disturbances per hour of sleep.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct EventsPerHour(pub f64);

impl TryFrom<i64> for EventsPerHour {
    type Error = OutOfRange;

    fn try_from(value: i64) -> Result<EventsPerHour, OutOfRange> {
        exact_f64(value).map(EventsPerHour)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn score_and_percent_only_exist_between_0_and_100() {
        assert_eq!(Score::try_from(100.0).map(Score::get), Ok(100.0));
        assert_eq!(Score::try_from(100.5), Err(OutOfRange::new(100.5)));
        assert_eq!(Percent::try_from(-1_i64), Err(OutOfRange::new(-1)));
        assert!(Percent::try_from(f64::NAN).is_err());
    }

    #[test]
    fn integers_beyond_i32_are_out_of_range() {
        assert_eq!(Milliseconds::try_from(60_i64), Ok(Milliseconds(60.0)));
        assert_eq!(
            BeatsPerMinute::try_from(i64::MAX),
            Err(OutOfRange::new(i64::MAX))
        );
    }

    proptest! {
        #[test]
        fn a_score_or_percent_is_any_number_from_0_to_100(value in any::<f64>()) {
            let expected = if (0.0..=100.0).contains(&value) {
                Ok(value)
            } else {
                Err(OutOfRange::new(value))
            };
            prop_assert_eq!(Score::try_from(value).map(Score::get), expected.clone());
            prop_assert_eq!(Percent::try_from(value).map(Percent::get), expected);
        }

        #[test]
        fn an_integer_score_or_percent_is_0_to_100(value in prop_oneof![-10..=110i64, any::<i64>()]) {
            let valid = (0..=100).contains(&value);
            prop_assert_eq!(Score::try_from(value).is_ok(), valid);
            prop_assert_eq!(Percent::try_from(value).is_ok(), valid);
        }

        #[test]
        fn integers_convert_exactly_while_they_fit_an_i32(value in any::<i64>()) {
            let expected = i32::try_from(value).map(f64::from).map_err(|_| OutOfRange::new(value));
            prop_assert_eq!(BeatsPerMinute::try_from(value).map(|bpm| bpm.0), expected.clone());
            prop_assert_eq!(Milliseconds::try_from(value).map(|ms| ms.0), expected);
        }
    }
}
