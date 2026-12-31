//! Writes InfluxDB line protocol to `/api/v2/write`, which VictoriaMetrics and InfluxDB
//! (2, 3, and 1.8's compatibility API) all accept. They differ only in the URL's query and
//! the token, which [`LineProtocolExporter::victoriametrics`] and
//! [`LineProtocolExporter::influxdb`] set up.
//!
//! VictoriaMetrics names each series `{measurement}_{field}` and turns tags into labels,
//! so `oura_heart_rate,person=alice,source=rest bpm=61` becomes
//! `oura_heart_rate_bpm{person="alice",source="rest"}`. InfluxDB keeps measurements, tags
//! and fields as written.
//!
//! - `measurements.rs`: which lines each domain type produces, its `ToLineProtocol` impl.
//! - `line.rs`: the line format, rendering, and the hashes of written lines.
//! - `write.rs`: sending a rendered body to one database.
//! - here: [`Databases`], which renders a batch once and writes it to every database.

mod line;
mod measurements;
mod write;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use thiserror::Error;

use super::ExportMode;
use crate::config::{Person, PersonId};
use crate::domain::OuraBatch;
use crate::metrics::Metrics;
pub use line::TimestampOutOfRange;
use line::Written;
use write::Body;
pub use write::{Database, LineProtocolConfigError, LineProtocolError, LineProtocolExporter};

/// Every line of `batch`, uncompressed, as a backfill writes them.
pub fn render_lines(person: &Person, batch: &OuraBatch) -> Result<String, TimestampOutOfRange> {
    line::render_text(person, batch, None).map(|text| text.text)
}

/// Writing to one database failed.
#[derive(Debug, Error)]
#[error("{database} write failed")]
pub struct WriteError {
    pub database: Database,
    #[source]
    pub source: LineProtocolError,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteSummary {
    /// Rendered once; each database that did not fail got all of them.
    pub lines: usize,
    /// Left out because every database already has them.
    pub unchanged: usize,
}

/// Every configured database. A batch is rendered once and written to each in turn. A
/// live export leaves out the lines the last one wrote to all of them, so only new and
/// changed lines are sent.
#[derive(Debug)]
pub struct Databases {
    writers: Vec<LineProtocolExporter>,
    /// Each person's lines from their last live export that every database accepted.
    written: Mutex<HashMap<PersonId, Written>>,
    metrics: Arc<Metrics>,
}

impl Databases {
    /// `None` when no database is configured.
    pub fn new(writers: Vec<LineProtocolExporter>, metrics: Arc<Metrics>) -> Option<Databases> {
        (!writers.is_empty()).then(|| Databases {
            writers,
            written: Mutex::new(HashMap::new()),
            metrics,
        })
    }

    /// Returns what was written and the error of each database that failed.
    pub async fn write(
        &self,
        person: &Person,
        batch: &OuraBatch,
        mode: ExportMode,
    ) -> (WriteSummary, Vec<WriteError>) {
        let body = match self.render(person, batch, mode) {
            Ok(body) => body,
            // No database gets anything.
            Err(error) => {
                let errors = self
                    .writers
                    .iter()
                    .map(|writer| WriteError {
                        database: writer.database(),
                        source: LineProtocolError::Render(error.clone()),
                    })
                    .collect();
                return (WriteSummary::default(), errors);
            }
        };

        let mut errors = Vec::new();
        for writer in &self.writers {
            match writer.write(&body).await {
                Ok(()) => {
                    self.metrics
                        .lines_written(&person.id, writer.database(), body.lines());
                }
                Err(source) => errors.push(WriteError {
                    database: writer.database(),
                    source,
                }),
            }
        }
        let summary = WriteSummary {
            lines: body.lines(),
            unchanged: body.unchanged(),
        };
        if errors.is_empty() && mode == ExportMode::Live {
            self.written()
                .insert(person.id.clone(), body.into_written());
        }
        (summary, errors)
    }

    /// A live export skips what the last one wrote. A backfill chunk lies outside the live
    /// window, so it writes everything and is not remembered.
    fn render(
        &self,
        person: &Person,
        batch: &OuraBatch,
        mode: ExportMode,
    ) -> Result<Body, TimestampOutOfRange> {
        match mode {
            ExportMode::Live => write::render(person, batch, self.written().get(&person.id)),
            ExportMode::Backfill => write::render(person, batch, None),
        }
    }

    /// Never held across an `.await`, so a plain mutex. Each person's entry is replaced
    /// whole, so a map left by a panicking thread is still consistent.
    fn written(&self) -> MutexGuard<'_, HashMap<PersonId, Written>> {
        self.written.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
