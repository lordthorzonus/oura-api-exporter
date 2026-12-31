//! The exporter's own metrics, served with a liveness check on their own port so the admin
//! page can stay private while scrapers and Kubernetes probes reach these.

use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use chrono::{DateTime, Utc};
use prometheus_client::encoding::prometheus_text::{CONTENT_TYPE, encode};
use prometheus_client::encoding::{EncodeLabelSet, EncodeLabelValue, LabelValueEncoder};
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};
use prometheus_client::metrics::info::Info;
use prometheus_client::registry::{Metric, Registry};
use tokio::net::TcpListener;

use crate::config::PersonId;
use crate::exporters::Exporter;
use crate::exporters::line_protocol::Database;
use crate::oura::endpoint::Endpoint;

impl EncodeLabelValue for Database {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> std::fmt::Result {
        encoder.write_str(self.name())
    }
}

impl EncodeLabelValue for Exporter {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> std::fmt::Result {
        encoder.write_str(self.name())
    }
}

impl EncodeLabelValue for Endpoint {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> std::fmt::Result {
        encoder.write_str(self.name())
    }
}

impl EncodeLabelValue for PersonId {
    fn encode(&self, encoder: &mut LabelValueEncoder) -> std::fmt::Result {
        encoder.write_str(self.as_str())
    }
}

