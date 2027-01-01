# oura-api-exporter

Polls the Oura API v2 per person and exports to VictoriaMetrics or InfluxDB (line protocol) and Home Assistant (MQTT discovery).

## Done means green

```sh
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

Tests need no network and no Docker. CI (`.github/workflows/ci.yml`) runs the same commands with `--locked`, plus rustdoc with `-D warnings`; `image.yml` builds the Docker image for amd64 and arm64 and pushes it to ghcr.io from main and `v*` tags. Check a Dockerfile change with `docker build -t oura-api-exporter:dev .` and a throwaway configuration and state directory, never the real `state/`.

## Where tests go

- Pure logic (conversion, rendering, discovery and state payloads): `#[cfg(test)]` module in the same file, asserting exact output (line protocol strings, JSON via `serde_json::json!`).
- Anything that does I/O: `tests/integration/`, one module per area, one test binary. Build the exporter with `common::config(&oura, extra_yaml)` and `App::new`, the same wiring `main` uses, so tests cover it. `wiremock` stands in for Oura and VictoriaMetrics (`common::oura()` answers every endpoint with an empty page; mount data with `respond`), `rumqttd` runs an MQTT broker in-process (`mqtt::broker()`). Assert metrics with `common::sample`.
- Requests that fail with 429 or 5xx are retried with 2, 4 and 8 second waits; failing mocks send `retry-after: 0` so tests stay fast. When two wiremock mocks match, the higher priority wins, then the one mounted first; to replace an answer, mount it with `.with_priority(1)`.
- Properties with `proptest!` go in the same `#[cfg(test)]` module, with shared strategies in `src/strategies.rs`. `tests/integration/responses.rs` generates pages from the Oura spec and checks each document decodes and is kept or reported. A failure prints the smallest input; add it as an example test. Run `PROPTEST_CASES=10000 cargo test` after changing a property or a model type. rustfmt skips `proptest!` bodies; wrap them by hand.
- Fixtures come from the Oura OpenAPI spec or made-up values, never from a real account.

## Checking against real services

Dev stack: `docker compose -f dev/docker-compose.yml up -d` (VictoriaMetrics :8428, Grafana :3000, Mosquitto :1883). Add `--profile homeassistant` for Home Assistant :8123, then run `dev/homeassistant/setup.sh` once on a fresh volume. Add `--profile influxdb` for InfluxDB 2 :8086 (org `dev`, bucket `oura`, token `dev-token`).

Run the exporter with `cargo run`; it reads the git-ignored `configuration.yaml` (template: `configuration.example.yaml`). Admin page: http://localhost:8081/ (connect accounts, start a backfill with `POST /backfill`, form fields `person` and `from`). Run a backfill of years from `cargo build --release`; the debug build is slow at rendering millions of lines.

- Oura response shapes: `cargo run --example probe -- <person> <path?query> <file>` writes the body to the file and prints only the status; it reads the stored access token and never refreshes it. The spec is `dev/oura/openapi.json` (version 1.44); `jq -c --arg s PublicDailySpO2 -f dev/oura/openapi-schema.jq dev/oura/openapi.json` prints one schema. `tests/integration/responses.rs` generates pages from it, so a newer spec goes there too.
- VictoriaMetrics: query `/api/v1/query`; daily series need `last_over_time(...[1d])`.
- InfluxDB: Flux to `/api/v2/query?org=dev` with `Authorization: Token dev-token`.
- MQTT: `docker exec dev-mosquitto-1 mosquitto_sub -t 'oura/#' -t 'homeassistant/#' -v`.
- Home Assistant: entities are `sensor.oura_<person>_*`; check its log for `mqtt` warnings after a discovery change. Renamed entity keys leave the old entities behind; recreate the dev volume.
- Grafana dashboard: edit `dev/grafana/dashboard.py`, regenerate with `python3 -I dev/grafana/dashboard.py dev/grafana/provisioning/dashboards/oura.json`, restart Grafana. Queries use MetricsQL and the `${datasource}` variable, because data source uids differ between Grafanas. Check it with real data by selecting a data source that points at a VictoriaMetrics with a backfill. Take screenshots through the browse tool; headless Chrome leaves state timelines blank.

## Real account and data

- One exporter per `state_dir`: an Oura refresh token works once, so two processes refreshing the same token log the person out.
- Token files in `state/` are encrypted with `token_encryption_key` from `configuration.yaml`; that file holds secrets, so read its fields with `grep` or `jq` and never print them. A new key means each person connects again. `state/<person>.poll.json` holds only the last successful poll's end; deleting it makes the next start fetch `startup_lookback`.
- Deleting series in VictoriaMetrics (`/api/v1/admin/tsdb/delete_series`) or recreating volumes other than dev Home Assistant needs the user's go-ahead. A rerun backfill overwrites values with the same timestamps.
- After changing `SCOPES` in `oura/auth.rs`, each person has to connect their account again on the admin page.
