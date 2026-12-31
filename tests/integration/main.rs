//! Integration tests: the crate's public API against mock HTTP servers and an in-process
//! MQTT broker. One test binary, so shared helpers compile once.

mod admin;
mod backfill;
mod common;
mod config;
mod metrics;
mod mqtt;
mod oura_client;
mod poll;
mod responses;
