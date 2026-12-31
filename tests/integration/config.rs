use ouraring_api_exporter::config::Config;

use crate::common::temporary_dir;

const KEY_FROM_ENV: &str = "token_encryption_key: { env: OURA_EXPORTER_TOKEN_KEY }";

#[test]
fn example_configuration_loads() {
    let example =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("configuration.example.yaml");
    let yaml = std::fs::read_to_string(example).unwrap();
    // Tests cannot set environment variables safely, so the key is put in place directly.
    assert!(yaml.contains(KEY_FROM_ENV));
    let yaml = yaml.replace(
        KEY_FROM_ENV,
        "token_encryption_key: AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
    );
    let path = temporary_dir("example").join("configuration.yaml");
    std::fs::write(&path, yaml).unwrap();

    let config = Config::load(&path).unwrap();

    assert_eq!(config.persons.iter().count(), 1);
    assert!(config.victoriametrics.is_some());
    assert!(config.mqtt.is_some());
}
