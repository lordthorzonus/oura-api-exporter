//! Publishes the newest values to Home Assistant over MQTT, with device discovery.
//!
//! Building messages is pure (`discovery`, `state`); this module only sends them.
//! Everything is retained, so Home Assistant gets the current values after a restart.

mod discovery;
mod groups;
mod sensor;
mod state;
mod topics;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rumqttc::{
    AsyncClient, ClientError, Event, EventLoop, LastWill, MqttOptions, Packet, QoS, Transport,
};
use thiserror::Error;
use tracing::{info, warn};
use url::Url;

use crate::config::{MqttConfig, Person, PersonId, Secret};
use crate::domain::OuraBatch;
use crate::domain::ring::Ring;
use crate::error_chain;
use crate::metrics::Metrics;
pub use discovery::discovery;
use groups::Latest;
pub use state::Availability;
pub use topics::Topics;

#[derive(Debug, Error)]
pub enum MqttError {
    #[error("MQTT URL {0} must use mqtt:// or mqtts:// and include a host")]
    InvalidUrl(Url),

    #[error("cannot read MQTT CA certificate '{path}'")]
    CaFile {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// The queue only fills while the broker is unreachable. Messages are retained and
    /// sent again on the next poll, so dropping them loses nothing for long.
    #[error("cannot queue MQTT message for {topic}")]
    Queue {
        topic: String,
        #[source]
        source: ClientError,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MqttMessage {
    pub topic: String,
    pub payload: String,
    pub retain: bool,
}

/// Room for discovery, availability and every group's state of a few persons. Messages
/// are queued without waiting, so a broker outage never holds up a poll.
const QUEUE_CAPACITY: usize = 256;
const RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// A person's discovery message is about 35 KB, over rumqttc's 10 KB default. Incoming
/// messages are only Home Assistant's short status.
const MAX_OUTGOING_PACKET_SIZE: usize = 256 * 1024;
const MAX_INCOMING_PACKET_SIZE: usize = 10 * 1024;

#[derive(Debug, Clone)]
pub struct MqttExporter {
    client: AsyncClient,
    topics: Topics,
    persons: Vec<Person>,
    /// Each person's ring for discovery, shared with the connection so a reconnect sends
    /// it too.
    rings: Arc<Mutex<HashMap<PersonId, Ring>>>,
}

/// Drives the MQTT connection. Run it for the lifetime of the exporter.
pub struct MqttConnection {
    exporter: MqttExporter,
    event_loop: EventLoop,
    metrics: Arc<Metrics>,
}

impl MqttExporter {
    pub fn connect(
        config: &MqttConfig,
        persons: Vec<Person>,
        metrics: Arc<Metrics>,
    ) -> Result<(MqttExporter, MqttConnection), MqttError> {
        let topics = Topics::new(&config.discovery_prefix, &config.base_topic);
        let options = options(config, &topics)?;
        let (client, event_loop) = AsyncClient::new(options, QUEUE_CAPACITY);
        let exporter = MqttExporter {
            client,
            topics,
            persons,
            rings: Arc::new(Mutex::new(HashMap::new())),
        };
        let connection = MqttConnection {
            exporter: exporter.clone(),
            event_loop,
            metrics,
        };
        Ok((exporter, connection))
    }

    /// Publishes the person's newest values. Only for live polls: a backfill chunk's newest
    /// values are old and would replace the current ones.
    pub fn publish(&self, person: &Person, batch: &OuraBatch) -> Result<usize, MqttError> {
        let mut messages = vec![state::person_availability(
            &person.id,
            &self.topics,
            Availability::Online,
        )];
        messages.extend(states(person, &self.topics, batch));
        self.send(&messages)?;
        Ok(messages.len())
    }

    /// Sends the person's discovery again with their new ring.
    pub fn ring_changed(&self, person: &Person, ring: &Ring) -> Result<(), MqttError> {
        self.rings().insert(person.id.clone(), ring.clone());
        self.send(&[discovery(person, Some(ring), &self.topics)])
    }

    pub fn set_availability(
        &self,
        person: &PersonId,
        availability: Availability,
    ) -> Result<(), MqttError> {
        self.send(&[state::person_availability(
            person,
            &self.topics,
            availability,
        )])
    }

    fn announce(&self) -> Result<(), MqttError> {
        let mut messages = vec![state::exporter_status(&self.topics, Availability::Online)];
        let rings = self.rings().clone();
        messages.extend(
            self.persons
                .iter()
                .map(|person| discovery(person, rings.get(&person.id), &self.topics)),
        );
        self.send(&messages)
    }

    /// Never held across an `.await`, so a plain mutex. Each ring is replaced whole, so a
    /// map left by a panicking thread is still consistent.
    fn rings(&self) -> MutexGuard<'_, HashMap<PersonId, Ring>> {
        self.rings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, messages: &[MqttMessage]) -> Result<(), MqttError> {
        for message in messages {
            self.client
                .try_publish(
                    &message.topic,
                    QoS::AtLeastOnce,
                    message.retain,
                    message.payload.as_bytes(),
                )
                .map_err(|source| MqttError::Queue {
                    topic: message.topic.clone(),
                    source,
                })?;
        }
        Ok(())
    }
}

/// One retained state message per group of `batch` that has a value, with its newest one.
pub fn states(person: &Person, topics: &Topics, batch: &OuraBatch) -> Vec<MqttMessage> {
    state::states(person, topics, &Latest::from(batch))
}

impl MqttConnection {
    /// Reconnects forever. Discovery is sent on every connect and whenever Home Assistant
    /// announces it has (re)started.
    pub async fn run(mut self) {
        let home_assistant_status = self.exporter.topics.home_assistant_status();
        loop {
            match self.event_loop.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    info!("connected to MQTT broker");
                    self.metrics.mqtt_connected(true);
                    let subscribed = self
                        .exporter
                        .client
                        .try_subscribe(&home_assistant_status, QoS::AtLeastOnce);
                    if let Err(error) = subscribed {
                        warn!(error = %error_chain(&error), "cannot subscribe to Home Assistant status");
                    }
                    self.announce();
                }
                Ok(Event::Incoming(Packet::Publish(publish)))
                    if publish.topic == home_assistant_status
                        && publish.payload.as_ref() == b"online" =>
                {
                    info!("Home Assistant started; sending discovery");
                    self.announce();
                }
                Ok(_) => {}
                Err(error) => {
                    self.metrics.mqtt_connected(false);
                    warn!(error = %error_chain(&error), "MQTT connection failed; reconnecting");
                    tokio::time::sleep(RECONNECT_DELAY).await;
                }
            }
        }
    }

