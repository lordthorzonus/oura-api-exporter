pub mod debug_log;
pub mod line_protocol;
pub mod mqtt;

use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use thiserror::Error;

use crate::config::{Config, Person, PersonId};
use crate::domain::OuraBatch;
use crate::domain::ring::Ring;
use crate::metrics::Metrics;
use line_protocol::{
    Database, Databases, LineProtocolConfigError, LineProtocolExporter, WriteError, WriteSummary,
};
use mqtt::{Availability, MqttConnection, MqttError, MqttExporter};

/// Where an export goes, for errors and metric labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exporter {
    Database(Database),
    Mqtt,
}

impl Exporter {
    pub fn name(self) -> &'static str {
        match self {
            Exporter::Database(database) => database.name(),
            Exporter::Mqtt => "mqtt",
        }
    }
}

impl fmt::Display for Exporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error(transparent)]
    Database(#[from] WriteError),

    #[error(transparent)]
    Mqtt(#[from] MqttError),
}

impl ExportError {
    /// Database failures fail the poll. MQTT only shows current values, which the next poll
    /// sends again.
    pub fn is_database(&self) -> bool {
        matches!(self, ExportError::Database(_))
    }

    pub fn exporter(&self) -> Exporter {
        match self {
            ExportError::Database(error) => Exporter::Database(error.database),
            ExportError::Mqtt(_) => Exporter::Mqtt,
        }
    }
}

/// Setting up an exporter from the configuration failed.
#[derive(Debug, Error)]
pub enum ExportersError {
    #[error("invalid {database} configuration")]
    Database {
        database: Database,
        #[source]
        source: LineProtocolConfigError,
    },

    #[error(transparent)]
    Mqtt(#[from] MqttError),
}

/// Live polls carry current values; backfill chunks carry history only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportMode {
    Live,
    Backfill,
}

/// The exporters enabled in the configuration.
#[derive(Debug)]
pub struct Exporters {
    debug_log: bool,
    databases: Option<Databases>,
    mqtt: Option<MqttExporter>,
    metrics: Arc<Metrics>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportSummary {
    pub items_logged: usize,
    /// Rendered once; each database that did not fail got all of them.
    pub lines: usize,
    /// Left out because every database already has them.
    pub lines_unchanged: usize,
    pub mqtt_messages: usize,
}

impl Exporters {
    /// The MQTT connection, when MQTT is configured, must be run for messages to be sent.
    pub fn from_config(
        http: reqwest::Client,
        config: &Config,
        metrics: Arc<Metrics>,
    ) -> Result<(Exporters, Option<MqttConnection>), ExportersError> {
        let invalid = |database| move |source| ExportersError::Database { database, source };
        let mut databases = Vec::new();
        if let Some(victoriametrics) = &config.victoriametrics {
            databases.push(
                LineProtocolExporter::victoriametrics(http.clone(), victoriametrics)
                    .map_err(invalid(Database::VictoriaMetrics))?,
            );
        }
        if let Some(influxdb) = &config.influxdb {
            databases.push(
                LineProtocolExporter::influxdb(http, influxdb)
                    .map_err(invalid(Database::InfluxDb))?,
            );
        }
        let (mqtt, connection) = match &config.mqtt {
            Some(mqtt) => {
                let (exporter, connection) =
                    MqttExporter::connect(mqtt, config.persons.to_vec(), metrics.clone())?;
                (Some(exporter), Some(connection))
            }
            None => (None, None),
        };
        let exporters = Exporters {
            debug_log: config.debug_log,
            databases: Databases::new(databases, metrics.clone()),
            mqtt,
            metrics,
        };
        Ok((exporters, connection))
    }

    pub fn is_empty(&self) -> bool {
        !self.debug_log && self.databases.is_none() && self.mqtt.is_none()
    }

    /// Runs every exporter, so one that is down does not hold back the others. Returns what
    /// was exported and the error of each exporter that failed, each also counted in
    /// `export_errors`.
    pub async fn export(
        &self,
        person: &Person,
        batch: &OuraBatch,
        mode: ExportMode,
    ) -> (ExportSummary, Vec<ExportError>) {
        let items_logged = if self.debug_log {
            debug_log::export(&person.id, batch)
        } else {
            0
        };

        let (written, database_errors) = match &self.databases {
            Some(databases) => databases.write(person, batch, mode).await,
            None => (WriteSummary::default(), Vec::new()),
        };
        let mut errors: Vec<ExportError> =
            database_errors.into_iter().map(ExportError::from).collect();
        let mqtt_messages = self
            .publish_mqtt(person, batch, mode)
            .unwrap_or_else(|error| {
                errors.push(ExportError::Mqtt(error));
                0
            });

        for error in &errors {
            self.metrics.export_failed(error.exporter());
        }
        let summary = ExportSummary {
            items_logged,
            lines: written.lines,
            lines_unchanged: written.unchanged,
            mqtt_messages,
        };
        (summary, errors)
    }

    /// Only live polls: a backfill chunk's newest values are old.
    fn publish_mqtt(
        &self,
        person: &Person,
        batch: &OuraBatch,
        mode: ExportMode,
    ) -> Result<usize, MqttError> {
        match (&self.mqtt, mode) {
            (Some(exporter), ExportMode::Live) => {
                let messages = exporter.publish(person, batch)?;
                self.metrics.mqtt_messages_queued(&person.id, messages);
                Ok(messages)
            }
            (Some(_), ExportMode::Backfill) | (None, _) => Ok(0),
        }
    }

    /// Shows the person's new ring in Home Assistant.
    pub fn ring_changed(&self, person: &Person, ring: &Ring) -> Result<(), MqttError> {
        match &self.mqtt {
            Some(exporter) => exporter.ring_changed(person, ring),
            None => Ok(()),
        }
    }

    /// Marks the person's entities unavailable in Home Assistant while no Oura account is
    /// connected. A successful live export marks them available again.
    pub fn person_not_connected(&self, person: &PersonId) -> Result<(), MqttError> {
        match &self.mqtt {
            Some(exporter) => exporter.set_availability(person, Availability::Offline),
            None => Ok(()),
        }
    }
}

/// Daily values are placed at local midnight of their day, so they line up with day
/// boundaries in graphs.
pub fn local_midnight(day: NaiveDate, timezone: Tz) -> DateTime<Utc> {
    let midnight = day.and_time(NaiveTime::MIN);
    match timezone.from_local_datetime(&midnight).earliest() {
        Some(local) => local.to_utc(),
        // Some zones skip midnight when daylight saving time starts, and Samoa skipped all
        // of 2011-12-30. The day then starts at the clock change.
        None => clock_change_into(day, timezone),
    }
}

/// The first whole second whose local date is `day` or later, found by halving: UTC
/// offsets are well within a day, so the day starts within a day of midnight UTC.
fn clock_change_into(day: NaiveDate, timezone: Tz) -> DateTime<Utc> {
    let has_begun = |instant: DateTime<Utc>| instant.with_timezone(&timezone).date_naive() >= day;
    let midnight = day.and_time(NaiveTime::MIN).and_utc();
    let mut before = midnight
        .checked_sub_signed(TimeDelta::days(1))
        .unwrap_or(DateTime::<Utc>::MIN_UTC);
    let mut after = midnight
        .checked_add_signed(TimeDelta::days(1))
        .unwrap_or(DateTime::<Utc>::MAX_UTC);
    while after - before > TimeDelta::seconds(1) {
        let middle = before + TimeDelta::seconds((after - before).num_seconds() / 2);
        if has_begun(middle) {
            after = middle;
        } else {
            before = middle;
        }
    }
    after
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn local_midnight_follows_daylight_saving_time() {
        let helsinki = chrono_tz::Europe::Helsinki;
        let day = |value: &str| value.parse::<NaiveDate>().unwrap();
        let utc = |value: &str| DateTime::parse_from_rfc3339(value).unwrap().to_utc();

        assert_eq!(
            local_midnight(day("2024-01-15"), helsinki),
            utc("2024-01-14T22:00:00Z")
        );
        assert_eq!(
            local_midnight(day("2024-07-15"), helsinki),
            utc("2024-07-14T21:00:00Z")
        );
    }

    #[test]
    fn local_midnight_skipped_by_daylight_saving_time_is_the_first_moment_of_the_day() {
        // Chile moved clocks from 00:00 to 01:00 on 2022-09-11.
        let santiago = chrono_tz::America::Santiago;
        let day = "2022-09-11".parse::<NaiveDate>().unwrap();
        let first_moment = DateTime::parse_from_rfc3339("2022-09-11T01:00:00-03:00")
            .unwrap()
            .to_utc();

        assert_eq!(local_midnight(day, santiago), first_moment);
    }

    #[test]
    fn local_midnight_skipped_east_of_utc_stays_on_its_day() {
        // Lebanon moved clocks from 00:00 to 01:00 on 2024-03-31.
        let beirut = chrono_tz::Asia::Beirut;
        let day = "2024-03-31".parse::<NaiveDate>().unwrap();
        let first_moment = DateTime::parse_from_rfc3339("2024-03-31T01:00:00+03:00")
            .unwrap()
            .to_utc();

        assert_eq!(local_midnight(day, beirut), first_moment);
    }

    proptest! {
        /// The first moment of the day, even where clocks skip midnight. A day a zone skips
        /// entirely, such as 2011-12-30 in Samoa, starts with the next one.
        #[test]
        fn local_midnight_is_the_first_moment_of_the_day(
            day in (0..365 * 200i64).prop_map(|days| NaiveDate::from_ymd_opt(1900, 1, 1).unwrap() + TimeDelta::days(days)),
            timezone in proptest::sample::select(chrono_tz::TZ_VARIANTS.to_vec()),
        ) {
            let midnight = local_midnight(day, timezone);
            let local_day = |instant: DateTime<Utc>| instant.with_timezone(&timezone).date_naive();

            prop_assert!(local_day(midnight) >= day, "{} is on {}", midnight, local_day(midnight));
            let before = midnight - TimeDelta::seconds(1);
            prop_assert!(local_day(before) < day, "{} is on {}", before, local_day(before));
        }
    }
}
