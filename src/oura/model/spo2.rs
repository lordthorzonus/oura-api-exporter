use std::fmt;

use chrono::NaiveDate;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct DailySpo2Document {
    pub day: NaiveDate,
    pub breathing_disturbance_index: Option<i64>,
    pub spo2_percentage: Option<Spo2Percentage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Spo2Percentage {
    pub average: f64,
}

/// Names the document in conversion errors.
impl fmt::Display for DailySpo2Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SpO2 of {}", self.day)
    }
}