    fn announce(&self) {
        if let Err(error) = self.exporter.announce() {
            warn!(error = %error_chain(&error), "cannot send MQTT discovery");
        }
    }
}

fn options(config: &MqttConfig, topics: &Topics) -> Result<MqttOptions, MqttError> {
    let invalid = || MqttError::InvalidUrl(config.url.clone());
    let tls = match config.url.scheme() {
        "mqtt" => false,
        "mqtts" => true,
        _ => return Err(invalid()),
    };
    let host = config.url.host_str().ok_or_else(invalid)?;
    let port = config.url.port().unwrap_or(if tls { 8883 } else { 1883 });

    let mut options = MqttOptions::new(&config.client_id, host, port);
    options.set_keep_alive(Duration::from_secs(30));
    options.set_max_packet_size(MAX_INCOMING_PACKET_SIZE, MAX_OUTGOING_PACKET_SIZE);
    options.set_last_will(LastWill::new(
        topics.exporter_status(),
        "offline",
        QoS::AtLeastOnce,
        true,
    ));
    if let Some(username) = &config.username {
        options.set_credentials(
            username,
            config
                .password
                .as_ref()
                .map(Secret::expose)
                .unwrap_or_default(),
        );
    }
    if tls {
        options.set_transport(match &config.ca_file {
            Some(path) => {
                let ca = std::fs::read(path).map_err(|source| MqttError::CaFile {
                    path: path.clone(),
                    source,
                })?;
                Transport::tls(ca, None, None)
            }
            None => Transport::tls_with_default_config(),
        });
    }
    Ok(options)
}
