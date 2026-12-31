use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use ouraring_api_exporter::config::{OuraConfig, PersonId, TokenEncryptionKey};
use ouraring_api_exporter::http::{self, USER_AGENT};
use ouraring_api_exporter::metrics::Metrics;
use ouraring_api_exporter::oura::auth::{OAuthClient, PersonAuth};
use ouraring_api_exporter::oura::client::{OuraApiError, OuraClient};
use ouraring_api_exporter::oura::model::heart::HeartRateRow;
use ouraring_api_exporter::oura::model::ring::RingBatteryRow;
use ouraring_api_exporter::oura::token_store::{StoredToken, TokenStore};
use url::Url;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::common::{heart_rate_row, range, temporary_dir};

async fn client(
    server: &MockServer,
    name: &str,
    token: StoredToken,
) -> (OuraClient, Arc<TokenStore>) {
    let base = Url::parse(&server.uri()).unwrap();
    let config = OuraConfig {
        client_id: "client".to_owned(),
        client_secret: serde_yaml_ng::from_str("secret").unwrap(),
        redirect_uri: Url::parse("http://localhost:8081/oauth/callback").unwrap(),
        api_url: base.clone(),
        authorize_url: base.join("oauth/authorize").unwrap(),
        token_url: base.join("oauth/token").unwrap(),
        proxy: None,
    };
    let http = http::client(None).unwrap();
    let store = Arc::new(TokenStore::new(
        temporary_dir(name),
        &TokenEncryptionKey::new([7; 32]),
    ));
    let person = PersonId::parse("alice").unwrap();
    store.save(&person, &token).await.unwrap();

    let metrics = Arc::new(Metrics::default());
    let auth = PersonAuth::new(
        person,
        Arc::new(OAuthClient::new(http.clone(), &config)),
        store.clone(),
        metrics.clone(),
    );
    (OuraClient::new(http, base, Arc::new(auth), metrics), store)
}

fn token(access_token: &str, expires_in: TimeDelta) -> StoredToken {
    StoredToken {
        access_token: access_token.to_owned(),
        refresh_token: format!("{access_token}-refresh"),
        expires_at: Utc::now() + expires_in,
    }
}

#[tokio::test]
async fn follows_next_token_and_sends_user_agent_and_bearer_token() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(query_param("next_token", "page-2"))
        .and(header("authorization", "Bearer valid"))
        .and(header("user-agent", USER_AGENT))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [heart_rate_row("2024-06-01T10:05:00+00:00", 62)],
            "next_token": null
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(header("authorization", "Bearer valid"))
        .and(header("user-agent", USER_AGENT))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [heart_rate_row("2024-06-01T10:00:00+00:00", 61)],
            "next_token": "page-2"
        })))
        .mount(&server)
        .await;

    let (client, _) = client(&server, "pagination", token("valid", TimeDelta::hours(1))).await;
    let (start, end) = range();
    let rows = client.fetch::<HeartRateRow>(start, end).await.unwrap();

    let bpms: Vec<i64> = rows.iter().map(|row| row.bpm).collect();
    assert_eq!(bpms, vec![61, 62]);
}

#[tokio::test]
async fn refreshes_an_expiring_token_and_saves_the_new_one_first() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=old-refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "new",
            "refresh_token": "new-refresh",
            "expires_in": 86400,
            "token_type": "bearer"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(header("authorization", "Bearer new"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"data": [], "next_token": null})),
        )
        .mount(&server)
        .await;

    let (client, store) = client(&server, "refresh", token("old", TimeDelta::minutes(1))).await;
    let (start, end) = range();
    client.fetch::<HeartRateRow>(start, end).await.unwrap();

    let saved = store
        .load(&PersonId::parse("alice").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.access_token, "new");
    assert_eq!(saved.refresh_token, "new-refresh");
}

#[tokio::test]
async fn retries_once_with_a_refreshed_token_after_401() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(header("authorization", "Bearer revoked"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "fresh",
            "refresh_token": "fresh-refresh",
            "expires_in": 86400
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .and(header("authorization", "Bearer fresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [heart_rate_row("2024-06-01T10:00:00+00:00", 61)],
            "next_token": null
        })))
        .mount(&server)
        .await;

    let (client, _) = client(&server, "retry", token("revoked", TimeDelta::hours(1))).await;
    let (start, end) = range();

    assert_eq!(
        client
            .fetch::<HeartRateRow>(start, end)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn waits_for_retry_after_on_429() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [heart_rate_row("2024-06-01T10:00:00+00:00", 61)],
            "next_token": null
        })))
        .with_priority(2)
        .mount(&server)
        .await;

    let (client, _) = client(&server, "rate-limit", token("valid", TimeDelta::hours(1))).await;
    let (start, end) = range();

    assert_eq!(
        client
            .fetch::<HeartRateRow>(start, end)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn blocking_refreshes_waits_until_the_new_token_is_saved() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({
                    "access_token": "new",
                    "refresh_token": "new-refresh",
                    "expires_in": 86400
                }))
                .set_delay(Duration::from_millis(300)),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"data": [], "next_token": null})),
        )
        .mount(&server)
        .await;
    let (client, store) = client(&server, "shutdown", token("old", TimeDelta::minutes(1))).await;
    let auth = client.auth().clone();
    let (start, end) = range();
    let poll = tokio::spawn(async move { client.fetch::<HeartRateRow>(start, end).await });
    // Let the poll start its refresh.
    tokio::time::sleep(Duration::from_millis(50)).await;

    let _block = auth.block_refreshes().await;

    let saved = store
        .load(&PersonId::parse("alice").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.refresh_token, "new-refresh");
    poll.abort();
}

#[tokio::test]
async fn concurrent_requests_rejected_with_the_same_token_refresh_once() {
    let server = MockServer::start().await;
    // Slow enough that both requests are rejected before either refreshes.
    Mock::given(method("GET"))
        .and(header("authorization", "Bearer revoked"))
        .respond_with(ResponseTemplate::new(401).set_delay(Duration::from_millis(100)))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "fresh",
            "refresh_token": "fresh-refresh",
            "expires_in": 86400
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(header("authorization", "Bearer fresh"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"data": [], "next_token": null})),
        )
        .mount(&server)
        .await;

    let (client, _) = client(
        &server,
        "refresh-once",
        token("revoked", TimeDelta::hours(1)),
    )
    .await;
    let (start, end) = range();
    let (heart_rates, batteries) = tokio::join!(
        client.fetch::<HeartRateRow>(start, end),
        client.fetch::<RingBatteryRow>(start, end),
    );

    heart_rates.unwrap();
    batteries.unwrap();
}

#[tokio::test]
async fn retries_server_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(ResponseTemplate::new(503).insert_header("retry-after", "0"))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [heart_rate_row("2024-06-01T10:00:00+00:00", 61)],
            "next_token": null
        })))
        .with_priority(2)
        .mount(&server)
        .await;

    let (client, _) = client(&server, "server-error", token("valid", TimeDelta::hours(1))).await;
    let (start, end) = range();

    assert_eq!(
        client
            .fetch::<HeartRateRow>(start, end)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn gives_up_on_client_errors_without_retrying() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/heartrate"))
        .respond_with(ResponseTemplate::new(400))
        .expect(1)
        .mount(&server)
        .await;

    let (client, _) = client(&server, "client-error", token("valid", TimeDelta::hours(1))).await;
    let (start, end) = range();

    assert!(matches!(
        client.fetch::<HeartRateRow>(start, end).await,
        Err(OuraApiError::Status { .. })
    ));
}
