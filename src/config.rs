use std::collections::BTreeSet;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::TimeDelta;
use serde::{Deserialize, Deserializer};
use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot open configuration file '{path}'")]
    Open {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid configuration in '{path}'")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_yaml_ng::Error,
    },
}

/// A secret value: written inline, or read from an environment variable or a file when the
/// configuration loads.
///
/// ```yaml
/// client_secret: inline-value
/// client_secret: { env: OURA_CLIENT_SECRET }
/// client_secret: { file: /run/secrets/oura-client-secret }
/// ```
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "SecretSource")]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// Keeps secrets out of logs that print the configuration.
impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SecretSource {
    Inline(String),
    Env { env: String },
    File { file: PathBuf },
}

#[derive(Debug, Error)]
enum SecretError {
    #[error("environment variable {0} is not set or not valid UTF-8")]
    Env(String),

    #[error("cannot read secret file '{path}': {source}")]
    File {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("secret from {0} is empty")]
    Empty(String),
}

impl SecretSource {
    fn resolve(self, env: impl Fn(&str) -> Option<String>) -> Result<Secret, SecretError> {
        let (value, origin) = match self {
            SecretSource::Inline(value) => (value, "the configuration".to_owned()),
            SecretSource::Env { env: name } => {
                let value = env(&name).ok_or_else(|| SecretError::Env(name.clone()))?;
                (value, format!("environment variable {name}"))
            }
            SecretSource::File { file } => {
                let value = std::fs::read_to_string(&file).map_err(|source| SecretError::File {
                    path: file.clone(),
                    source,
                })?;
                // Files written with `echo` end in a newline that is not part of the secret.
                let value = value.trim_end_matches(['\n', '\r']).to_owned();
                (value, format!("file '{}'", file.display()))
            }
        };
        if value.is_empty() {
            return Err(SecretError::Empty(origin));
        }
        Ok(Secret(value))
    }
}

impl TryFrom<SecretSource> for Secret {
    type Error = SecretError;

    fn try_from(source: SecretSource) -> Result<Secret, SecretError> {
        source.resolve(|name| std::env::var(name).ok())
    }
}

/// Encrypts the token files. 32 random bytes, base64 encoded, given as a [`Secret`]:
/// `openssl rand -base64 32`.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Secret")]
pub struct TokenEncryptionKey([u8; 32]);

impl TokenEncryptionKey {
    pub fn new(bytes: [u8; 32]) -> TokenEncryptionKey {
        TokenEncryptionKey(bytes)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for TokenEncryptionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenEncryptionKey(..)")
    }
}

#[derive(Debug, Error)]
#[error(
    "token_encryption_key must be 32 random bytes in base64; generate one with `openssl rand -base64 32`"
)]
pub struct InvalidTokenEncryptionKey;

impl TryFrom<Secret> for TokenEncryptionKey {
    type Error = InvalidTokenEncryptionKey;

    fn try_from(secret: Secret) -> Result<TokenEncryptionKey, InvalidTokenEncryptionKey> {
        let bytes = STANDARD
            .decode(secret.expose().trim())
            .map_err(|_| InvalidTokenEncryptionKey)?;
        <[u8; 32]>::try_from(bytes)
            .map(TokenEncryptionKey)
            .map_err(|_| InvalidTokenEncryptionKey)
    }
}

#[derive(Debug, Error)]
#[error("invalid person id '{0}': use lowercase letters, digits, '-' and '_'")]
pub struct InvalidPersonId(String);

/// Identifies a person in URLs, file names, metric labels and MQTT topics, so it is
/// limited to characters that need no escaping in any of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct PersonId(String);

