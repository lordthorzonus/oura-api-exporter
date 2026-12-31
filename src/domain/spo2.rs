//! Blood oxygen during sleep.

use chrono::NaiveDate;

use super::convert::{InvalidValue, storable_day};
use super::units::{EventsPerHour, Percent};
use crate::oura::model::spo2::DailySpo2Document;

#[derive(Debug, Clone, PartialEq)]
pub struct Spo2 {
    pub day: NaiveDate,
    /// Average blood oxygen saturation during sleep.
    pub average: Option<Percent>,
    pub breathing_disturbance_index: Option<EventsPerHour>,
}

// Built from Oura API documents.

impl TryFrom<&DailySpo2Document> for Spo2 {
    type Error = InvalidValue;

    fn try_from(document: &DailySpo2Document) -> Result<Spo2, InvalidValue> {
        let average = document.spo2_percentage.as_ref().map(|spo2| spo2.average);
        Ok(Spo2 {
            day: storable_day(document.day)?,
            average: average.map(Percent::try_from).transpose()?,
            breathing_disturbance_index: document
                .breathing_disturbance_index
                .map(EventsPerHour::try_from)
                .transpose()?,
        })
    }
}
