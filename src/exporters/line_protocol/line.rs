//! The line protocol format: building lines, rendering them, and remembering what was
//! written.

use std::collections::HashSet;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};

use chrono::{DateTime, TimeDelta, Utc};
use thiserror::Error;

use crate::config::Person;
use crate::domain::units::{
    BeatsPerMinute, BreathsPerMinute, CelsiusDelta, EventsPerHour, Kilocalories, MetMinutes,
    MetabolicEquivalent, Meters, MetersPerSecond, MillilitersPerKilogramMinute, Milliseconds,
    Percent, Score, Steps, Years,
};

/// Line protocol timestamps are nanoseconds in an i64, which ends in 2262.
#[derive(Debug, Clone, Error, PartialEq)]
#[error("timestamp {0} cannot be written in nanoseconds")]
pub struct TimestampOutOfRange(pub DateTime<Utc>);

/// Turns a domain value into line protocol lines. Lines borrow tag values, such as the
/// person id, instead of copying them.
pub trait ToLineProtocol {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>>;
}

impl<T: ToLineProtocol> ToLineProtocol for [T] {
    fn to_lines<'a>(&'a self, person: &'a Person) -> impl IntoIterator<Item = Line<'a>> {
        self.iter().flat_map(|item| item.to_lines(person))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldValue {
    Float(f64),
    Integer(i64),
}

impl From<f64> for FieldValue {
    fn from(value: f64) -> FieldValue {
        FieldValue::Float(value)
    }
}

impl From<i64> for FieldValue {
    fn from(value: i64) -> FieldValue {
        FieldValue::Integer(value)
    }
}

impl From<bool> for FieldValue {
    fn from(value: bool) -> FieldValue {
        FieldValue::Integer(i64::from(value))
    }
}

impl From<Score> for FieldValue {
    fn from(value: Score) -> FieldValue {
        FieldValue::Float(value.get())
    }
}

impl From<Percent> for FieldValue {
    fn from(value: Percent) -> FieldValue {
        FieldValue::Float(value.get())
    }
}

/// Units that wrap their number directly. The field name carries the unit, for example
/// `bpm` or `ml_per_kg_minute`.
macro_rules! unit_field_value {
    ($($unit:ty),* $(,)?) => {
        $(impl From<$unit> for FieldValue {
            fn from(value: $unit) -> FieldValue {
                FieldValue::from(value.0)
            }
        })*
    };
}

unit_field_value!(
    BeatsPerMinute,
    BreathsPerMinute,
    CelsiusDelta,
    EventsPerHour,
    Kilocalories,
    MetMinutes,
    MetabolicEquivalent,
    Meters,
    MetersPerSecond,
    MillilitersPerKilogramMinute,
    Milliseconds,
    Steps,
    Years,
);

/// Durations are written in whole seconds; fields holding them end in `_seconds`.
pub fn seconds(duration: TimeDelta) -> i64 {
    duration.num_seconds()
}

impl FieldValue {
    /// Line protocol has no NaN or infinity, so those fields are left out.
    fn is_writable(self) -> bool {
        match self {
            FieldValue::Float(value) => value.is_finite(),
            FieldValue::Integer(_) => true,
        }
    }
}

impl fmt::Display for FieldValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FieldValue::Float(value) => write!(f, "{value}"),
            FieldValue::Integer(value) => write!(f, "{value}i"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line<'a> {
    measurement: &'static str,
    tags: Vec<(&'static str, &'a str)>,
    fields: Vec<(&'static str, FieldValue)>,
    timestamp: DateTime<Utc>,
}

impl<'a> Line<'a> {
    pub fn new(measurement: &'static str, timestamp: DateTime<Utc>) -> Line<'a> {
        Line {
            measurement,
            tags: Vec::new(),
            fields: Vec::new(),
            timestamp,
        }
    }

    pub fn tag(mut self, key: &'static str, value: &'a str) -> Line<'a> {
        self.tags.push((key, value));
        self
    }

    pub fn field(mut self, key: &'static str, value: impl Into<FieldValue>) -> Line<'a> {
        self.fields.push((key, value.into()));
        self
    }

    /// Leaves the field out when there is no value, as line protocol has no null.
    pub fn optional_field(
        self,
        key: &'static str,
        value: Option<impl Into<FieldValue>>,
    ) -> Line<'a> {
        match value {
            Some(value) => self.field(key, value),
            None => self,
        }
    }

    /// The timestamp in nanoseconds, or `None` when no field can be written; a line needs
    /// at least one.
    fn nanoseconds(&self) -> Result<Option<i64>, TimestampOutOfRange> {
        if !self.fields.iter().any(|(_, value)| value.is_writable()) {
            return Ok(None);
        }
        self.timestamp
            .timestamp_nanos_opt()
            .map(Some)
            .ok_or(TimestampOutOfRange(self.timestamp))
    }

    fn write(&self, nanoseconds: i64, out: &mut impl fmt::Write) -> fmt::Result {
        out.write_str(self.measurement)?;
        for (key, value) in &self.tags {
            write!(out, ",{key}=")?;
            write_escaped_tag(value, out)?;
        }
        let fields = self.fields.iter().filter(|(_, value)| value.is_writable());
        for (index, (key, value)) in fields.enumerate() {
            let separator = if index == 0 { ' ' } else { ',' };
            write!(out, "{separator}{key}={value}")?;
        }
        writeln!(out, " {nanoseconds}")
    }
}

fn write_escaped_tag(value: &str, out: &mut impl fmt::Write) -> fmt::Result {
    for c in value.chars() {
        if matches!(c, ',' | '=' | ' ') {
            out.write_char('\\')?;
        }
        out.write_char(c)?;
    }
    Ok(())
}

/// Hashes of the lines of one poll's window that every database accepted. Each poll's
/// window overlaps the last one, so most of its lines are already written; skipping those
/// leaves the new and changed ones. A changed value is a different line with a different
/// hash, so updated daily documents are written again.
///
/// The hashes never leave the process, so a hasher that differs between Rust versions is
/// fine. With 64 bits and tens of thousands of lines, a collision, which would skip a line,
/// is about one in 10^10.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written(HashSet<u64>);

impl Written {
    fn contains(&self, hash: u64) -> bool {
        self.0.contains(&hash)
    }
}

fn line_hash(line: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    line.hash(&mut hasher);
    hasher.finish()
}

pub(super) struct Text {
    /// Each line ends in a newline.
    pub(super) text: String,
    pub(super) lines: usize,
    pub(super) unchanged: usize,
    pub(super) window: Written,
}

pub(super) fn render_text<T: ToLineProtocol + ?Sized>(
    person: &Person,
    value: &T,
    written: Option<&Written>,
) -> Result<Text, TimestampOutOfRange> {
    let mut text = Text {
        text: String::new(),
        lines: 0,
        unchanged: 0,
        window: Written::default(),
    };
    let mut line_text = String::new();
    for line in value.to_lines(person) {
        let Some(nanoseconds) = line.nanoseconds()? else {
            continue;
        };
        line_text.clear();
        #[expect(clippy::expect_used, reason = "writing to a String does not fail")]
        line.write(nanoseconds, &mut line_text)
            .expect("writing to a String does not fail");
        let hash = line_hash(&line_text);
        text.window.0.insert(hash);
        if written.is_some_and(|written| written.contains(hash)) {
            text.unchanged += 1;
        } else {
            text.text.push_str(&line_text);
            text.lines += 1;
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::strategies::any_timestamp;

    fn timestamp() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2024-06-01T10:00:00Z")
            .unwrap()
            .to_utc()
    }

    /// Renders one line the way [`render_text`] does.
    fn rendered(line: &Line<'_>) -> Option<String> {
        let nanoseconds = line.nanoseconds().unwrap()?;
        let mut text = String::new();
        line.write(nanoseconds, &mut text).unwrap();
        Some(text)
    }

    #[test]
    fn renders_tags_fields_and_nanosecond_timestamp() {
        let line = Line::new("m", timestamp())
            .tag("person", "alice")
            .field("float", 61.5)
            .field("nan", f64::NAN)
            .field("integer", 3_i64)
            .field("flag", true)
            .optional_field("missing", None::<i64>);

        assert_eq!(
            rendered(&line).as_deref(),
            Some("m,person=alice float=61.5,integer=3i,flag=1i 1717236000000000000\n")
        );
    }

    #[test]
    fn line_without_fields_is_not_rendered() {
        let line = Line::new("m", timestamp())
            .tag("person", "alice")
            .field("nan", f64::NAN);

        assert_eq!(rendered(&line), None);
    }

    #[test]
    fn escapes_tag_values() {
        let line = Line::new("m", timestamp())
            .tag("name", "a b,c=d")
            .field("value", 1_i64);

        assert_eq!(
            rendered(&line).as_deref(),
            Some("m,name=a\\ b\\,c\\=d value=1i 1717236000000000000\n")
        );
    }

    #[test]
    fn written_lines_are_skipped_and_changed_ones_are_not() {
        let person = crate::config::Person {
            id: crate::config::PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        };
        let battery = |at: &str, level: f64| crate::domain::ring::RingBattery {
            timestamp: DateTime::parse_from_rfc3339(at).unwrap().to_utc(),
            level: crate::domain::units::Percent::try_from(level).unwrap(),
            charging: None,
            in_charger: None,
        };
        let first = [
            battery("2024-06-01T10:00:00Z", 67.0),
            battery("2024-06-01T10:05:00Z", 66.0),
        ];
        let written = render_text(&person, first.as_slice(), None).unwrap().window;

        // The first line again, the second changed, and a new third.
        let second = [
            battery("2024-06-01T10:00:00Z", 67.0),
            battery("2024-06-01T10:05:00Z", 65.0),
            battery("2024-06-01T10:10:00Z", 64.0),
        ];
        let text = render_text(&person, second.as_slice(), Some(&written)).unwrap();

        assert_eq!(
            text.text,
            "oura_ring_battery,person=alice percent=65 1717236300000000000\n\
             oura_ring_battery,person=alice percent=64 1717236600000000000\n"
        );
        assert_eq!((text.lines, text.unchanged), (2, 1));
        // The window holds every line of this poll, so the next one skips all three.
        assert_eq!(text.window.0.len(), 3);
    }

    /// Splits on `separator` where it is not escaped, keeping the escapes.
    fn split_unescaped(text: &str, separator: char) -> Vec<String> {
        let mut parts = vec![String::new()];
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            let part = parts.last_mut().unwrap();
            match c {
                '\\' => {
                    part.push(c);
                    part.extend(chars.next());
                }
                c if c == separator => parts.push(String::new()),
                c => part.push(c),
            }
        }
        parts
    }

    fn unescape(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.extend(chars.next()),
                c => out.push(c),
            }
        }
        out
    }

    /// A line as a database reads it, with tag values unescaped.
    #[derive(Debug, PartialEq)]
    struct ReadLine {
        measurement: String,
        tags: Vec<(String, String)>,
        fields: Vec<(String, FieldValue)>,
        nanoseconds: i64,
    }

    fn read(line: &str) -> ReadLine {
        let line = line.strip_suffix('\n').unwrap();
        assert!(!line.contains('\n'), "a newline inside the line: {line:?}");
        let sections = split_unescaped(line, ' ');
        let [series, fields, nanoseconds] = sections.as_slice() else {
            panic!("not three sections: {line:?}");
        };
        let mut series = split_unescaped(series, ',').into_iter();
        let measurement = unescape(&series.next().unwrap());
        let tags = series
            .map(|tag| {
                let [key, value] = split_unescaped(&tag, '=').try_into().unwrap();
                (unescape(&key), unescape(&value))
            })
            .collect();
        let fields = fields
            .split(',')
            .map(|field| {
                let (key, value) = field.split_once('=').unwrap();
                let value = match value.strip_suffix('i') {
                    Some(integer) => FieldValue::Integer(integer.parse().unwrap()),
                    None => FieldValue::Float(value.parse().unwrap()),
                };
                (key.to_owned(), value)
            })
            .collect();
        ReadLine {
            measurement,
            tags,
            fields,
            nanoseconds: nanoseconds.parse().unwrap(),
        }
    }

    const TAG_KEYS: [&str; 3] = ["person", "type", "source"];
    const FIELD_KEYS: [&str; 4] = ["a", "b_seconds", "c", "d"];

    fn field_value() -> impl Strategy<Value = FieldValue> {
        prop_oneof![
            any::<f64>().prop_map(FieldValue::Float),
            any::<i64>().prop_map(FieldValue::Integer),
        ]
    }

    proptest! {
        /// Tag values are person ids and fixed names, which never hold a backslash or a
        /// newline; any other character survives.
        #[test]
        fn a_line_reads_back_as_its_tags_fields_and_timestamp(
            tags in proptest::collection::vec("[^\\\\\n]{1,12}", 0..=3),
            fields in proptest::collection::vec(field_value(), 0..=4),
            timestamp in any_timestamp(),
        ) {
            let line = TAG_KEYS
                .into_iter()
                .zip(&tags)
                .fold(Line::new("m", timestamp), |line, (key, value)| line.tag(key, value));
            let line = FIELD_KEYS
                .into_iter()
                .zip(&fields)
                .fold(line, |line, (key, value)| line.field(key, *value));
            let tags: Vec<(String, String)> =
                TAG_KEYS.into_iter().map(str::to_owned).zip(tags.clone()).collect();
            let writable: Vec<(String, FieldValue)> = FIELD_KEYS
                .into_iter()
                .map(str::to_owned)
                .zip(fields)
                .filter(|(_, value)| value.is_writable())
                .collect();

            match (line.nanoseconds(), timestamp.timestamp_nanos_opt()) {
                (Ok(None), _) => prop_assert!(writable.is_empty()),
                (Err(error), None) => prop_assert_eq!(error, TimestampOutOfRange(timestamp)),
                (Ok(Some(nanoseconds)), Some(expected)) => {
                    prop_assert_eq!(nanoseconds, expected);
                    let mut text = String::new();
                    line.write(nanoseconds, &mut text).unwrap();
                    let expected = ReadLine {
                        measurement: "m".to_owned(),
                        tags,
                        fields: writable,
                        nanoseconds,
                    };
                    prop_assert_eq!(read(&text), expected);
                }
                (nanoseconds, expected) => {
                    prop_assert!(false, "nanoseconds {:?}, expected {:?}", nanoseconds, expected);
                }
            }
        }
    }
}
