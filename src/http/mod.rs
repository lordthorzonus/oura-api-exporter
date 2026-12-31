//! HTTP shared by the Oura API, OAuth and the database writers.

pub mod retry;

use url::Url;

/// Oura rejects requests without a User-Agent.
pub const USER_AGENT: &str = concat!(env!("CARGO_PKG_NAME"), "/", env!("CARGO_PKG_VERSION"));

/// The HTTP client shared by the Oura API, OAuth and the exporters.
pub fn client(proxy: Option<&Url>) -> Result<reqwest::Client, reqwest::Error> {
    let builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(60));

    match proxy {
        Some(proxy) => builder.proxy(reqwest::Proxy::all(proxy.as_str())?).build(),
        None => builder.build(),
    }
}
