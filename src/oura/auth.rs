//! Oura OAuth2: authorization code flow with PKCE, and token refresh.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{TimeDelta, Utc};
use reqwest::StatusCode;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::{Mutex, MutexGuard};
use tracing::{error, info};
use url::Url;

use super::token_store::{StoredToken, TokenStore, TokenStoreError};
use crate::config::{OuraConfig, PersonId, Secret};
use crate::error_chain;
use crate::metrics::Metrics;

/// Refresh this long before expiry so a request never starts with a token about to expire.
const REFRESH_MARGIN: TimeDelta = TimeDelta::minutes(5);

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("person '{0}' has not connected an Oura account yet")]
    NotConnected(PersonId),

    #[error("token request to {url} failed")]
    Request {
        url: Url,
        #[source]
        source: reqwest::Error,
    },

    #[error("Oura token endpoint returned {status}: {body}")]
    Status { status: StatusCode, body: String },

    #[error("cannot decode Oura token response")]
    Decode(#[source] serde_json::Error),

    #[error("Oura token response has an invalid expires_in {0}")]
    InvalidExpiry(i64),

    #[error("cannot generate random bytes for PKCE")]
    Random(#[source] getrandom::Error),

    #[error(transparent)]
    Store(#[from] TokenStoreError),
}

#[derive(Debug, Clone)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Result<Pkce, AuthError> {
        let verifier = random_token()?;
        Ok(Pkce {
            challenge: pkce_challenge(&verifier),
            verifier,
        })
    }
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// 32 random bytes, base64url encoded: 43 characters, the minimum PKCE verifier length.
pub fn random_token() -> Result<String, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(AuthError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
}

#[derive(Debug)]
pub struct OAuthClient {
    http: reqwest::Client,
    client_id: String,
    client_secret: Secret,
    redirect_uri: Url,
    authorize_url: Url,
    token_url: Url,
}

/// Every scope an endpoint the exporter calls needs. The OpenAPI spec leaves out `stress` and
/// `ring_configuration`, but the API requires them. A person can still deny scopes on Oura's
/// consent page; those endpoints are then skipped.
const SCOPES: &str = "daily heartrate spo2 stress heart_health ring_configuration";

impl OAuthClient {
    pub fn new(http: reqwest::Client, config: &OuraConfig) -> OAuthClient {
        OAuthClient {
            http,
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
            redirect_uri: config.redirect_uri.clone(),
            authorize_url: config.authorize_url.clone(),
            token_url: config.token_url.clone(),
        }
    }

    pub fn authorize_url(&self, state: &str, pkce_challenge: &str) -> Url {
        let mut url = self.authorize_url.clone();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", self.redirect_uri.as_str())
            .append_pair("scope", SCOPES)
            .append_pair("state", state)
            .append_pair("code_challenge", pkce_challenge)
            .append_pair("code_challenge_method", "S256");
        url
    }

    pub async fn exchange_code(
        &self,
        code: &str,
        pkce_verifier: &str,
    ) -> Result<StoredToken, AuthError> {
        self.token_request(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("code_verifier", pkce_verifier),
        ])
        .await
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<StoredToken, AuthError> {
        self.token_request(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .await
    }

    async fn token_request(&self, params: &[(&str, &str)]) -> Result<StoredToken, AuthError> {
        let request_error = |source| AuthError::Request {
            url: self.token_url.clone(),
            source,
        };
        let credentials = [
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.expose()),
        ];
        let form: Vec<(&str, &str)> = params.iter().copied().chain(credentials).collect();

        let response = self
            .http
            .post(self.token_url.clone())
            .form(&form)
            .send()
            .await
            .map_err(request_error)?;
        let status = response.status();
        let body = response.bytes().await.map_err(request_error)?;

        if !status.is_success() {
            return Err(AuthError::Status {
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }

        let token: TokenResponse = serde_json::from_slice(&body).map_err(AuthError::Decode)?;
        let lifetime = TimeDelta::try_seconds(token.expires_in)
            .filter(|lifetime| *lifetime > TimeDelta::zero())
            .ok_or(AuthError::InvalidExpiry(token.expires_in))?;

        Ok(StoredToken {
            access_token: token.access_token,
            refresh_token: token.refresh_token,
            expires_at: Utc::now() + lifetime,
        })
    }
}

/// Holds a person's token lock; see [`PersonAuth::block_refreshes`].
#[must_use = "refreshes are blocked only while this lives"]
pub struct RefreshBlock<'a> {
    _token: MutexGuard<'a, Option<StoredToken>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenStatus {
    NotConnected,
    Connected { expires_at: chrono::DateTime<Utc> },
}

/// One person's tokens. The lock makes sure only one refresh runs at a time, because a
/// refresh token is invalid after its first use.
#[derive(Debug)]
pub struct PersonAuth {
    person: PersonId,
    oauth: Arc<OAuthClient>,
    store: Arc<TokenStore>,
    token: Mutex<Option<StoredToken>>,
    metrics: Arc<Metrics>,
}

impl PersonAuth {
    pub fn new(
        person: PersonId,
        oauth: Arc<OAuthClient>,
        store: Arc<TokenStore>,
        metrics: Arc<Metrics>,
    ) -> PersonAuth {
        PersonAuth {
            person,
            oauth,
            store,
            token: Mutex::new(None),
            metrics,
        }
    }

    pub fn person(&self) -> &PersonId {
        &self.person
    }

    /// Waits for a token refresh in progress to finish and keeps new ones from starting
    /// while the guard lives. Take it before the process exits: Oura has already spent the
    /// old refresh token when it answers, so exiting before the new one is saved logs the
    /// person out.
    pub async fn block_refreshes(&self) -> RefreshBlock<'_> {
        RefreshBlock {
            _token: self.token.lock().await,
        }
    }

    pub async fn access_token(&self) -> Result<String, AuthError> {
        let mut current = self.token.lock().await;
        let token = self.loaded(&mut current).await?;

        if token.expires_at - REFRESH_MARGIN > Utc::now() {
            return Ok(token.access_token.clone());
        }

        let refresh_token = token.refresh_token.clone();
        self.refresh_locked(&mut current, &refresh_token).await
    }

    /// For when Oura rejects an access token that has not expired yet, for example after
    /// it was revoked. A poll sends many requests at once and each gets rejected, but only
    /// the first refreshes; the rest get the token it saved.
    pub async fn refresh_rejected(&self, rejected: &str) -> Result<String, AuthError> {
        let mut current = self.token.lock().await;
        let token = self.loaded(&mut current).await?;
        if token.access_token != rejected {
            return Ok(token.access_token.clone());
        }
        let refresh_token = token.refresh_token.clone();
        self.refresh_locked(&mut current, &refresh_token).await
    }

    pub async fn connect(&self, token: StoredToken) -> Result<(), AuthError> {
        let mut current = self.token.lock().await;
        self.store.save(&self.person, &token).await?;
        self.record(Some(&token));
        *current = Some(token);
        info!(person = %self.person, "Oura account connected");
        Ok(())
    }

    pub async fn status(&self) -> Result<TokenStatus, AuthError> {
        let mut current = self.token.lock().await;
        match self.loaded(&mut current).await {
            Ok(token) => Ok(TokenStatus::Connected {
                expires_at: token.expires_at,
            }),
            Err(AuthError::NotConnected(_)) => Ok(TokenStatus::NotConnected),
            Err(error) => Err(error),
        }
    }

    async fn loaded<'a>(
        &self,
        current: &'a mut Option<StoredToken>,
    ) -> Result<&'a StoredToken, AuthError> {
        if current.is_none() {
            *current = self.store.load(&self.person).await?;
            self.record(current.as_ref());
        }
        current
            .as_ref()
            .ok_or_else(|| AuthError::NotConnected(self.person.clone()))
    }

    async fn refresh_locked(
        &self,
        current: &mut Option<StoredToken>,
        refresh_token: &str,
    ) -> Result<String, AuthError> {
        let refreshed = self.oauth.refresh(refresh_token).await;
        self.metrics.token_refreshed(&self.person, &refreshed);
        let token = refreshed?;
        self.record(Some(&token));
        // The old refresh token is already spent, so the new one must be kept even when
        // saving fails. It then lives in memory until the next restart.
        if let Err(error) = self.store.save(&self.person, &token).await {
            self.metrics.token_save_failed(&self.person);
            error!(person = %self.person, error = %error_chain(&error), "cannot save refreshed Oura token; the person must connect again after a restart");
        }
        let access_token = token.access_token.clone();
        *current = Some(token);
        info!(person = %self.person, "Oura token refreshed");
        Ok(access_token)
    }
}

impl PersonAuth {
    fn record(&self, token: Option<&StoredToken>) {
        self.metrics
            .account(&self.person, token.map(|token| token.expires_at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_is_base64url_sha256_of_verifier() {
        // Expected value from:
        // printf '%s' "$verifier" | openssl dgst -sha256 -binary | base64 | tr '+/' '-_' | tr -d '='
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mJ92K9qlvJAbkTMFcwxbeCRR_kArvc"),
            "2HEIqH69sIdX5hv1eqEmN4VPaPZZNQlmbK3bKmKZv8E"
        );
    }

    #[test]
    fn generated_verifier_has_minimum_pkce_length() {
        assert_eq!(Pkce::generate().unwrap().verifier.len(), 43);
    }
}