/// Implements `EncodeLabelValue` with each variant's snake_case name.
macro_rules! label_value {
    ($vis:vis $name:ident { $($variant:ident => $value:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        $vis enum $name {
            $($variant),+
        }

        impl EncodeLabelValue for $name {
            fn encode(&self, encoder: &mut LabelValueEncoder) -> std::fmt::Result {
                encoder.write_str(match self {
                    $($name::$variant => $value),+
                })
            }
        }
    };
}

label_value!(pub PollResult {
    Success => "success",
    Failure => "failure",
    NotConnected => "not_connected",
});

label_value!(Outcome {
    Success => "success",
    Failure => "failure",
});

impl<T, E> From<&Result<T, E>> for Outcome {
    fn from(result: &Result<T, E>) -> Outcome {
        match result {
            Ok(_) => Outcome::Success,
            Err(_) => Outcome::Failure,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct PersonLabels {
    person: PersonId,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct PollLabels {
    person: PersonId,
    result: PollResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct OutcomeLabels {
    person: PersonId,
    result: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct EndpointLabels {
    person: PersonId,
    endpoint: Endpoint,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct ApiRequestLabels {
    endpoint: Endpoint,
    /// The HTTP status code, or `error` when no response arrived.
    status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct DatabaseLabels {
    person: PersonId,
    database: Database,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct ExporterLabels {
    exporter: Exporter,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct BuildLabels {
    version: &'static str,
}

/// Unix time in whole seconds.
type Timestamp = Gauge;
type DurationHistogram = Family<PersonLabels, Histogram, fn() -> Histogram>;

/// Every metric, named `oura_exporter_*`. Counters get a `_total` suffix when encoded.
/// Recorded through one method per event, so callers never build labels.
#[derive(Debug)]
pub struct Metrics {
    registry: Registry,
    polls: Family<PollLabels, Counter>,
    poll_duration_seconds: DurationHistogram,
    last_success_timestamp_seconds: Family<PersonLabels, Timestamp>,
    missing_scope: Family<EndpointLabels, Gauge>,
    convert_errors: Family<PersonLabels, Counter>,
    lines_written: Family<DatabaseLabels, Counter>,
    mqtt_messages: Family<PersonLabels, Counter>,
    export_errors: Family<ExporterLabels, Counter>,
    api_requests: Family<ApiRequestLabels, Counter>,
    account_connected: Family<PersonLabels, Gauge>,
    token_expiry_timestamp_seconds: Family<PersonLabels, Timestamp>,
    token_refreshes: Family<OutcomeLabels, Counter>,
    token_save_failures: Family<PersonLabels, Counter>,
    mqtt_connected: Gauge,
    backfill_running: Family<PersonLabels, Gauge>,
    backfill_chunks: Family<OutcomeLabels, Counter>,
}

/// A poll fetches up to 12 endpoints with paging; rate limit waits can add minutes.
fn poll_duration_histogram() -> Histogram {
    Histogram::new(exponential_buckets(0.25, 2.0, 12))
}

impl Default for Metrics {
    fn default() -> Metrics {
        let mut registry = Registry::with_prefix("oura_exporter");
        registry.register(
            "build",
            "Version of the running exporter",
            Info::new(BuildLabels {
                version: env!("CARGO_PKG_VERSION"),
            }),
        );
        Metrics {
            polls: register(
                &mut registry,
                "polls",
                "Scheduled polls by result",
                Family::default(),
            ),
            poll_duration_seconds: register(
                &mut registry,
                "poll_duration_seconds",
                "Duration of scheduled polls, including exporting",
                Family::new_with_constructor(poll_duration_histogram),
            ),
            last_success_timestamp_seconds: register(
                &mut registry,
                "last_success_timestamp_seconds",
                "When the person's last scheduled poll succeeded",
                Family::default(),
            ),
            missing_scope: register(
                &mut registry,
                "missing_scope",
                "1 while the person has not granted the scope an endpoint needs",
                Family::default(),
            ),
            convert_errors: register(
                &mut registry,
                "convert_errors",
                "Oura documents left out because they failed to convert",
                Family::default(),
            ),
            lines_written: register(
                &mut registry,
                "lines_written",
                "Line protocol lines a database accepted, including backfill",
                Family::default(),
            ),
            mqtt_messages: register(
                &mut registry,
                "mqtt_messages",
                "MQTT state and availability messages queued",
                Family::default(),
            ),
            export_errors: register(
                &mut registry,
                "export_errors",
                "Failed exports by exporter",
                Family::default(),
            ),
            api_requests: register(
                &mut registry,
                "api_requests",
                "Oura API requests by endpoint and HTTP status",
                Family::default(),
            ),
            account_connected: register(
                &mut registry,
                "account_connected",
                "1 when the person has a stored Oura token",
                Family::default(),
            ),
            token_expiry_timestamp_seconds: register(
                &mut registry,
                "token_expiry_timestamp_seconds",
                "When the person's current Oura access token expires",
                Family::default(),
            ),
            token_refreshes: register(
                &mut registry,
                "token_refreshes",
                "Oura token refreshes by result",
                Family::default(),
            ),
            token_save_failures: register(
                &mut registry,
                "token_save_failures",
                "Refreshed Oura tokens that could not be saved; the person is logged out at the next restart",
                Family::default(),
            ),
            mqtt_connected: register(
                &mut registry,
                "mqtt_connected",
                "1 while connected to the MQTT broker",
                Gauge::default(),
            ),
            backfill_running: register(
                &mut registry,
                "backfill_running",
                "1 while a backfill runs for the person",
                Family::default(),
            ),
            backfill_chunks: register(
                &mut registry,
                "backfill_chunks",
                "Backfill chunks by result",
                Family::default(),
            ),
            registry,
        }
    }
}

/// Registers `metric` and returns it; the registry keeps a handle to the same values.
fn register<M: Metric + Clone>(registry: &mut Registry, name: &str, help: &str, metric: M) -> M {
    registry.register(name, help, metric.clone());
    metric
}

impl Metrics {
    pub fn api_request(&self, endpoint: Endpoint, status: Option<u16>) {
        let status = status.map_or_else(|| "error".to_owned(), |status| status.to_string());
        self.api_requests
            .get_or_create(&ApiRequestLabels { endpoint, status })
            .inc();
    }

    /// The person's stored token, or `None` while no account is connected.
    pub fn account(&self, person: &PersonId, token_expiry: Option<DateTime<Utc>>) {
        let labels = person_labels(person);
        self.account_connected
            .get_or_create(&labels)
            .set(i64::from(token_expiry.is_some()));
        if let Some(expiry) = token_expiry {
            self.token_expiry_timestamp_seconds
                .get_or_create(&labels)
                .set(expiry.timestamp());
        }
    }

    pub fn token_refreshed<T, E>(&self, person: &PersonId, result: &Result<T, E>) {
        self.token_refreshes
            .get_or_create(&OutcomeLabels {
                person: person.clone(),
                result: Outcome::from(result),
            })
            .inc();
    }

    pub fn token_save_failed(&self, person: &PersonId) {
        self.token_save_failures
            .get_or_create(&person_labels(person))
            .inc();
    }

    pub fn scope(&self, person: &PersonId, endpoint: Endpoint, granted: bool) {
        self.missing_scope
            .get_or_create(&EndpointLabels {
                person: person.clone(),
                endpoint,
            })
            .set(i64::from(!granted));
    }

    pub fn documents_skipped(&self, person: &PersonId, documents: usize) {
        self.convert_errors
            .get_or_create(&person_labels(person))
            .inc_by(count(documents));
    }

    /// A scheduled poll; backfill chunks are counted by [`Metrics::backfill_chunk`].
    pub fn poll_finished(&self, person: &PersonId, result: PollResult, elapsed: Duration) {
        self.polls
            .get_or_create(&PollLabels {
                person: person.clone(),
                result,
            })
            .inc();
        let labels = person_labels(person);
        self.poll_duration_seconds
            .get_or_create(&labels)
            .observe(elapsed.as_secs_f64());
        if result == PollResult::Success {
            self.last_success_timestamp_seconds
                .get_or_create(&labels)
                .set(Utc::now().timestamp());
        }
    }

    pub fn lines_written(&self, person: &PersonId, database: Database, lines: usize) {
        self.lines_written
            .get_or_create(&DatabaseLabels {
                person: person.clone(),
                database,
            })
            .inc_by(count(lines));
    }

    pub fn mqtt_messages_queued(&self, person: &PersonId, messages: usize) {
        self.mqtt_messages
            .get_or_create(&person_labels(person))
            .inc_by(count(messages));
    }

    pub fn export_failed(&self, exporter: Exporter) {
        self.export_errors
            .get_or_create(&ExporterLabels { exporter })
            .inc();
    }

    pub fn mqtt_connected(&self, connected: bool) {
        self.mqtt_connected.set(i64::from(connected));
    }

    pub fn backfill_running(&self, person: &PersonId, running: bool) {
        self.backfill_running
            .get_or_create(&person_labels(person))
            .set(i64::from(running));
    }

    pub fn backfill_chunk<T, E>(&self, person: &PersonId, result: &Result<T, E>) {
        self.backfill_chunks
            .get_or_create(&OutcomeLabels {
                person: person.clone(),
                result: Outcome::from(result),
            })
            .inc();
    }

    #[expect(clippy::expect_used, reason = "writing to a String does not fail")]
    pub fn encode(&self) -> String {
        let mut text = String::new();
        encode(&mut text, &self.registry).expect("writing to a String does not fail");
        text
    }
}

fn person_labels(person: &PersonId) -> PersonLabels {
    PersonLabels {
        person: person.clone(),
    }
}

/// For `inc_by`. A `usize` count always fits in a `u64` on the platforms Rust supports.
fn count(items: usize) -> u64 {
    u64::try_from(items).unwrap_or(u64::MAX)
}

pub fn router(metrics: Arc<Metrics>) -> Router {
    Router::new()
        .route("/metrics", get(metrics_page))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(metrics)
}

pub async fn serve(listener: TcpListener, metrics: Arc<Metrics>) -> std::io::Result<()> {
    axum::serve(listener, router(metrics)).await
}

async fn metrics_page(State(metrics): State<Arc<Metrics>>) -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, CONTENT_TYPE)],
        metrics.encode(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_prefixed_names_and_snake_case_labels() {
        let metrics = Metrics::default();
        let alice = PersonId::parse("alice").unwrap();
        metrics.poll_finished(&alice, PollResult::NotConnected, Duration::from_secs(1));
        metrics.scope(&alice, Endpoint::DailySpo2, false);

        let text = metrics.encode();

        assert!(text.contains(r#"oura_exporter_build_info{version=""#));
        assert!(
            text.contains(r#"oura_exporter_polls_total{person="alice",result="not_connected"} 1"#)
        );
        assert!(
            text.contains(r#"oura_exporter_missing_scope{person="alice",endpoint="daily_spo2"} 1"#)
        );
    }
}
