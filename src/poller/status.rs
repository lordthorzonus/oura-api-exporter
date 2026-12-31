//! What each person's scheduled polls did, kept in memory for the admin page.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};

use super::PollSummary;
use crate::config::PersonId;
use crate::domain::ring::Ring;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PersonStatus {
    /// From the saved poll progress until this run's first success.
    pub last_success: Option<DateTime<Utc>>,
    pub last_poll: Option<PollReport>,
    pub next_poll: Option<DateTime<Utc>>,
    pub ring: RingStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PollReport {
    pub started_at: DateTime<Utc>,
    pub window_start: DateTime<Utc>,
    pub duration: Duration,
    pub outcome: PollOutcome,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PollOutcome {
    Success(PollSummary),
    NotConnected,
    /// The error with its sources.
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RingStatus {
    /// Not fetched yet, for example because no account is connected.
    #[default]
    Unknown,
    /// The person did not grant the `ring_configuration` scope.
    NotGranted,
    /// The account has no ring set up.
    NoRing,
    Known(Ring),
}

/// Every person's status. The poller writes it; the admin page reads it.
#[derive(Debug, Default)]
pub struct PollStatuses {
    persons: Mutex<HashMap<PersonId, PersonStatus>>,
}

impl PollStatuses {
    pub fn get(&self, person: &PersonId) -> PersonStatus {
        self.persons().get(person).cloned().unwrap_or_default()
    }

    pub(super) fn update(&self, person: &PersonId, change: impl FnOnce(&mut PersonStatus)) {
        change(self.persons().entry(person.clone()).or_default());
    }

    /// Never held across an `.await`, so a plain mutex. Each change is one assignment, so a
    /// map left by a panicking thread is still consistent.
    fn persons(&self) -> MutexGuard<'_, HashMap<PersonId, PersonStatus>> {
        self.persons.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