impl PersonId {
    pub fn parse(value: &str) -> Result<PersonId, InvalidPersonId> {
        let valid = !value.is_empty()
            && value
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if valid {
            Ok(PersonId(value.to_owned()))
        } else {
            Err(InvalidPersonId(value.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PersonId {
    type Error = InvalidPersonId;

    fn try_from(value: String) -> Result<PersonId, InvalidPersonId> {
        PersonId::parse(&value)
    }
}

impl fmt::Display for PersonId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Person {
    pub id: PersonId,
    /// Shown in Home Assistant and on the admin page.
    pub name: String,
    /// IANA name such as `Europe/Helsinki`. Oura's daily documents carry only a date, so
    /// exporters place daily values at local midnight in this zone.
    pub timezone: chrono_tz::Tz,
}

#[derive(Debug, Error, PartialEq)]
pub enum PersonsError {
    #[error("no persons configured")]
    Empty,

    #[error("person id '{0}' is used more than once")]
    DuplicateId(PersonId),
}

/// At least one person, each with a unique id.
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "Vec<Person>")]
pub struct Persons(Vec<Person>);

impl TryFrom<Vec<Person>> for Persons {
    type Error = PersonsError;

    fn try_from(persons: Vec<Person>) -> Result<Persons, PersonsError> {
        if persons.is_empty() {
            return Err(PersonsError::Empty);
        }
        let mut seen = BTreeSet::new();
        for person in &persons {
            if !seen.insert(&person.id) {
                return Err(PersonsError::DuplicateId(person.id.clone()));
            }
        }
        Ok(Persons(persons))
    }
}

impl Persons {
    pub fn iter(&self) -> std::slice::Iter<'_, Person> {
        self.0.iter()
    }

    pub fn to_vec(&self) -> Vec<Person> {
        self.0.clone()
    }
}

impl<'a> IntoIterator for &'a Persons {
    type Item = &'a Person;
    type IntoIter = std::slice::Iter<'a, Person>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OuraConfig {
    pub client_id: String,
    pub client_secret: Secret,
    /// Must match a redirect URI registered for the Oura application exactly.
    pub redirect_uri: Url,
    #[serde(default = "default_api_url")]
    pub api_url: Url,
    #[serde(default = "default_authorize_url")]
    pub authorize_url: Url,
    #[serde(default = "default_token_url")]
    pub token_url: Url,
    pub proxy: Option<Url>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdminConfig {
    #[serde(default = "default_admin_listen")]
    pub listen: SocketAddr,
}

impl Default for AdminConfig {
    fn default() -> AdminConfig {
        AdminConfig {
            listen: default_admin_listen(),
        }
    }
}

/// Serves `/metrics` and `/healthz`, apart from the admin page so that one can stay private.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsConfig {
    #[serde(default = "default_metrics_listen")]
    pub listen: SocketAddr,
}

impl Default for MetricsConfig {
    fn default() -> MetricsConfig {
        MetricsConfig {
            listen: default_metrics_listen(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VictoriaMetricsConfig {
    pub url: Url,
}

/// InfluxDB 2 or 3, or 1.8 with its compatibility API, through `/api/v2/write`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InfluxDbConfig {
    pub url: Url,
    /// Leave out only when the server runs without authentication.
    pub token: Option<Secret>,
    /// InfluxDB 2 only.
    pub org: Option<String>,
    /// The database in InfluxDB 3, `database/retention-policy` in 1.8.
    pub bucket: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqttConfig {
    /// `mqtt://host:1883`, or `mqtts://host:8883` for TLS.
    pub url: Url,
    pub username: Option<String>,
    pub password: Option<Secret>,
    #[serde(default = "default_mqtt_client_id")]
    pub client_id: String,
    /// PEM CA certificate for a broker with a private CA. Without it, TLS uses the
    /// system's root certificates.
    pub ca_file: Option<PathBuf>,
    /// Must match the discovery prefix configured in Home Assistant.
    #[serde(default = "default_discovery_prefix")]
    pub discovery_prefix: String,
    #[serde(default = "default_base_topic")]
    pub base_topic: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub persons: Persons,
    pub oura: OuraConfig,
    /// Holds the OAuth token files. Keep it on persistent storage.
    #[serde(default = "default_state_dir")]
    pub state_dir: PathBuf,
    /// Encrypts the token files in `state_dir`. Keep it apart from them, such as in a
    /// Kubernetes Secret, so a copy of the volume holds no usable tokens.
    pub token_encryption_key: TokenEncryptionKey,
    #[serde(default)]
    pub admin: AdminConfig,
    #[serde(default)]
    pub metrics: MetricsConfig,
    #[serde(with = "humantime_serde", default = "default_poll_interval")]
    pub poll_interval: Duration,
    /// How late data can arrive, such as from a ring that syncs hours late. Each poll
    /// fetches from this long before the end of the last successful one.
    #[serde(deserialize_with = "time_delta", default = "default_lookback")]
    pub lookback: TimeDelta,
    /// How far back the first poll fetches when no earlier poll is saved in `state_dir`.
    #[serde(deserialize_with = "time_delta", default = "default_startup_lookback")]
    pub startup_lookback: TimeDelta,
    pub victoriametrics: Option<VictoriaMetricsConfig>,
    pub influxdb: Option<InfluxDbConfig>,
    /// Publishes current values to Home Assistant.
    pub mqtt: Option<MqttConfig>,
    /// Logs every exported item. For looking at real data without a database.
    #[serde(default)]
    pub debug_log: bool,
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let file = std::fs::File::open(path).map_err(|source| ConfigError::Open {
            path: path.to_owned(),
            source,
        })?;
        let config: Config =
            serde_yaml_ng::from_reader(file).map_err(|source| ConfigError::Parse {
                path: path.to_owned(),
                source,
            })?;
        Ok(config)
    }
}

fn time_delta<'de, D: Deserializer<'de>>(deserializer: D) -> Result<TimeDelta, D::Error> {
    let duration: Duration = humantime_serde::deserialize(deserializer)?;
    TimeDelta::from_std(duration).map_err(serde::de::Error::custom)
}

#[expect(
    clippy::expect_used,
    reason = "only called with the URL literals below"
)]
fn parse_default_url(url: &str) -> Url {
    Url::parse(url).expect("default URLs are valid")
}

fn default_api_url() -> Url {
    parse_default_url("https://api.ouraring.com/")
}

fn default_authorize_url() -> Url {
    parse_default_url("https://cloud.ouraring.com/oauth/authorize")
}

fn default_token_url() -> Url {
    parse_default_url("https://api.ouraring.com/oauth/token")
}

fn default_mqtt_client_id() -> String {
    env!("CARGO_PKG_NAME").to_owned()
}

fn default_discovery_prefix() -> String {
    "homeassistant".to_owned()
}

fn default_base_topic() -> String {
    "oura".to_owned()
}

fn default_admin_listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8081))
}

