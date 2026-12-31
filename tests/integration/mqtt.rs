//! MQTT against an in-process broker: discovery, state, availability and the last will.

use std::time::Duration;

use ouraring_api_exporter::app::App;
use ouraring_api_exporter::config::Config;
use ouraring_api_exporter::exporters::ExportMode;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use wiremock::MockServer;

use crate::common::{
    alice, config, connect, oura, range, readiness_document, respond, ring_documents,
};

/// Starts a broker on a free port. It runs on its own thread until the test process ends.
fn broker() -> u16 {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config: rumqttd::Config = serde_json::from_value(json!({
        "id": 0,
        "router": {
            "max_connections": 16,
            "max_outgoing_packet_count": 200,
            "max_segment_size": 10_485_760,
            "max_segment_count": 10
        },
        "v4": {
            "1": {
                "name": "v4",
                "listen": format!("127.0.0.1:{port}"),
                "next_connection_delay_ms": 1,
                "connections": {
                    "connection_timeout_ms": 5000,
                    "max_payload_size": 1_048_576,
                    "max_inflight_count": 100
                }
            }
        }
    }))
    .unwrap();
    std::thread::spawn(move || rumqttd::Broker::new(config).start().unwrap());
    port
}

#[derive(Debug)]
struct Message {
    topic: String,
    payload: String,
}

/// Subscribes to everything the exporter publishes. Retained messages arrive first.
fn subscribe(port: u16) -> mpsc::UnboundedReceiver<Message> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let mut options = MqttOptions::new("test-subscriber", "127.0.0.1", port);
    options.set_max_packet_size(1024 * 1024, 1024 * 1024);
    let (client, mut event_loop) = AsyncClient::new(options, 16);
    tokio::spawn(async move {
        loop {
            match event_loop.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    for topic in ["oura/#", "homeassistant/#"] {
                        client.subscribe(topic, QoS::AtLeastOnce).await.unwrap();
                    }
                }
                Ok(Event::Incoming(Packet::Publish(publish))) => {
                    let message = Message {
                        topic: publish.topic,
                        payload: String::from_utf8(publish.payload.to_vec()).unwrap(),
                    };
                    if sender.send(message).is_err() {
                        return;
                    }
                }
                Ok(_) => {}
                // The broker may not listen yet.
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    });
    receiver
}

