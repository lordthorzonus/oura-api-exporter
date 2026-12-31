//! The ring itself.

use chrono::{DateTime, Utc};

use super::convert::{InvalidValue, storable};
use super::units::Percent;
use crate::oura::model::ring::{RingBatteryRow, RingConfigurationDocument};

#[derive(Debug, Clone, PartialEq)]
pub struct RingBattery {
    pub timestamp: DateTime<Utc>,
    pub level: Percent,
    pub charging: Option<bool>,
    pub in_charger: Option<bool>,
}

/// The ring a person wears. Oura's values stay as it spells them, such as `gen4` or
/// `stealth_black`: they are only shown, never acted on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ring {
    pub hardware_type: Option<String>,
    pub design: Option<String>,
    pub color: Option<String>,
    pub firmware_version: Option<String>,
    /// US ring size.
    pub size: Option<i64>,
    pub set_up_at: Option<DateTime<Utc>>,
}

impl Ring {
    /// The ring set up most recently, which is the one being worn.
    pub fn current(documents: &[RingConfigurationDocument]) -> Option<Ring> {
        documents
            .iter()
            .max_by_key(|document| document.set_up_at)
            .map(Ring::from)
    }

    /// Such as "Oura Ring Gen4".
    pub fn model(&self) -> String {
        match &self.hardware_type {
            Some(hardware) => format!("Oura Ring {}", readable(hardware)),
            None => "Oura Ring".to_owned(),
        }
    }

    /// Design, color and size, such as "Horizon, stealth black, size 11".
    pub fn appearance(&self) -> Option<String> {
        let parts: Vec<String> = [
            self.design
                .as_deref()
                .map(|design| design.replace('_', " ")),
            self.color.as_deref().map(|color| color.replace('_', " ")),
            self.size.map(|size| format!("size {size}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| readable(&parts.join(", ")))
    }
}

/// `stealth_black` becomes "Stealth black".
fn readable(value: &str) -> String {
    let spaced = value.replace('_', " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

// Built from Oura API documents.

impl TryFrom<&RingBatteryRow> for RingBattery {
    type Error = InvalidValue;

    fn try_from(row: &RingBatteryRow) -> Result<RingBattery, InvalidValue> {
        Ok(RingBattery {
            timestamp: storable(row.timestamp)?,
            level: Percent::try_from(row.level)?,
            charging: row.charging,
            in_charger: row.in_charger,
        })
    }
}

impl From<&RingConfigurationDocument> for Ring {
    fn from(document: &RingConfigurationDocument) -> Ring {
        Ring {
            hardware_type: document.hardware_type.clone(),
            design: document.design.clone(),
            color: document.color.clone(),
            firmware_version: document.firmware_version.clone(),
            size: document.size,
            set_up_at: document.set_up_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::convert::test_support::utc;

    fn document(
        id: &str,
        hardware_type: &str,
        set_up_at: Option<&str>,
    ) -> RingConfigurationDocument {
        RingConfigurationDocument {
            id: id.to_owned(),
            color: Some("stealth_black".to_owned()),
            design: Some("horizon".to_owned()),
            firmware_version: Some("2.14.0".to_owned()),
            hardware_type: Some(hardware_type.to_owned()),
            set_up_at: set_up_at.map(utc),
            size: Some(11),
        }
    }

    #[test]
    fn current_ring_is_the_one_set_up_last() {
        let ring = Ring::current(&[
            document("old", "gen3", Some("2022-01-01T00:00:00Z")),
            document("unknown", "gen2", None),
            document("new", "gen4", Some("2026-11-03T18:12:00Z")),
            document("middle", "gen3", Some("2024-05-01T00:00:00Z")),
        ]);

        assert_eq!(
            ring.map(|ring| ring.model()),
            Some("Oura Ring Gen4".to_owned())
        );
        assert_eq!(Ring::current(&[]), None);
    }

    #[test]
    fn appearance_lists_what_oura_reported() {
        let ring = Ring::from(&document("r", "gen4", None));
        assert_eq!(
            ring.appearance().as_deref(),
            Some("Horizon, stealth black, size 11")
        );

        let bare = Ring {
            design: None,
            color: None,
            size: None,
            ..ring
        };
        assert_eq!(bare.appearance(), None);
    }
}
