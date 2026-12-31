//! The Oura login through the admin page, with Oura's authorize and token endpoints mocked.

use std::collections::HashMap;

use ouraring_api_exporter::admin;
use ouraring_api_exporter::app::App;
use ouraring_api_exporter::oura::token_store::TokenStore;
use reqwest::redirect::Policy;
use serde_json::json;
use tokio::net::TcpListener;
use url::Url;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::common::{
    alice, config, connect, eventually, oura, readiness_document, respond, ring_documents, sample,
};

async fn serve(app: &App) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(admin::serve(listener, app.admin.clone()));
    base
}

fn browser() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .unwrap()
}

/// Starts a login and returns the query of the Oura authorize URL it redirects to.
async fn start_login(base: &str) -> HashMap<String, String> {
    let response = browser()
        .get(format!("{base}/oauth/start?person=alice"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    let location = Url::parse(response.headers()["location"].to_str().unwrap()).unwrap();
    assert_eq!(location.path(), "/oauth/authorize");
    location.query_pairs().into_owned().collect()
}

#[tokio::test]
async fn connects_an_account_with_pkce() {
    let oura = oura().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains("code=the-code"))
        .and(body_string_contains("code_verifier="))
        .and(body_string_contains("client_secret=secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "connected",
            "refresh_token": "connected-refresh",
            "expires_in": 86400
        })))
        .expect(1)
        .mount(&oura)
        .await;
    let config = config(&oura, "");
    let app = App::new(&config).unwrap();
    let base = serve(&app).await;

    let authorize = start_login(&base).await;
    assert_eq!(
        authorize["scope"],
        "daily heartrate spo2 stress heart_health ring_configuration"
    );
    assert_eq!(authorize["code_challenge_method"], "S256");
    assert_eq!(authorize["client_id"], "client");

    let callback = browser()
        .get(format!(
            "{base}/oauth/callback?code=the-code&state={}",
            authorize["state"]
        ))
        .send()
        .await
        .unwrap();

    assert_eq!(callback.status(), 303);
    assert_eq!(callback.headers()["location"], "/");
    let stored = TokenStore::new(config.state_dir.clone(), &config.token_encryption_key)
        .load(&alice())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.access_token, "connected");
    assert_eq!(
        sample(
            &app.metrics,
            r#"oura_exporter_account_connected{person="alice"}"#
        )
        .as_deref(),
        Some("1")
    );
}

#[tokio::test]
async fn rejects_unknown_logins_and_denied_access() {
    let oura = oura().await;
    let config = config(&oura, "");
    let app = App::new(&config).unwrap();
    let base = serve(&app).await;

    let unknown = browser()
        .get(format!("{base}/oauth/callback?code=x&state=forged"))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), 400);

    let authorize = start_login(&base).await;
    let denied = browser()
        .get(format!(
            "{base}/oauth/callback?error=access_denied&state={}",
            authorize["state"]
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 400);
    assert!(
        TokenStore::new(config.state_dir.clone(), &config.token_encryption_key)
            .load(&alice())
            .await
            .unwrap()
            .is_none()
    );
}

async fn admin_page(base: &str) -> String {
    let response = browser().get(format!("{base}/")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    response.text().await.unwrap()
}

#[tokio::test]
async fn page_shows_the_last_poll_and_the_ring() {
    let oura = oura().await;
    respond(&oura, "daily_readiness", json!([readiness_document()])).await;
    respond(&oura, "ring_configuration", ring_documents()).await;
    let config = config(&oura, "");
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let base = serve(&app).await;

    let before = admin_page(&base).await;
    assert!(before.contains("Waiting for a poll"));
    assert!(before.contains("Fetched after the account is connected."));

    let poller = tokio::spawn(app.pollers[0].clone().run(app.schedule));
    let mut page = String::new();
    eventually(async || {
        page = admin_page(&base).await;
        page.contains("Oura Ring Gen4")
    })
    .await;
    poller.abort();

    assert!(page.contains(r#"class="badge good">Polling"#), "{page}");
    assert!(page.contains("Horizon, stealth black, size 11"));
    assert!(page.contains("2.14.0"));
    assert!(page.contains("3 Nov 2026"), "set-up date in Helsinki time");
    assert!(page.contains("Last success"));
    assert!(page.contains("Reconnect"));
}

#[tokio::test]
async fn page_says_which_scopes_were_not_granted() {
    let oura = oura().await;
    Mock::given(method("GET"))
        .and(path("/v2/usercollection/ring_configuration"))
        .respond_with(ResponseTemplate::new(401).set_body_json(
            json!({"detail": "Token is not authorized access ring_configuration scope."}),
        ))
        .mount(&oura)
        .await;
    let config = config(&oura, "");
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let base = serve(&app).await;

    let poller = tokio::spawn(app.pollers[0].clone().run(app.schedule));
    let mut page = String::new();
    eventually(async || {
        page = admin_page(&base).await;
        page.contains("Scopes missing")
    })
    .await;
    poller.abort();

    assert!(
        page.contains("ring_configuration. Reconnect and allow them."),
        "{page}"
    );
    assert!(page.contains("the ring_configuration scope was not granted"));
}
