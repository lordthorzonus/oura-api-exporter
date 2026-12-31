use std::fmt;

use chrono::{DateTime, Utc};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct RingBatteryRow {
    pub timestamp: DateTime<Utc>,
    pub level: i64,
    pub charging: Option<bool>,
    pub in_charger: Option<bool>,
}

/// One ring the account has used. Every ring ever set up is listed.
#[derive(Debug, Clone, Deserialize)]
pub struct RingConfigurationDocument {
    pub id: String,
    /// Such as `stealth_black` or `brushed_silver`.
    pub color: Option<String>,
    /// Such as `heritage` or `horizon`.
    pub design: Option<String>,
    pub firmware_version: Option<String>,
    /// Such as `gen3` or `gen4`.
    pub hardware_type: Option<String>,
    pub set_up_at: Option<DateTime<Utc>>,
    /// US ring size.
    pub size: Option<i64>,
}

/// Names the document in conversion errors.
impl fmt::Display for RingBatteryRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ring battery at {}", self.timestamp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_configuration_accepts_nulls() {
        let document: RingConfigurationDocument = serde_json::from_str(
            r#"{"id": "r1", "color": "stealth_black", "design": "horizon", "firmware_version": "2.14.0", "hardware_type": "gen4", "set_up_at": "2026-11-03T18:12:00+00:00", "size": 11}"#,
        )
        .unwrap();
        assert_eq!(document.hardware_type.as_deref(), Some("gen4"));
        assert_eq!(document.size, Some(11));

        let empty: RingConfigurationDocument = serde_json::from_str(
            r#"{"id": "r2", "color": null, "design": null, "firmware_version": null, "hardware_type": null, "set_up_at": null, "size": null}"#,
        )
        .unwrap();
        assert!(empty.set_up_at.is_none());
    }
}
