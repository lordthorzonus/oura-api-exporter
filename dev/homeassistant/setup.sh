#!/bin/bash
# Onboards a fresh dev Home Assistant and adds the MQTT integration pointing at the dev
# Mosquitto. Writes the dev login and an API token next to this script (git-ignored).
# Usage: docker compose -f dev/docker-compose.yml --profile homeassistant up -d
#        dev/homeassistant/setup.sh
set -euo pipefail
HA=http://localhost:8123
DIR=$(dirname "$0")
PASSWORD=$(openssl rand -hex 12)

for _ in $(seq 1 60); do
  curl -sf "$HA/api/onboarding" >/dev/null && break
  sleep 2
done

CODE=$(curl -sf -X POST "$HA/api/onboarding/users" -H 'Content-Type: application/json' \
  -d "{\"client_id\":\"$HA/\",\"name\":\"Dev\",\"username\":\"dev\",\"password\":\"$PASSWORD\",\"language\":\"en\"}" | jq -r .auth_code)
TOKEN=$(curl -sf -X POST "$HA/auth/token" -d "grant_type=authorization_code&code=$CODE&client_id=$HA/" | jq -r .access_token)
AUTH="Authorization: Bearer $TOKEN"
umask 077
printf 'username: dev\npassword: %s\n' "$PASSWORD" > "$DIR/ha-login.txt"
printf '%s' "$TOKEN" > "$DIR/ha-token.txt"
echo "login saved to $DIR/ha-login.txt"
curl -sf -X POST "$HA/api/onboarding/core_config" -H "$AUTH" >/dev/null
curl -sf -X POST "$HA/api/onboarding/analytics" -H "$AUTH" >/dev/null
curl -sf -X POST "$HA/api/onboarding/integration" -H "$AUTH" -H 'Content-Type: application/json' \
  -d "{\"client_id\":\"$HA/\",\"redirect_uri\":\"$HA/?auth_callback=1\"}" >/dev/null

FLOW=$(curl -sf -X POST "$HA/api/config/config_entries/flow" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"handler":"mqtt"}')
echo "flow: $(echo "$FLOW" | jq -c '{type, step_id}')"
FLOW_ID=$(echo "$FLOW" | jq -r .flow_id)
RESULT=$(curl -s -X POST "$HA/api/config/config_entries/flow/$FLOW_ID" -H "$AUTH" -H 'Content-Type: application/json' \
  -d '{"broker":"mosquitto","port":1883,"protocol":"5","other_settings":{"set_client_cert":false,"set_ca_cert":"off"}}')
echo "mqtt: $RESULT"
