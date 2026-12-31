//! HTTP client for the Oura API v2 user collection endpoints.

use std::sync::Arc;

use chrono::{DateTime, Days, SecondsFormat, TimeDelta, Utc};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use thiserror::Error;
use url::Url;

use super::auth::{AuthError, PersonAuth};
use super::endpoint::{Collection, Endpoint, RangeQuery, UnrangedCollection};
use super::model::Page;
use crate::http::retry::send_with_retries;
use crate::metrics::Metrics;
use crate::time_range::time_chunks;

#[derive(Debug, Error)]
pub enum OuraApiError {
    #[error(transparent)]
    Auth(#[from] AuthError),

    /// The person did not grant the scope this endpoint needs. Connecting the account again
    /// with the scope fixes it; refreshing the token does not.
    #[error("Oura denied {endpoint} because the token lacks a scope: {detail}")]
    MissingScope { endpoint: Endpoint, detail: String },

    #[error("request to {url} failed")]
    Request {
        url: Url,
        #[source]
        source: reqwest::Error,
    },

    #[error("Oura API returned {status} for {url}: {body}")]
    Status {
        url: Url,
        status: StatusCode,
        body: String,
    },

    #[error("cannot decode Oura API response from {url}")]
    Decode {
        url: Url,
        #[source]
        source: serde_json::Error,
    },

    #[error("invalid Oura API URL for {endpoint}")]
    Path {
        endpoint: Endpoint,
        #[source]
        source: url::ParseError,
    },
}

/// Oura answers 400 "Timerange between start and endtime has to be less than or equal to
/// 30 days" for longer heart rate ranges.
const MAX_TIME_SERIES_RANGE: TimeDelta = TimeDelta::days(30);

/// Matches Oura's "Token is not authorized access spo2 scope." responses.
fn is_missing_scope(body: &str) -> bool {
    body.contains("not authorized access") && body.contains("scope")
}

#[derive(Debug, Clone)]
pub struct OuraClient {
    http: reqwest::Client,
    api_url: Url,
    auth: Arc<PersonAuth>,
    pub(super) metrics: Arc<Metrics>,
}

impl OuraClient {
    pub fn new(
        http: reqwest::Client,
        api_url: Url,
        auth: Arc<PersonAuth>,
        metrics: Arc<Metrics>,
    ) -> OuraClient {
        OuraClient {
            http,
            api_url,
            auth,
            metrics,
        }
    }

    pub fn auth(&self) -> &Arc<PersonAuth> {
        &self.auth
    }

    /// Every `T` in `start..end`. Endpoints queried by day get one extra day on each side:
    /// a document's `day` is the person's local date, which can be a day off the UTC date
    /// either way.
    pub async fn fetch<T: Collection>(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<T>, OuraApiError> {
        match T::QUERY {
            RangeQuery::ByDay => {
                let first_day = start.date_naive() - Days::new(1);
                let last_day = end.date_naive() + Days::new(1);
                let query = vec![
                    ("start_date", first_day.to_string()),
                    ("end_date", last_day.to_string()),
                ];
                self.get_all(T::ENDPOINT, query).await
            }
            RangeQuery::ByTime => self.by_time(start, end).await,
        }
    }

    /// Every `T` the endpoint lists.
    pub async fn fetch_every<T: UnrangedCollection>(&self) -> Result<Vec<T>, OuraApiError> {
        self.get_all(T::ENDPOINT, Vec::new()).await
    }

    /// Splits the range into requests of at most 30 days, the most the time series
    /// endpoints accept.
    async fn by_time<T: Collection>(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<T>, OuraApiError> {
        let mut rows = Vec::new();
        for (chunk_start, chunk_end) in time_chunks(start, end, MAX_TIME_SERIES_RANGE) {
            let query = vec![
                (
                    "start_datetime",
                    chunk_start.to_rfc3339_opts(SecondsFormat::Secs, true),
                ),
                (
                    "end_datetime",
                    chunk_end.to_rfc3339_opts(SecondsFormat::Secs, true),
                ),
            ];
            rows.extend(self.get_all::<T>(T::ENDPOINT, query).await?);
        }
        Ok(rows)
    }

    /// Follows `next_token` until the last page.
    async fn get_all<T: DeserializeOwned>(
        &self,
        endpoint: Endpoint,
        query: Vec<(&'static str, String)>,
    ) -> Result<Vec<T>, OuraApiError> {
        let url = self
            .api_url
            .join(&endpoint.path())
            .map_err(|source| OuraApiError::Path { endpoint, source })?;
        let mut items = Vec::new();
        let mut next_token: Option<String> = None;

        loop {
            let mut page_query = query.clone();
            page_query.extend(next_token.map(|token| ("next_token", token)));

            let page: Page<T> = self.get(endpoint, &url, &page_query).await?;
            items.extend(page.data);

            match page.next_token {
                Some(token) => next_token = Some(token),
                None => return Ok(items),
            }
        }
    }

    async fn get<T: DeserializeOwned>(
        &self,
        endpoint: Endpoint,
        url: &Url,
        query: &[(&'static str, String)],
    ) -> Result<T, OuraApiError> {
        let is_transient = |error: &OuraApiError| matches!(error, OuraApiError::Request { .. });
        let response = send_with_retries(url, is_transient, || {
            self.send_authorized(endpoint, url, query)
        })
        .await?;

        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|source| OuraApiError::Request {
                url: url.clone(),
                source,
            })?;

        if !status.is_success() {
            return Err(OuraApiError::Status {
                url: url.clone(),
                status,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        }

        serde_json::from_slice(&body).map_err(|source| OuraApiError::Decode {
            url: url.clone(),
            source,
        })
    }

    /// Retries once with a refreshed token when Oura rejects the current one. Oura also
    /// answers 401 for a missing scope; refreshing would spend the one-time refresh token
    /// for nothing, so that is returned as `MissingScope` instead.
    async fn send_authorized(
        &self,
        endpoint: Endpoint,
        url: &Url,
        query: &[(&'static str, String)],
    ) -> Result<reqwest::Response, OuraApiError> {
        let token = self.auth.access_token().await?;
        let response = self.send(endpoint, url, query, &token).await?;
        if response.status() != StatusCode::UNAUTHORIZED {
            return Ok(response);
        }

        let body = response
            .text()
            .await
            .map_err(|source| OuraApiError::Request {
                url: url.clone(),
                source,
            })?;
        if is_missing_scope(&body) {
            return Err(OuraApiError::MissingScope {
                endpoint,
                detail: body,
            });
        }

        let token = self.auth.refresh_rejected(&token).await?;
        self.send(endpoint, url, query, &token).await
    }

    async fn send(
        &self,
        endpoint: Endpoint,
        url: &Url,
        query: &[(&'static str, String)],
        token: &str,
    ) -> Result<reqwest::Response, OuraApiError> {
        let response = self
            .http
            .get(url.clone())
            .query(query)
            .bearer_auth(token)
            .send()
            .await;
        let status = response
            .as_ref()
            .ok()
            .map(|response| response.status().as_u16());
        self.metrics.api_request(endpoint, status);
        response.map_err(|source| OuraApiError::Request {
            url: url.clone(),
            source,
        })
    }
}
