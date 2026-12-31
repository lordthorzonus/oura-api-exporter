//! Polls one person's Oura data on a schedule and hands it to the exporters.
//!
//! Oura data arrives late: a ring can sync hours of old samples at once, and daily documents
//! change during the day. Oura has no "changed since" query, so every poll fetches a window
//! reaching `lookback` before the end of the last successful poll, which is saved to the
//! state directory. Normally that is `lookback` back from now; after an outage of Oura, a
//! database or the exporter itself, the window grows to cover it. Exporters skip what they
//! have already written.

pub mod backfill;
pub mod status;

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::time::MissedTickBehavior;
use tracing::{error, info, warn};

use crate::config::{Person, PersonId};
use crate::domain::OuraBatch;
use crate::domain::ring::Ring;
use crate::error_chain;
use crate::exporters::{ExportError, ExportMode, ExportSummary, Exporters};
use crate::metrics::{Metrics, PollResult};
use crate::oura::auth::AuthError;
use crate::oura::client::{OuraApiError, OuraClient};
use crate::oura::endpoint::Endpoint;
use crate::state_file::StateDir;
use status::{PollOutcome, PollReport, PollStatuses, RingStatus};

#[derive(Debug, Error)]
pub enum PollError {
    #[error(transparent)]
    Oura(#[from] OuraApiError),

    /// Only database errors; MQTT errors are logged and the poll continues.
    #[error("{}", describe(.0))]
    Export(Vec<ExportError>),
}

impl PollError {
    /// The person has not connected an Oura account, which is waiting rather than failing.
    pub fn is_not_connected(&self) -> bool {
        matches!(self, PollError::Oura(error) if is_not_connected(error))
    }
}

fn is_not_connected(error: &OuraApiError) -> bool {
    matches!(error, OuraApiError::Auth(AuthError::NotConnected(_)))
}

fn describe(errors: &[ExportError]) -> String {
    let errors: Vec<String> = errors.iter().map(|error| error_chain(error)).collect();
    format!("export failed: {}", errors.join("; "))
}

/// The farthest a scheduled poll reaches back to close a gap. An older gap needs a backfill.
pub const MAX_CATCH_UP: TimeDelta = TimeDelta::days(30);

/// How often the ring configuration is fetched. It changes only when a ring is set up or
/// its firmware is updated.
const RING_REFRESH: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy)]
pub struct Schedule {
    pub interval: Duration,
    pub lookback: TimeDelta,
    /// For the first poll when no earlier one is saved.
    pub startup_lookback: TimeDelta,
}

impl Schedule {
    /// Where a scheduled poll at `now` starts. Data arrives at most `lookback` late, so a
    /// poll that succeeded up to `last_success_end` left nothing to fetch before
    /// `last_success_end - lookback`.
    pub fn window_start(
        &self,
        now: DateTime<Utc>,
        last_success_end: Option<DateTime<Utc>>,
    ) -> DateTime<Utc> {
        let start = match last_success_end {
            // `min` keeps the full lookback when the saved end is ahead of the clock.
            Some(end) => before(end, self.lookback).min(before(now, self.lookback)),
            None => before(now, self.startup_lookback),
        };
        start.max(before(now, MAX_CATCH_UP))
    }
}

