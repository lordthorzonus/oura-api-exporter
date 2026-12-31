//! One poll end to end: Oura API, conversion, line protocol, metrics.

use chrono::{DateTime, TimeDelta, Utc};
use ouraring_api_exporter::app::App;
use ouraring_api_exporter::exporters::ExportMode;
use ouraring_api_exporter::oura::auth::AuthError;
use ouraring_api_exporter::oura::client::OuraApiError;
use ouraring_api_exporter::oura::endpoint::Endpoint;
use ouraring_api_exporter::oura::token_store::{StoredToken, TokenStore};
use ouraring_api_exporter::poller::PollError;
use serde_json::json;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::common::{
    alice, config, connect, eventually, heart_rate_row, oura, page, range, readiness_document,
    respond, sample, written_lines,
};

async fn victoriametrics(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v2/write"))
        // Failed writes are retried; no waiting between attempts keeps tests fast.
        .respond_with(ResponseTemplate::new(status).insert_header("retry-after", "0"))
        .mount(&server)
        .await;
    server
}

fn with_victoriametrics(server: &MockServer) -> String {
    format!("victoriametrics:\n  url: {}\n", server.uri())
}

#[tokio::test]
async fn writes_converted_values_to_victoriametrics() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    respond(&oura, "daily_readiness", json!([readiness_document()])).await;
    let vm = victoriametrics(204).await;
    let config = config(&oura, &with_victoriametrics(&vm));
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let summary = app.pollers[0]
        .poll(start, end, ExportMode::Live)
        .await
        .unwrap();

    // One heart rate sample and one readiness.
    assert_eq!(summary.values, 2);
    assert_eq!(summary.convert_errors, 0);
    assert!(summary.missing_scopes.is_empty());
    let requests = vm.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        written_lines(&requests[0]),
        vec![
            "oura_heart_rate,person=alice,source=rest bpm=61 1717236000000000000",
            "oura_readiness,person=alice score=85 1717275600000000000",
            "oura_readiness_contributor,person=alice,contributor=hrv_balance score=80 1717275600000000000",
        ]
    );
    assert_eq!(summary.exported.lines, 3);
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_lines_written_total{person="alice",database="victoriametrics"}"#
        )
        .as_deref(),
        Some("3")
    );
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_api_requests_total{endpoint="heartrate",status="200"}"#
        )
        .as_deref(),
        Some("1")
    );
}

#[tokio::test]
async fn missing_scope_skips_only_that_endpoint_without_refreshing() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/daily_spo2"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"detail": "Token is not authorized access spo2 scope."})),
        )
        .mount(&oura)
        .await;
    // A refresh would spend the one-time refresh token for nothing.
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&oura)
        .await;
    let config = config(&oura, "");
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let summary = app.pollers[0]
        .poll(start, end, ExportMode::Live)
        .await
        .unwrap();

    assert_eq!(summary.missing_scopes, vec![Endpoint::DailySpo2]);
    assert_eq!(summary.values, 1);
    let missing = |endpoint: &str| {
        sample(
            &app.metrics,
            &format!(r#"oura_exporter_missing_scope{{person="alice",endpoint="{endpoint}"}}"#),
        )
    };
    assert_eq!(missing("daily_spo2").as_deref(), Some("1"));
    assert_eq!(missing("heartrate").as_deref(), Some("0"));
}

#[tokio::test]
async fn person_without_an_account_is_not_connected() {
    let oura = oura().await;
    let config = config(&oura, "");
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let polled = app.pollers[0].poll(start, end, ExportMode::Live).await;

    assert!(matches!(
        polled,
        Err(PollError::Oura(OuraApiError::Auth(
            AuthError::NotConnected(_)
        )))
    ));
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_account_connected{person="alice"}"#
        )
        .as_deref(),
        Some("0")
    );
    assert!(oura.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn victoriametrics_error_fails_the_poll() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    let vm = victoriametrics(500).await;
    let config = config(&oura, &with_victoriametrics(&vm));
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let polled = app.pollers[0].poll(start, end, ExportMode::Live).await;

    assert!(matches!(polled, Err(PollError::Export(errors)) if errors.len() == 1));
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_export_errors_total{exporter="victoriametrics"}"#
        )
        .as_deref(),
        Some("1")
    );
}

