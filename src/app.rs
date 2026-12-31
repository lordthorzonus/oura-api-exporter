//! Builds the exporter from its configuration. `main` runs it; integration tests build it
//! the same way against mock servers, so they cover the real wiring.

use std::sync::Arc;

use thiserror::Error;

use crate::admin::AdminState;
use crate::config::Config;
use crate::exporters::mqtt::MqttConnection;
use crate::exporters::{Exporters, ExportersError};
use crate::http;
use crate::metrics::Metrics;
use crate::oura::auth::{OAuthClient, PersonAuth};
use crate::oura::client::OuraClient;
use crate::oura::token_store::TokenStore;
use crate::poller::backfill::Backfiller;
use crate::poller::status::PollStatuses;
use crate::poller::{PersonPoller, Schedule};
use crate::state_file::StateDir;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("cannot build HTTP client")]
    Http(#[source] reqwest::Error),

    #[error(transparent)]
    Exporters(#[from] ExportersError),
}

pub struct App {
    pub metrics: Arc<Metrics>,
    pub exporters: Arc<Exporters>,
    /// One per configured person, in configuration order.
    pub pollers: Vec<PersonPoller>,
    pub schedule: Schedule,
    pub backfiller: Arc<Backfiller>,
    pub admin: Arc<AdminState>,
    /// Each person's tokens, for waiting on refreshes before exiting.
    pub auths: Vec<Arc<PersonAuth>>,
    /// Must be run for MQTT messages to be sent.
    pub mqtt: Option<MqttConnection>,
}

impl App {
    pub fn new(config: &Config) -> Result<App, AppError> {
        let metrics = Arc::new(Metrics::default());
        let http = http::client(config.oura.proxy.as_ref()).map_err(AppError::Http)?;
        let oauth = Arc::new(OAuthClient::new(http.clone(), &config.oura));
        let store = Arc::new(TokenStore::new(
            config.state_dir.clone(),
            &config.token_encryption_key,
        ));
        let state = StateDir::new(config.state_dir.clone());
        let (exporters, mqtt) = Exporters::from_config(http.clone(), config, metrics.clone())?;
        let exporters = Arc::new(exporters);
        let poll_statuses = Arc::new(PollStatuses::default());

        let mut pollers = Vec::new();
        let mut admin_persons = Vec::new();
        let mut auths = Vec::new();
        for person in &config.persons {
            let auth = Arc::new(PersonAuth::new(
                person.id.clone(),
                oauth.clone(),
                store.clone(),
                metrics.clone(),
            ));
            let client = OuraClient::new(
                http.clone(),
                config.oura.api_url.clone(),
                auth.clone(),
                metrics.clone(),
            );
            pollers.push(PersonPoller::new(
                person.clone(),
                client,
                exporters.clone(),
                state.clone(),
                poll_statuses.clone(),
                metrics.clone(),
            ));
            auths.push(auth.clone());
            admin_persons.push((person.clone(), auth));
        }

        let backfiller = Arc::new(Backfiller::new(pollers.clone(), metrics.clone()));
        let admin = Arc::new(AdminState::new(
            admin_persons,
            oauth,
            backfiller.clone(),
            poll_statuses,
        ));

        Ok(App {
            metrics,
            exporters,
            pollers,
            schedule: Schedule {
                interval: config.poll_interval,
                lookback: config.lookback,
                startup_lookback: config.startup_lookback,
            },
            backfiller,
            admin,
            auths,
            mqtt,
        })
    }
}