/// The latest payload per topic until `done` holds, failing after five seconds.
async fn collect(
    receiver: &mut mpsc::UnboundedReceiver<Message>,
    done: impl Fn(&std::collections::HashMap<String, String>) -> bool,
) -> std::collections::HashMap<String, String> {
    let mut latest = std::collections::HashMap::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !done(&latest) {
            let message = receiver.recv().await.unwrap();
            latest.insert(message.topic, message.payload);
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out; received {:?}", latest.keys()));
    latest
}

async fn app(oura: &MockServer, port: u16) -> (App, Config) {
    let config = config(
        oura,
        &format!("mqtt:\n  url: mqtt://127.0.0.1:{port}\n  client_id: exporter\n"),
    );
    connect(&config).await;
    let mut app = App::new(&config).unwrap();
    tokio::spawn(app.mqtt.take().unwrap().run());
    (app, config)
}

fn json(payload: &str) -> Value {
    serde_json::from_str(payload).unwrap()
}

#[tokio::test]
async fn live_poll_publishes_discovery_state_and_availability() {
    let oura = oura().await;
    respond(&oura, "daily_readiness", json!([readiness_document()])).await;
    let port = broker();
    let (app, _config) = app(&oura, port).await;
    let (start, end) = range();

    let summary = app.pollers[0]
        .poll(start, end, ExportMode::Live)
        .await
        .unwrap();
    let mut receiver = subscribe(port);
    let latest = collect(&mut receiver, |latest| {
        [
            "homeassistant/device/oura_alice/config",
            "oura/status",
            "oura/alice/availability",
            "oura/alice/readiness",
        ]
        .iter()
        .all(|topic| latest.contains_key(*topic))
    })
    .await;

    // Availability and readiness; other types had no value.
    assert_eq!(summary.exported.mqtt_messages, 2);
    let discovery = json(&latest["homeassistant/device/oura_alice/config"]);
    assert_eq!(discovery["device"]["name"], "Oura Alice");
    assert_eq!(
        discovery["components"]["readiness_score"]["state_topic"],
        "oura/alice/readiness"
    );
    assert_eq!(latest["oura/status"], "online");
    assert_eq!(latest["oura/alice/availability"], "online");
    let readiness = json(&latest["oura/alice/readiness"]);
    assert_eq!(readiness["day"], "2024-06-02");
    assert_eq!(readiness["readiness_score"], json!(85.0));
    assert_eq!(readiness["readiness_hrv_balance"], json!(80.0));
}

#[tokio::test]
async fn scheduled_poll_shows_the_current_ring_in_home_assistant() {
    let oura = oura().await;
    respond(&oura, "ring_configuration", ring_documents()).await;
    let port = broker();
    let (app, _config) = app(&oura, port).await;
    let mut receiver = subscribe(port);

    let poller = tokio::spawn(app.pollers[0].clone().run(app.schedule));
    let latest = collect(&mut receiver, |latest| {
        latest
            .get("homeassistant/device/oura_alice/config")
            .is_some_and(|payload| json(payload)["device"]["model"] == "Oura Ring Gen4")
    })
    .await;
    poller.abort();

    let device = &json(&latest["homeassistant/device/oura_alice/config"])["device"];
    assert_eq!(device["sw_version"], "2.14.0");
    assert_eq!(device["hw_version"], "Horizon, stealth black, size 11");
}

#[tokio::test]
async fn backfill_publishes_no_state() {
    let oura = oura().await;
    respond(&oura, "daily_readiness", json!([readiness_document()])).await;
    let port = broker();
    let (app, _config) = app(&oura, port).await;
    let (start, end) = range();

    let summary = app.pollers[0]
        .poll(start, end, ExportMode::Backfill)
        .await
        .unwrap();
    let mut receiver = subscribe(port);
    let latest = collect(&mut receiver, |latest| {
        latest.contains_key("homeassistant/device/oura_alice/config")
    })
    .await;
    // Retained messages arrive together on subscribe, so anything published is here by now.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut topics: Vec<String> = latest.into_keys().collect();
    while let Ok(message) = receiver.try_recv() {
        topics.push(message.topic);
    }

    assert_eq!(summary.exported.mqtt_messages, 0);
    assert!(
        !topics.iter().any(|topic| topic.starts_with("oura/alice/")),
        "{topics:?}"
    );
}

#[tokio::test]
async fn disconnected_person_and_stopped_exporter_become_unavailable() {
    let oura = oura().await;
    let port = broker();
    let config = config(
        &oura,
        &format!("mqtt:\n  url: mqtt://127.0.0.1:{port}\n  client_id: exporter\n"),
    );
    let mut app = App::new(&config).unwrap();
    let connection = tokio::spawn(app.mqtt.take().unwrap().run());
    let mut receiver = subscribe(port);
    collect(&mut receiver, |latest| {
        latest.get("oura/status").map(String::as_str) == Some("online")
    })
    .await;

    app.exporters.person_not_connected(&alice()).unwrap();
    collect(&mut receiver, |latest| {
        latest.get("oura/alice/availability").map(String::as_str) == Some("offline")
    })
    .await;

    // Dropping the connection without a disconnect makes the broker send the last will.
    connection.abort();
    collect(&mut receiver, |latest| {
        latest.get("oura/status").map(String::as_str) == Some("offline")
    })
    .await;
}

#[tokio::test]
async fn a_broker_outage_does_not_fail_polls() {
    let oura = oura().await;
    respond(&oura, "daily_readiness", json!([readiness_document()])).await;
    // Nothing listens here, and the connection is never run, so the queue fills up.
    let config = config(&oura, "mqtt:\n  url: mqtt://127.0.0.1:1\n");
    connect(&config).await;
    let app = App::new(&config).unwrap();
    let (start, end) = range();

    // Each poll queues availability and readiness, so the 256-message queue overflows.
    for _ in 0..150 {
        app.pollers[0]
            .poll(start, end, ExportMode::Live)
            .await
            .unwrap();
    }

    let mqtt_errors: u32 = crate::common::sample(
        &app.metrics,
        r#"oura_exporter_export_errors_total{exporter="mqtt"}"#,
    )
    .unwrap()
    .parse()
    .unwrap();
    assert!(mqtt_errors > 0);
}