async fn influxdb(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v2/write"))
        .and(query_param("bucket", "oura"))
        .and(query_param("org", "home"))
        .and(query_param("precision", "ns"))
        .and(header("authorization", "Token influx-token"))
        // Failed writes are retried; no waiting between attempts keeps tests fast.
        .respond_with(ResponseTemplate::new(status).insert_header("retry-after", "0"))
        .mount(&server)
        .await;
    server
}

fn with_influxdb(server: &MockServer) -> String {
    format!(
        "influxdb:\n  url: {}\n  token: influx-token\n  org: home\n  bucket: oura\n",
        server.uri()
    )
}

#[tokio::test]
async fn writes_to_influxdb_with_bucket_org_and_token() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    let influx = influxdb(204).await;
    let config = config(&oura, &with_influxdb(&influx));
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let summary = app.pollers[0]
        .poll(start, end, ExportMode::Live)
        .await
        .unwrap();

    assert_eq!(summary.exported.lines, 1);
    // Only a request matching path, query and token gets 204; anything else gets 404.
    let requests = influx.received_requests().await.unwrap();
    assert_eq!(
        written_lines(&requests[0]),
        vec!["oura_heart_rate,person=alice,source=rest bpm=61 1717236000000000000"]
    );
}

#[tokio::test]
async fn one_database_down_does_not_stop_the_other() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    let vm = victoriametrics(503).await;
    let influx = influxdb(204).await;
    let config = config(
        &oura,
        &format!("{}{}", with_victoriametrics(&vm), with_influxdb(&influx)),
    );
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let polled = app.pollers[0].poll(start, end, ExportMode::Live).await;

    assert!(
        matches!(&polled, Err(PollError::Export(errors)) if errors.len() == 1),
        "{polled:?}"
    );
    assert_eq!(influx.received_requests().await.unwrap().len(), 1);
    let errors = |exporter: &str| {
        sample(
            &app.metrics,
            &format!(r#"oura_exporter_export_errors_total{{exporter="{exporter}"}}"#),
        )
    };
    assert_eq!(errors("victoriametrics").as_deref(), Some("1"));
    assert_eq!(errors("influxdb"), None);
    let lines = |database: &str| {
        sample(
            &app.metrics,
            &format!(
                r#"oura_exporter_lines_written_total{{person="alice",database="{database}"}}"#
            ),
        )
    };
    assert_eq!(lines("influxdb").as_deref(), Some("1"));
    assert_eq!(lines("victoriametrics"), None);
}

#[tokio::test]
async fn scheduled_poll_records_success() {
    let oura = oura().await;
    let config = config(&oura, "");
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let poller = tokio::spawn(app.pollers[0].clone().run(app.schedule));
    eventually(async || {
        sample(
            &app.metrics,
            r#"oura_exporter_last_success_timestamp_seconds{person="alice"}"#,
        )
        .is_some()
    })
    .await;
    poller.abort();

    let last_success: f64 = sample(
        &app.metrics,
        r#"oura_exporter_last_success_timestamp_seconds{person="alice"}"#,
    )
    .unwrap()
    .parse()
    .unwrap();
    assert!(last_success > 1.7e9);
}

#[tokio::test]
async fn scheduled_poll_starts_lookback_before_the_saved_last_success() {
    let oura = oura().await;
    let config = config(&oura, "lookback: 48h\n");
    connect(&config).await;
    let last_success = Utc::now() - TimeDelta::days(10);
    let progress = config.state_dir.join("alice.poll.json");
    std::fs::write(
        &progress,
        json!({"last_success_end": last_success}).to_string(),
    )
    .unwrap();
    let app = App::new(&config).unwrap();

    let saved_end = || {
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&progress).unwrap()).unwrap();
        serde_json::from_value::<DateTime<Utc>>(saved["last_success_end"].clone()).unwrap()
    };
    let poller = tokio::spawn(app.pollers[0].clone().run(app.schedule));
    eventually(async || saved_end() != last_success).await;
    poller.abort();

    let first_heart_rate_start = oura
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == "/v2/usercollection/heartrate")
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "start_datetime")
                .map(|(_, value)| DateTime::parse_from_rfc3339(&value).unwrap().to_utc())
        })
        .min()
        .unwrap();
    let expected = last_success - TimeDelta::hours(48);
    assert!((first_heart_rate_start - expected).abs() < TimeDelta::seconds(1));
    assert!(Utc::now() - saved_end() < TimeDelta::minutes(1));
}

