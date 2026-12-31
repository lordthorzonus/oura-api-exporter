use std::fmt;

use chrono::{DateTime, FixedOffset, NaiveDate, Utc};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct HeartRateRow {
    pub timestamp: DateTime<Utc>,
    /// Any integer, as the spec allows; the domain checks it, so one odd row cannot fail a page.
    pub bpm: i64,
    /// One of `awake`, `workout`, `rest`, `sleep`, `live`, `session`; the domain decodes it.
    pub source: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CardiovascularAgeDocument {
    pub day: NaiveDate,
    pub vascular_age: Option<i64>,
    pub pulse_wave_velocity: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Vo2MaxDocument {
    pub day: NaiveDate,
    pub timestamp: DateTime<FixedOffset>,
    pub vo2_max: i64,
}

/// Names the document in conversion errors.
impl fmt::Display for CardiovascularAgeDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cardiovascular age of {}", self.day)
    }
}

/// Names the row in conversion errors.
impl fmt::Display for HeartRateRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "heart rate at {}", self.timestamp)
    }
}

/// Names the document in conversion errors.
impl fmt::Display for Vo2MaxDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VO2max of {}", self.day)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oura::model::Page;

    #[test]
    fn heart_rate_page_accepts_any_source() {
        let json = r#"{
            "data": [
                {"timestamp": "2024-06-01T10:00:00.000Z", "timestamp_unix": 1717236000, "bpm": 61, "source": "workout", "producer_timestamp": 1},
                {"timestamp": "2024-06-01T10:05:00+00:00", "timestamp_unix": 1717236300, "bpm": 62, "source": "something_new"}
            ],
            "next_token": "abc"
        }"#;

        let page: Page<HeartRateRow> = serde_json::from_str(json).unwrap();

        assert_eq!(page.next_token.as_deref(), Some("abc"));
        assert_eq!(page.data[0].source, "workout");
        assert_eq!(page.data[1].source, "something_new");
    }
}
