//! Fetches a person's history in 30-day chunks, oldest first, through the normal poll path.
//!
//! Reruns are safe: points that are already stored are written again with the same
//! timestamps and values. A failed chunk stops the run; starting again from that chunk's
//! date continues where it stopped.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use thiserror::Error;
use tracing::{error, info};

use crate::config::PersonId;
use crate::error_chain;
use crate::exporters::ExportMode;
use crate::metrics::Metrics;
use crate::poller::PersonPoller;
use crate::time_range::time_chunks;

/// Matches the longest heart rate range Oura accepts, so each chunk is one request per page.
const CHUNK: TimeDelta = TimeDelta::days(30);

#[derive(Debug, Clone, PartialEq)]
pub enum BackfillStatus {
    Running {
        from: NaiveDate,
        chunks_done: usize,
        chunks_total: usize,
        lines_written: usize,
    },
    Finished {
        from: NaiveDate,
        finished_at: DateTime<Utc>,
        lines_written: usize,
    },
    Failed {
        from: NaiveDate,
        failed_chunk_start: DateTime<Utc>,
        error: String,
    },
}

#[derive(Debug, Error, PartialEq)]
pub enum BackfillError {
    #[error("no person '{0}' in the configuration")]
    UnknownPerson(PersonId),

    #[error("a backfill for '{0}' is already running")]
    AlreadyRunning(PersonId),

    #[error("start date {0} is not in the past")]
    NotInPast(NaiveDate),
}

#[derive(Debug)]
pub struct Backfiller {
    pollers: BTreeMap<PersonId, PersonPoller>,
    statuses: Mutex<HashMap<PersonId, BackfillStatus>>,
    metrics: Arc<Metrics>,
}

impl Backfiller {
    pub fn new(pollers: Vec<PersonPoller>, metrics: Arc<Metrics>) -> Backfiller {
        Backfiller {
            pollers: pollers
                .into_iter()
                .map(|poller| (poller.person().clone(), poller))
                .collect(),
            statuses: Mutex::new(HashMap::new()),
            metrics,
        }
    }

    pub fn status(&self, person: &PersonId) -> Option<BackfillStatus> {
        self.statuses().get(person).cloned()
    }

    /// Starts a backfill in the background.
    pub fn start(
        self: &Arc<Self>,
        person: &PersonId,
        from: NaiveDate,
    ) -> Result<(), BackfillError> {
        let poller = self
            .pollers
            .get(person)
            .cloned()
            .ok_or_else(|| BackfillError::UnknownPerson(person.clone()))?;
        let chunks = time_chunks(from.and_time(NaiveTime::MIN).and_utc(), Utc::now(), CHUNK);
        if chunks.is_empty() {
            return Err(BackfillError::NotInPast(from));
        }

        let mut statuses = self.statuses();
        if matches!(statuses.get(person), Some(BackfillStatus::Running { .. })) {
            return Err(BackfillError::AlreadyRunning(person.clone()));
        }
        self.metrics.backfill_running(person, true);
        statuses.insert(
            person.clone(),
            BackfillStatus::Running {
                from,
                chunks_done: 0,
                chunks_total: chunks.len(),
                lines_written: 0,
            },
        );

        let backfiller = Arc::clone(self);
        tokio::spawn(async move { backfiller.run(poller, from, chunks).await });
        Ok(())
    }

    async fn run(
        &self,
        poller: PersonPoller,
        from: NaiveDate,
        chunks: Vec<(DateTime<Utc>, DateTime<Utc>)>,
    ) {
        let person = poller.person().clone();
        let chunks_total = chunks.len();
        let mut lines_written = 0;
        info!(%person, %from, chunks_total, "backfill started");

        for (index, (start, end)) in chunks.into_iter().enumerate() {
            let polled = poller.poll(start, end, ExportMode::Backfill).await;
            self.metrics.backfill_chunk(&person, &polled);
            match polled {
                Ok(summary) => {
                    lines_written += summary.exported.lines;
                    info!(%person, %start, %end, ?summary, "backfill chunk done");
                    self.set(
                        &person,
                        BackfillStatus::Running {
                            from,
                            chunks_done: index + 1,
                            chunks_total,
                            lines_written,
                        },
                    );
                }
                Err(poll_error) => {
                    let message = error_chain(&poll_error);
                    error!(%person, %start, error = %message, "backfill failed");
                    self.set(
                        &person,
                        BackfillStatus::Failed {
                            from,
                            failed_chunk_start: start,
                            error: message,
                        },
                    );
                    return;
                }
            }
        }

        info!(%person, lines_written, "backfill finished");
        self.set(
            &person,
            BackfillStatus::Finished {
                from,
                finished_at: Utc::now(),
                lines_written,
            },
        );
    }

    fn set(&self, person: &PersonId, status: BackfillStatus) {
        self.metrics
            .backfill_running(person, matches!(status, BackfillStatus::Running { .. }));
        self.statuses().insert(person.clone(), status);
    }

    /// Never held across an `.await`, so a plain mutex. Each update replaces a whole status,
    /// so one left by a panicking thread is still consistent.
    fn statuses(&self) -> MutexGuard<'_, HashMap<PersonId, BackfillStatus>> {
        self.statuses.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