/// `duration` before `instant`, or the earliest instant chrono holds when a configured
/// lookback reaches back past it.
fn before(instant: DateTime<Utc>, duration: TimeDelta) -> DateTime<Utc> {
    instant
        .checked_sub_signed(duration)
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// Saved after every successful scheduled poll as `<person>.poll.json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct PollProgress {
    last_success_end: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollSummary {
    /// Domain values of every type, after conversion.
    pub values: usize,
    pub convert_errors: usize,
    /// Endpoints skipped because the person did not grant their scope.
    pub missing_scopes: Vec<Endpoint>,
    pub exported: ExportSummary,
}

#[derive(Debug, Clone)]
pub struct PersonPoller {
    person: Person,
    client: OuraClient,
    exporters: Arc<Exporters>,
    state: StateDir,
    statuses: Arc<PollStatuses>,
    metrics: Arc<Metrics>,
}

impl PersonPoller {
    pub fn new(
        person: Person,
        client: OuraClient,
        exporters: Arc<Exporters>,
        state: StateDir,
        statuses: Arc<PollStatuses>,
        metrics: Arc<Metrics>,
    ) -> PersonPoller {
        PersonPoller {
            person,
            client,
            exporters,
            state,
            statuses,
            metrics,
        }
    }

    pub fn person(&self) -> &PersonId {
        &self.person.id
    }

    /// Polls forever, each window starting from the last successful one; see
    /// [`Schedule::window_start`].
    pub async fn run(self, schedule: Schedule) {
        let mut ticker = tokio::time::interval(schedule.interval);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let interval = TimeDelta::from_std(schedule.interval).ok();
        let mut last_success_end = self.load_progress().await;
        let mut ring = RingStatus::Unknown;
        let mut ring_checked: Option<Instant> = None;
        self.statuses.update(&self.person.id, |status| {
            status.last_success = last_success_end;
            status.next_poll = Some(Utc::now());
        });

        loop {
            ticker.tick().await;
            let end = Utc::now();
            let start = schedule.window_start(end, last_success_end);
            if let Some(last) = last_success_end
                && before(last, schedule.lookback) < start
            {
                warn!(
                    person = %self.person.id,
                    %last,
                    %start,
                    "last successful poll is too old to catch up; backfill from that date on the admin page"
                );
            }

            let started = Instant::now();
            let polled = self.poll(start, end, ExportMode::Live).await;
            let duration = started.elapsed();
            self.record_poll(&polled, duration);
            self.report(start, &polled);
            self.statuses.update(&self.person.id, |status| {
                status.last_poll = Some(PollReport {
                    started_at: end,
                    window_start: start,
                    duration,
                    outcome: PollOutcome::from(&polled),
                });
                if polled.is_ok() {
                    status.last_success = Some(end);
                }
                status.next_poll = interval.map(|interval| end + interval);
            });
            if polled.is_ok() {
                last_success_end = Some(end);
                self.save_progress(end).await;
            }

            let ring_due = ring_checked.is_none_or(|checked| checked.elapsed() >= RING_REFRESH);
            if ring_due && self.refresh_ring(&mut ring).await {
                ring_checked = Some(Instant::now());
            }
        }
    }

    /// Fetches the ring configuration and shows a changed ring in Home Assistant and on the
    /// admin page. `false` when it could not be fetched, so the next poll tries again.
    async fn refresh_ring(&self, current: &mut RingStatus) -> bool {
        let person = &self.person.id;
        let fetched = match self.client.ring_configurations().await {
            Ok(Some(documents)) => match Ring::current(&documents) {
                Some(ring) => RingStatus::Known(ring),
                None => RingStatus::NoRing,
            },
            Ok(None) => RingStatus::NotGranted,
            Err(error) => {
                if !is_not_connected(&error) {
                    warn!(%person, error = %error_chain(&error), "cannot fetch ring configuration; trying again on the next poll");
                }
                return false;
            }
        };
        if fetched == *current {
            return true;
        }
        if let RingStatus::Known(ring) = &fetched {
            info!(%person, model = %ring.model(), firmware = ?ring.firmware_version, "ring configuration changed");
            if let Err(error) = self.exporters.ring_changed(&self.person, ring) {
                warn!(%person, error = %error_chain(&error), "cannot send the new ring to Home Assistant");
            }
        }
        self.statuses
            .update(person, |status| status.ring = fetched.clone());
        *current = fetched;
        true
    }

    /// Logs a scheduled poll, and marks the person unavailable in Home Assistant while no
    /// account is connected.
    fn report(&self, start: DateTime<Utc>, polled: &Result<PollSummary, PollError>) {
        let person = &self.person.id;
        match polled {
            Ok(summary) => {
                if !summary.missing_scopes.is_empty() {
                    warn!(
                        %person,
                        endpoints = ?summary.missing_scopes,
                        "skipped endpoints the Oura account has not granted; connect it again on the admin page"
                    );
                }
                info!(%person, %start, ?summary, "poll finished");
            }
            Err(error) if error.is_not_connected() => {
                warn!(
                    %person,
                    "no Oura account connected; open the admin page to connect one"
                );
                if let Err(error) = self.exporters.person_not_connected(person) {
                    warn!(%person, error = %error_chain(&error), "cannot mark person unavailable");
                }
            }
            Err(error) => {
                error!(%person, error = %error_chain(error), "poll failed");
            }
        }
    }

    pub async fn poll(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        mode: ExportMode,
    ) -> Result<PollSummary, PollError> {
        let (responses, missing_scopes) = self.client.fetch_all(start, end).await?;
        let (batch, errors) = OuraBatch::from_oura(&responses);
        for error in &errors {
            warn!(person = %self.person.id, error = %error, "skipped Oura document");
        }

        self.metrics
            .documents_skipped(&self.person.id, errors.len());

        let (exported, export_errors) = self.exporters.export(&self.person, &batch, mode).await;
        // A poll succeeds once the databases have the data, so a broker outage neither
        // holds back the next window nor reads as a failed poll.
        let (database_errors, mqtt_errors): (Vec<_>, Vec<_>) = export_errors
            .into_iter()
            .partition(ExportError::is_database);
        for error in &mqtt_errors {
            warn!(person = %self.person.id, error = %error_chain(error), "Home Assistant not updated");
        }
        if !database_errors.is_empty() {
            return Err(PollError::Export(database_errors));
        }

        Ok(PollSummary {
            values: batch.len(),
            convert_errors: errors.len(),
            missing_scopes,
            exported,
        })
    }
}

impl From<&Result<PollSummary, PollError>> for PollOutcome {
    fn from(polled: &Result<PollSummary, PollError>) -> PollOutcome {
        match polled {
            Ok(summary) => PollOutcome::Success(summary.clone()),
            Err(error) if error.is_not_connected() => PollOutcome::NotConnected,
            Err(error) => PollOutcome::Failed(error_chain(error)),
        }
    }
}

impl PersonPoller {
    fn progress_file(&self) -> String {
        format!("{}.poll.json", self.person.id)
    }

    /// A missing or unreadable file starts from the startup lookback.
    async fn load_progress(&self) -> Option<DateTime<Utc>> {
        match self.state.load::<PollProgress>(&self.progress_file()).await {
            Ok(progress) => progress.map(|progress| progress.last_success_end),
            Err(error) => {
                warn!(person = %self.person.id, error = %error_chain(&error), "cannot read poll progress; using the startup lookback");
                None
            }
        }
    }

    /// A failed save only costs a longer window after the next restart.
    async fn save_progress(&self, last_success_end: DateTime<Utc>) {
        let progress = PollProgress { last_success_end };
        if let Err(error) = self.state.save(&self.progress_file(), &progress).await {
            warn!(person = %self.person.id, error = %error_chain(&error), "cannot save poll progress");
        }
    }

    fn record_poll(&self, polled: &Result<PollSummary, PollError>, elapsed: Duration) {
        let result = match polled {
            Ok(_) => PollResult::Success,
            Err(error) if error.is_not_connected() => PollResult::NotConnected,
            Err(_) => PollResult::Failure,
        };
        self.metrics.poll_finished(&self.person.id, result, elapsed);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::strategies::{any_timestamp, duration_up_to, timestamp};

    fn utc(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().to_utc()
    }

    fn schedule() -> Schedule {
        Schedule {
            interval: Duration::from_secs(300),
            lookback: TimeDelta::hours(48),
            startup_lookback: TimeDelta::days(7),
        }
    }

    #[test]
    fn window_reaches_lookback_before_the_last_success() {
        let now = utc("2024-06-10T12:00:00Z");
        let window_start = |last: Option<&str>| schedule().window_start(now, last.map(utc));

        // Normal: the last poll was one interval ago.
        assert_eq!(
            window_start(Some("2024-06-10T11:55:00Z")),
            utc("2024-06-08T11:55:00Z")
        );
        // After a three-day outage the window covers it.
        assert_eq!(
            window_start(Some("2024-06-07T12:00:00Z")),
            utc("2024-06-05T12:00:00Z")
        );
        // Nothing saved yet.
        assert_eq!(window_start(None), utc("2024-06-03T12:00:00Z"));
        // A saved end ahead of the clock still gets the full lookback.
        assert_eq!(
            window_start(Some("2024-06-11T12:00:00Z")),
            utc("2024-06-08T12:00:00Z")
        );
        // Gaps older than the catch-up limit are left to a backfill.
        assert_eq!(
            window_start(Some("2024-01-01T00:00:00Z")),
            utc("2024-05-11T12:00:00Z")
        );
    }

    /// Short lookbacks as configured, and ones long enough to reach past chrono's range.
    fn lookback() -> impl Strategy<Value = TimeDelta> {
        prop_oneof![
            4 => duration_up_to(TimeDelta::days(60)),
            1 => duration_up_to(TimeDelta::MAX),
        ]
    }

    proptest! {
        #[test]
        fn a_window_starts_at_most_the_catch_up_limit_ago_and_never_after_now(
            now in timestamp(),
            last_success_end in proptest::option::of(prop_oneof![timestamp(), any_timestamp()]),
            lookback in lookback(),
            startup_lookback in lookback(),
        ) {
            let schedule = Schedule { interval: Duration::from_secs(300), lookback, startup_lookback };

            let start = schedule.window_start(now, last_success_end);

            prop_assert!(start <= now);
            prop_assert!(start >= now - MAX_CATCH_UP);
            let reached = match last_success_end {
                Some(end) => end.min(now).checked_sub_signed(lookback),
                None => now.checked_sub_signed(startup_lookback),
            };
            // Within the catch-up limit, the window reaches back exactly as far as asked.
            if let Some(reached) = reached.filter(|reached| *reached >= now - MAX_CATCH_UP) {
                prop_assert_eq!(start, reached);
            }
        }
    }
}