fn default_metrics_listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 9464))
}

fn default_state_dir() -> PathBuf {
    PathBuf::from("state")
}

fn default_poll_interval() -> Duration {
    Duration::from_secs(300)
}

fn default_lookback() -> TimeDelta {
    TimeDelta::hours(48)
}

fn default_startup_lookback() -> TimeDelta {
    TimeDelta::days(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn person_id_rejects_characters_that_need_escaping() {
        assert!(PersonId::parse("alice_2").is_ok());
        assert!(PersonId::parse("Alice").is_err());
        assert!(PersonId::parse("john doe").is_err());
        assert!(PersonId::parse("").is_err());
    }

    #[test]
    fn minimal_config_uses_defaults() {
        let yaml = r#"
persons:
  - id: alice
    name: Alice
    timezone: Europe/Helsinki
oura:
  client_id: id
  client_secret: secret
  redirect_uri: http://localhost:8081/oauth/callback
token_encryption_key: AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=
startup_lookback: 14d
"#;

        let config: Config = serde_yaml_ng::from_str(yaml).unwrap();

        assert_eq!(config.poll_interval, Duration::from_secs(300));
        assert_eq!(config.lookback, TimeDelta::hours(48));
        assert_eq!(config.startup_lookback, TimeDelta::days(14));
        assert_eq!(config.admin.listen, default_admin_listen());
        assert_eq!(config.metrics.listen, default_metrics_listen());
        assert!(config.victoriametrics.is_none());
        assert!(config.influxdb.is_none());
        assert!(config.mqtt.is_none());
    }

    fn source(yaml: &str) -> SecretSource {
        serde_yaml_ng::from_str(yaml).unwrap()
    }

    #[test]
    fn secret_inline_and_from_env() {
        let env = |name: &str| (name == "OURA_SECRET").then(|| "from-env".to_owned());

        assert_eq!(source("inline").resolve(env).unwrap().expose(), "inline");
        assert_eq!(
            source("{ env: OURA_SECRET }")
                .resolve(env)
                .unwrap()
                .expose(),
            "from-env"
        );
        assert!(matches!(
            source("{ env: MISSING }").resolve(env),
            Err(SecretError::Env(name)) if name == "MISSING"
        ));
    }

    #[test]
    fn secret_from_file_drops_the_trailing_newline() {
        let path = std::env::temp_dir().join(format!("oura-secret-{}", std::process::id()));
        std::fs::write(&path, "from-file\n").unwrap();

        let secret = source(&format!("{{ file: {} }}", path.display())).resolve(|_| None);

        std::fs::remove_file(&path).unwrap();
        assert_eq!(secret.unwrap().expose(), "from-file");
    }

    #[test]
    fn secret_rejects_empty_values_and_unknown_keys() {
        assert!(matches!(
            source("''").resolve(|_| None),
            Err(SecretError::Empty(_))
        ));
        assert!(serde_yaml_ng::from_str::<SecretSource>("{ vault: x }").is_err());
    }

    #[test]
    fn token_encryption_key_is_32_bytes_of_base64() {
        let key = |value: &str| TokenEncryptionKey::try_from(Secret(value.to_owned()));

        let expected: [u8; 32] = std::array::from_fn(|index| u8::try_from(index).unwrap());
        assert_eq!(
            key("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap(),
            TokenEncryptionKey(expected)
        );
        // 16 bytes, a passphrase, and the right length but not base64.
        assert!(key("AAECAwQFBgcICQoLDA0ODw==").is_err());
        assert!(key("correct horse battery staple").is_err());
        assert!(key("!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!=").is_err());
        assert_eq!(
            format!("{:?}", TokenEncryptionKey(expected)),
            "TokenEncryptionKey(..)"
        );
    }

    #[test]
    fn secret_debug_hides_the_value() {
        assert_eq!(format!("{:?}", Secret("hunter2".to_owned())), "Secret(..)");
    }

    #[test]
    fn mqtt_defaults() {
        let mqtt: MqttConfig = serde_yaml_ng::from_str("url: mqtt://localhost:1883").unwrap();

        assert_eq!(mqtt.discovery_prefix, "homeassistant");
        assert_eq!(mqtt.base_topic, "oura");
        assert_eq!(mqtt.client_id, "ouraring-api-exporter");
        assert!(mqtt.username.is_none());
    }

    #[test]
    fn persons_must_exist_and_have_unique_ids() {
        let person = Person {
            id: PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        };

        assert_eq!(
            Persons::try_from(vec![person.clone(), person]).unwrap_err(),
            PersonsError::DuplicateId(PersonId::parse("alice").unwrap())
        );
        assert_eq!(
            Persons::try_from(Vec::new()).unwrap_err(),
            PersonsError::Empty
        );
        assert!(serde_yaml_ng::from_str::<Persons>("[]").is_err());
    }
}
