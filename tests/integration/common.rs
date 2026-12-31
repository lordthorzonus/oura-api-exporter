//! Builds the exporter from a real configuration file pointing at mock servers.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use ouraring_api_exporter::config::{Config, PersonId};
use ouraring_api_exporter::metrics::Metrics;
use ouraring_api_exporter::oura::token_store::{StoredToken, TokenStore};
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A fresh directory per call, so tests running in parallel never share token files.
pub fn temporary_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oura-exporter-it-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn alice() -> PersonId {
    PersonId::parse("alice").unwrap()
}

pub fn range() -> (DateTime<Utc>, DateTime<Utc>) {
    let end = Utc::now();
    (end - TimeDelta::hours(1), end)
}

/// An Oura API where every endpoint answers with an empty page until a test mounts data.
pub async fn oura() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path_regex("^/v2/usercollection/"))
        .respond_with(page(json!([])))
        // Lower priority than the default, so mocks a test mounts win.
        .with_priority(10)
        .mount(&server)
        .await;
    server
}

pub fn page(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"data": data, "next_token": null}))
}

/// Serves `data` from one `/v2/usercollection/<endpoint>`.
pub async fn respond(server: &MockServer, endpoint: &str, data: Value) {
    Mock::given(method("GET"))
        .and(path(format!("/v2/usercollection/{endpoint}")))
        .respond_with(page(data))
        .mount(server)
        .await;
}

pub fn heart_rate_row(timestamp: &str, bpm: u16) -> Value {
    json!({"timestamp": timestamp, "timestamp_unix": 0, "bpm": bpm, "source": "rest"})
}

/// Placed at 2024-06-01T21:00:00Z, local midnight in Helsinki.
pub fn readiness_document() -> Value {
    json!({
        "day": "2024-06-02",
        "score": 85,
        "temperature_deviation": null,
        "temperature_trend_deviation": null,
        "contributors": {"hrv_balance": 80}
    })
}

/// Two rings: an old Gen3 and the Gen4 set up after it.
pub fn ring_documents() -> Value {
    json!([
        {"id": "new", "color": "stealth_black", "design": "horizon", "firmware_version": "2.14.0", "hardware_type": "gen4", "set_up_at": "2026-11-03T18:12:00+00:00", "size": 11},
        {"id": "old", "color": "silver", "design": "heritage", "firmware_version": "1.9.0", "hardware_type": "gen3", "set_up_at": "2022-01-10T09:00:00+00:00", "size": 10}
    ])
}

/// Loads a configuration file for person `alice` with Oura at `oura`, plus `extra` YAML.
pub fn config(oura: &MockServer, extra: &str) -> Config {
    let dir = temporary_dir("config");
    let yaml = format!(
        r#"
persons:
  - id: alice
    name: Alice
    timezone: Europe/Helsinki
oura:
  client_id: client
  client_secret: secret
  redirect_uri: http://localhost:8081/oauth/callback
  api_url: {base}/
  authorize_url: {base}/oauth/authorize
  token_url: {base}/oauth/token
state_dir: {state}
token_encryption_key: AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=
{extra}
"#,
        base = oura.uri(),
        state = dir.join("state").display(),
    );
    let path = dir.join("configuration.yaml");
    std::fs::write(&path, yaml).unwrap();
    Config::load(&path).unwrap()
}

/// Stores a valid token, as if alice had connected her account.
pub async fn connect(config: &Config) {
    TokenStore::new(config.state_dir.clone(), &config.token_encryption_key)
        .save(
            &alice(),
            &StoredToken {
                access_token: "valid".to_owned(),
                refresh_token: "valid-refresh".to_owned(),
                expires_at: Utc::now() + TimeDelta::hours(1),
            },
        )
        .await
        .unwrap();
}

/// The lines of a line protocol write, which the exporter sends gzip-compressed.
pub fn written_lines(request: &wiremock::Request) -> Vec<String> {
    use std::io::Read;

    assert_eq!(
        request
            .headers
            .get("content-encoding")
            .map(|value| value.as_bytes()),
        Some(b"gzip".as_slice())
    );
    let mut text = String::new();
    flate2::read::GzDecoder::new(request.body.as_slice())
        .read_to_string(&mut text)
        .unwrap();
    text.lines().map(str::to_owned).collect()
}

/// The value of the sample whose name and labels are exactly `series`.
pub fn sample(metrics: &Metrics, series: &str) -> Option<String> {
    metrics.encode().lines().find_map(|line| {
        line.strip_prefix(series)
            .and_then(|rest| rest.strip_prefix(' '))
            .map(str::to_owned)
    })
}

/// Waits up to five seconds for `check` to hold.
pub async fn eventually(mut check: impl AsyncFnMut() -> bool) {
    for _ in 0..500 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition did not hold within five seconds");
}
