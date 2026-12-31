# Oura API exporter

Polls the [Oura API v2](https://cloud.ouraring.com/v2/docs) for one or more people and exports their data to:

- **VictoriaMetrics or InfluxDB**, as InfluxDB line protocol, for history and dashboards. You can write to both.
- **Home Assistant**, over MQTT with device discovery, for current values and automations.

Each person connects their own Oura account once through a small admin page. After that the exporter refreshes their tokens itself.

## Data

| Oura data | Measurement | Home Assistant |
|---|---|---|
| Heart rate | `oura_heart_rate` | latest value |
| HRV during sleep | `oura_hrv` | latest value |
| Sleep periods, phases, averages | `oura_sleep` | last long sleep |
| Sleep score and contributors | `oura_daily_sleep`, `oura_daily_sleep_contributor` | yes |
| Readiness score, contributors, temperature | `oura_readiness`, `oura_readiness_contributor` | yes |
| Activity, steps, calories, MET per minute, activity level per 5 minutes | `oura_activity`, `oura_activity_contributor` | daily totals |
| Stress and recovery time | `oura_stress` | yes |
| Resilience | `oura_resilience`, `oura_resilience_contributor` | yes |
| SpO2 and breathing disturbance index | `oura_spo2` | yes |
| Cardiovascular age | `oura_cardiovascular` | yes |
| VO2max | `oura_vo2_max` | yes |
| Recommended bedtime | `oura_sleep_time` | yes |
| Ring battery and charging | `oura_ring_battery` | yes |
| Ring model, design, color, size and firmware | | device info |

Every line has a `person` tag. InfluxDB keeps measurements, tags and fields as written. VictoriaMetrics stores each field as its own series named `<measurement>_<field>`, for example `oura_heart_rate_bpm`. The database's retention has to cover the history you backfill. Daily values (scores, totals) are placed at local midnight in the person's time zone.


## Getting started

### 1. Register an Oura application

The exporter signs in to Oura with OAuth, so it needs an application of its own:

1. Sign in at <https://cloud.ouraring.com/oauth/applications> with your Oura account and create a new application.
2. Add a redirect URI that points at the exporter's admin page: `http://localhost:8081/oauth/callback`. It must match `oura.redirect_uri` in the configuration exactly. Keep `localhost` even on a server, and reach the admin page through a tunnel; see [Running it on a server](#running-it-on-a-server).
3. If the form lists scopes, allow `daily`, `heartrate`, `spo2`, `stress`, `heart_health` and `ring_configuration`. The exporter asks for all of them.
4. Note the client id and the client secret.

One application serves everyone you configure. Each person later signs in with their own Oura account.

### 2. Create a token encryption key

The exporter keeps each person's Oura tokens in `state_dir`, encrypted with AES-256-GCM. Generate the key once:

```sh
openssl rand -base64 32
```

Keep the key apart from `state_dir`, for example in a Kubernetes Secret or an environment variable. With a new or lost key, each person connects their account again; nothing else is lost.

### 3. Configure

Copy `configuration.example.yaml` to `configuration.yaml` and fill it in. The example lists every setting with a comment. The parts you have to set:

```yaml
persons:
  - id: juuso # used in labels, topics and file names: a-z, 0-9, - and _
    name: Juuso
    timezone: Europe/Helsinki

oura:
  client_id: your-oura-client-id
  client_secret: { env: OURA_CLIENT_SECRET }
  redirect_uri: http://localhost:8081/oauth/callback

state_dir: state # token files and poll progress; keep on persistent storage
token_encryption_key: { env: OURA_EXPORTER_TOKEN_KEY }

victoriametrics:
  url: http://victoriametrics:8428

influxdb: # InfluxDB 2 or 3, or 1.8 through its 2.x API
  url: http://influxdb:8086
  token: { env: INFLUXDB_TOKEN }
  org: homelab # InfluxDB 2 only
  bucket: oura # the database in InfluxDB 3

mqtt:
  url: mqtt://mosquitto:1883 # mqtts:// for TLS
  username: oura
  password: { file: /run/secrets/mqtt-password }
```

Leave out `victoriametrics`, `influxdb` or `mqtt` to skip that output. Secrets can be written inline, read from an environment variable (`{ env: NAME }`) or read from a file (`{ file: path }`). The exporter reads `configuration.yaml` from the working directory, or the file named by `CONFIGURATION_FILE_PATH`.

### 4. Run and connect accounts

```sh
export OURA_CLIENT_SECRET=... OURA_EXPORTER_TOKEN_KEY=...
cargo run --release
```

Open the admin page at <http://localhost:8081/> and click "Connect Oura account" for each person. Oura asks them to sign in and allow access, then sends them back to the admin page. The next poll, at most 5 minutes later, picks the account up.

By default the exporter polls every 5 minutes and fetches the last 48 hours each time, because rings can sync hours late. The first poll after a start fetches the last 7 days. Fetching the same window again only rewrites existing points.

### The admin page

The page shows one card per person:

- **Oura account.** Shows whether it is connected, when the access token expires, and which scopes the person did not allow. "Reconnect" signs in again, for example to allow a missing scope.
- **Polling.** Shows the last successful poll, the last poll's window, what it fetched and wrote, its error if it failed, and when the next poll runs.
- **Ring.** Shows the model, design, color, size, firmware and set-up date of the ring set up most recently. The exporter fetches this at start and once a day, and sends it to Home Assistant as the device's model, firmware and hardware version.
- **Backfill.** Shows the progress of a running backfill, and has a form to start one.

### Backfill

To load older history, pick a start date in the backfill form on the admin page. The exporter fetches in 30-day chunks, oldest first, and shows progress on the page. A backfill writes only to the databases, never to MQTT. Running it again is safe. If a chunk fails, start again from that chunk's date.

## Running it on a server

- **The admin page has no login.** Anyone who reaches it can connect an Oura account or start a backfill. Keep `admin.listen` on localhost, or in Kubernetes keep its port out of the Service and use `kubectl port-forward 8081`. Then the redirect URI can stay `http://localhost:8081/oauth/callback`.
- **Run exactly one instance per `state_dir`.** An Oura refresh token works only once. If two processes refresh the same token, the person is logged out and has to connect again. In Kubernetes use one replica with the `Recreate` strategy.
- **Put `state_dir` on persistent storage.** It holds the token files and where each person's last successful poll ended, so a restart fills in its downtime.
- **Keep `token_encryption_key` out of the volume.** The token files are encrypted, so a snapshot or backup of the volume holds no usable tokens without the key. Whoever can read both the key and the volume, such as someone with `kubectl exec` into the pod, can read the tokens.

### Docker

Images for linux/amd64 and linux/arm64 are published to `ghcr.io/lordthorzonus/oura-api-exporter`: `main` follows the main branch, and releases are tagged by version (`1.2.3`, `1.2`, `latest`).

The image runs as uid 65532 without a shell and reads its configuration from `/etc/oura-exporter/configuration.yaml`. Inside a container both servers have to listen on all interfaces, and `state_dir` should point at the `/state` volume:

```yaml
state_dir: /state
admin:
  listen: 0.0.0.0:8081
metrics:
  listen: 0.0.0.0:9464
```

```sh
docker run -d --name oura-exporter \
  -v ./configuration.yaml:/etc/oura-exporter/configuration.yaml:ro \
  -v oura-state:/state \
  -e OURA_CLIENT_SECRET -e OURA_EXPORTER_TOKEN_KEY \
  -p 127.0.0.1:8081:8081 -p 9464:9464 \
  ghcr.io/lordthorzonus/oura-api-exporter:main
```

Publishing the admin port on `127.0.0.1` keeps it off the network. A new Docker volume on `/state` is owned by the exporter's user. In Kubernetes, set `securityContext.fsGroup: 65532` so it can write to the persistent volume.

On SIGTERM the exporter waits for any token refresh in progress to save before it exits. A refresh is one HTTP request with a 60 second timeout, so a termination grace period of 60 seconds covers it.

### Monitoring

`/metrics` (Prometheus text format) and `/healthz` are served on a separate port, `metrics.listen`, default `127.0.0.1:9464`. Set it to `0.0.0.0:9464` in a container. All metrics are named `oura_exporter_*`. The useful ones to alert on:

| Metric | Meaning |
|---|---|
| `oura_exporter_last_success_timestamp_seconds{person}` | When the last scheduled poll succeeded: Oura was read and every database accepted the data. MQTT failures do not count. |
| `oura_exporter_account_connected{person}` | 0 when the person has no Oura account connected |
| `oura_exporter_token_expiry_timestamp_seconds{person}` | When the current access token expires |
| `oura_exporter_token_save_failures_total{person}` | A refreshed token could not be written to `state_dir`. It works until the next restart, which logs the person out; fix the volume before restarting. |
| `oura_exporter_missing_scope{person,endpoint}` | 1 when the person did not grant the scope an endpoint needs; they have to connect again |
| `oura_exporter_mqtt_connected` | 0 while the MQTT broker is unreachable |
| `oura_exporter_export_errors_total{exporter}` | Failed writes by exporter: `victoriametrics`, `influxdb` or `mqtt`. One failing does not stop the others. |

Log verbosity follows `RUST_LOG`, default `info`.

## Grafana dashboard

[`dev/grafana/provisioning/dashboards/oura.json`](dev/grafana/provisioning/dashboards/oura.json) is a ready-made dashboard for the data in VictoriaMetrics. Import it in Grafana (Dashboards → New → Import) or provision it from a file. It has:

- The latest scores, sleep, HRV, heart rate, steps, temperature, SpO2, stress, resilience and ring battery, each with a trend line.
- Daily scores, and readiness, sleep, activity and resilience contributors as one colored cell per day.
- Sleep stages per night, sleep stages of the last 14 nights side by side, bedtimes and wake-up times, efficiency, and night heart rate and HRV.
- Heart rate of the last 3 days, temperature deviation, breathing and cardiovascular age.
- Steps, energy, activity levels and MET of the last 24 hours, and stress against recovery.

Pick the data source, person and time zone at the top. The time zone sets how bedtimes are shown. The queries use MetricsQL, so the data source must be VictoriaMetrics, added as a Prometheus data source; plain Prometheus or InfluxDB will not work.

The JSON is generated by `dev/grafana/dashboard.py`. To change the dashboard, edit the script and regenerate the file:

```sh
python3 -I dev/grafana/dashboard.py dev/grafana/provisioning/dashboards/oura.json
```

## Development

The repository has a local stack with VictoriaMetrics, Grafana (with the [dashboard](#grafana-dashboard) provisioned) and Mosquitto. Home Assistant and InfluxDB 2 are optional, with `--profile homeassistant` and `--profile influxdb`:

```sh
docker compose -f dev/docker-compose.yml up -d
```

Tests need no network and no Docker:

```sh
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

## License

MIT