#[tokio::test]
async fn live_polls_write_only_new_and_changed_lines() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([
            heart_rate_row("2024-06-01T10:00:00+00:00", 61),
            heart_rate_row("2024-06-01T10:05:00+00:00", 62)
        ]),
    )
    .await;
    let vm = victoriametrics(204).await;
    let config = config(&oura, &with_victoriametrics(&vm));
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();
    let poll = async || {
        app.pollers[0]
            .poll(start, end, ExportMode::Live)
            .await
            .unwrap()
            .exported
    };

    assert_eq!((poll().await.lines, poll().await.lines), (2, 0));
    // A higher priority than `respond`'s mock, so this replaces the first answer.
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(page(json!([
            heart_rate_row("2024-06-01T10:00:00+00:00", 61),
            heart_rate_row("2024-06-01T10:05:00+00:00", 70)
        ])))
        .with_priority(1)
        .mount(&oura)
        .await;
    let changed = poll().await;

    assert_eq!((changed.lines, changed.lines_unchanged), (1, 1));
    let requests = vm.received_requests().await.unwrap();
    // The poll with nothing new sent no request.
    assert_eq!(requests.len(), 2);
    assert_eq!(
        written_lines(&requests[1]),
        vec!["oura_heart_rate,person=alice,source=rest bpm=70 1717236300000000000"]
    );
}

#[tokio::test]
async fn lines_a_database_rejected_are_sent_again() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    let vm = MockServer::start().await;
    // A 400 is final, so the poll fails without retrying.
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&vm)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204))
        .with_priority(2)
        .mount(&vm)
        .await;
    let config = config(&oura, &with_victoriametrics(&vm));
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    assert!(
        app.pollers[0]
            .poll(start, end, ExportMode::Live)
            .await
            .is_err()
    );
    let retried = app.pollers[0]
        .poll(start, end, ExportMode::Live)
        .await
        .unwrap();

    assert_eq!(retried.exported.lines, 1);
}

#[tokio::test]
async fn database_writes_are_retried() {
    let oura = oura().await;
    respond(
        &oura,
        "heartrate",
        json!([heart_rate_row("2024-06-01T10:00:00+00:00", 61)]),
    )
    .await;
    let vm = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "0"))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&vm)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204))
        .with_priority(2)
        .mount(&vm)
        .await;
    let config = config(&oura, &with_victoriametrics(&vm));
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    let summary = app.pollers[0]
        .poll(start, end, ExportMode::Live)
        .await
        .unwrap();

    assert_eq!(summary.exported.lines, 1);
    assert_eq!(vm.received_requests().await.unwrap().len(), 3);
}

#[cfg(unix)]
#[tokio::test]
async fn a_refreshed_token_that_cannot_be_saved_is_counted_and_kept() {
    use std::os::unix::fs::PermissionsExt;

    let oura = oura().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "new",
            "refresh_token": "new-refresh",
            "expires_in": 86400
        })))
        .expect(1)
        .mount(&oura)
        .await;
    let config = config(&oura, "");
    TokenStore::new(config.state_dir.clone(), &config.token_encryption_key)
        .save(
            &alice(),
            &StoredToken {
                access_token: "expiring".to_owned(),
                refresh_token: "expiring-refresh".to_owned(),
                expires_at: Utc::now() + TimeDelta::minutes(1),
            },
        )
        .await
        .unwrap();
    let app = App::new(&config).unwrap();
    let (start, end) = range();
    let permissions = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&config.state_dir, permissions(0o555)).unwrap();

    let first = app.pollers[0].poll(start, end, ExportMode::Live).await;
    // The new token lives in memory, so the next poll needs no refresh.
    let second = app.pollers[0].poll(start, end, ExportMode::Live).await;
    std::fs::set_permissions(&config.state_dir, permissions(0o755)).unwrap();

    first.unwrap();
    second.unwrap();
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_token_save_failures_total{person="alice"}"#
        )
        .as_deref(),
        Some("1")
    );
}
