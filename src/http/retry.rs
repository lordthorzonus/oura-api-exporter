//! Retrying HTTP requests, shared by the Oura client and the database writers, so a brief
//! outage does not fail a poll or stop a backfill.

use std::time::Duration;

use reqwest::StatusCode;
use tracing::warn;
use url::Url;

use crate::error_chain;

pub const MAX_RETRIES: u32 = 3;
/// For a 429 without `Retry-After`.
const DEFAULT_RATE_LIMIT_WAIT: Duration = Duration::from_secs(60);
const MAX_WAIT: Duration = Duration::from_secs(300);

/// Sends until the response is final or [`MAX_RETRIES`] retries are used up. Rate limits
/// (429) and server errors (5xx) are retried, as are errors `is_transient` accepts, such as
/// a failed connection. The last response or error is returned as it is.
///
/// `send` is a closure returning a future rather than an async closure: the compiler
/// cannot yet prove an async closure's future `Send`, which `tokio::spawn` needs.
pub async fn send_with_retries<E, SendRequest, Sending>(
    url: &Url,
    is_transient: impl Fn(&E) -> bool,
    mut send: SendRequest,
) -> Result<reqwest::Response, E>
where
    E: std::error::Error,
    SendRequest: FnMut() -> Sending,
    Sending: Future<Output = Result<reqwest::Response, E>>,
{
    let mut retries = 0;
    loop {
        let sent = send().await;
        let wait = match &sent {
            Ok(response) => retry_wait(response, retries),
            Err(error) if is_transient(error) => Some(backoff(retries)),
            Err(_) => None,
        };
        match wait {
            Some(wait) if retries < MAX_RETRIES => {
                let reason = match &sent {
                    Ok(response) => response.status().to_string(),
                    Err(error) => error_chain(error),
                };
                warn!(%url, %reason, wait_seconds = wait.as_secs(), "retrying request");
                tokio::time::sleep(wait).await;
                retries += 1;
            }
            _ => return sent,
        }
    }
}

/// How long to wait before retrying this response, or `None` when it is final.
fn retry_wait(response: &reqwest::Response, retries: u32) -> Option<Duration> {
    let status = response.status();
    let fallback = if status == StatusCode::TOO_MANY_REQUESTS {
        DEFAULT_RATE_LIMIT_WAIT
    } else if status.is_server_error() {
        backoff(retries)
    } else {
        return None;
    };
    Some(retry_after(response).unwrap_or(fallback).min(MAX_WAIT))
}

/// 2, 4 and 8 seconds.
fn backoff(retries: u32) -> Duration {
    Duration::from_secs(2_u64.saturating_pow(retries.saturating_add(1)))
}

/// `Retry-After` in whole seconds, the form Oura sends.
fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_from_two_seconds() {
        let waits: Vec<u64> = (0..MAX_RETRIES)
            .map(|retries| backoff(retries).as_secs())
            .collect();
        assert_eq!(waits, vec![2, 4, 8]);
    }
}
