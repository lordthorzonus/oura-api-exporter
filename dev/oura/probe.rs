//! Calls the real Oura API with a person's stored token, for checking response shapes.
//!
//! Usage: `cargo run --example probe -- <person> <path-and-query> <output-file>`
//! Example: `cargo run --example probe -- juuso 'v2/usercollection/daily_spo2?start_date=2026-12-01' spo2.json`
//!
//! Prints the HTTP status; the body goes to the output file. The token is never printed. It
//! only reads the stored access token and never refreshes it, so it cannot spend the one-time
//! refresh token of a running exporter. When the access token has expired, Oura answers 401;
//! the exporter refreshes it on its next poll.

use std::path::PathBuf;

use anyhow::{Context, bail};
use ouraring_api_exporter::config::{Config, PersonId};
use ouraring_api_exporter::http;
use ouraring_api_exporter::oura::token_store::TokenStore;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Ok([person, path, output]) = <[String; 3]>::try_from(args) else {
        bail!("usage: cargo run --example probe -- <person> <path-and-query> <output-file>");
    };
    let config_path = std::env::var_os("CONFIGURATION_FILE_PATH")
        .map_or_else(|| PathBuf::from("configuration.yaml"), PathBuf::from);
    let config = Config::load(&config_path)?;
    let person = PersonId::parse(&person)?;

    let store = TokenStore::new(config.state_dir.clone(), &config.token_encryption_key);
    let Some(token) = store.load(&person).await? else {
        bail!("{person} has not connected an Oura account");
    };
    let url = config.oura.api_url.join(&path)?;
    let response = http::client(config.oura.proxy.as_ref())?
        .get(url)
        .bearer_auth(&token.access_token)
        .send()
        .await?;
    let status = response.status();
    let body = response.bytes().await?;
    tokio::fs::write(&output, &body)
        .await
        .with_context(|| format!("cannot write {output}"))?;
    #[expect(clippy::print_stdout, reason = "the status is this tool's output")]
    {
        println!("{}", status.as_u16());
    }
    Ok(())
}
