//! Pages generated from the schemas in Oura's OpenAPI spec, `dev/oura/openapi.json`. Every
//! page the spec allows must decode, and converting it must keep or report each document,
//! never panic or drop one silently.
//!
//! `polls_render_to_valid_lines_and_mqtt_messages` then carries a whole generated poll
//! through both exporters' rendering.
//!
//! Values are arbitrary within their JSON type: any integer, any finite number, strings of
//! any characters or sleep and activity codes, missing optional fields, nulls, and enum
//! values Oura does not send yet.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate};
use ouraring_api_exporter::config::{Person, PersonId};

use ouraring_api_exporter::domain::OuraBatch;
use ouraring_api_exporter::domain::ring::Ring;
use ouraring_api_exporter::domain::sleep::SleepType;
use ouraring_api_exporter::exporters::line_protocol::render_lines;
use ouraring_api_exporter::exporters::mqtt::{MqttMessage, Topics, discovery, states};
use ouraring_api_exporter::oura::model::activity::DailyActivityDocument;
use ouraring_api_exporter::oura::model::bedtime::SleepTimeDocument;
use ouraring_api_exporter::oura::model::heart::{
    CardiovascularAgeDocument, HeartRateRow, Vo2MaxDocument,
};
use ouraring_api_exporter::oura::model::readiness::DailyReadinessDocument;
use ouraring_api_exporter::oura::model::ring::{RingBatteryRow, RingConfigurationDocument};
use ouraring_api_exporter::oura::model::sleep::{DailySleepDocument, SleepDocument};
use ouraring_api_exporter::oura::model::spo2::DailySpo2Document;
use ouraring_api_exporter::oura::model::stress::{DailyResilienceDocument, DailyStressDocument};
use ouraring_api_exporter::oura::model::{OuraResponses, Page};
use proptest::prelude::*;
use proptest::strategy::{BoxedStrategy, Union};
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

static SCHEMAS: LazyLock<Map<String, Value>> = LazyLock::new(|| {
    let spec: Value = serde_json::from_str(include_str!("../../dev/oura/openapi.json")).unwrap();
    spec["components"]["schemas"].as_object().unwrap().clone()
});

/// A value the schema allows.
fn value(schema: &'static Value) -> BoxedStrategy<Value> {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let name = reference.trim_start_matches("#/components/schemas/");
        // The spec types dates and timestamps as plain strings.
        return match name {
            "ISODate" => date(),
            "LocalizedDateTime" => timestamp(offset()),
            "UtcDateTime" => timestamp(Just("Z".to_owned()).boxed()),
            _ => value(&SCHEMAS[name]),
        };
    }
    if let Some(variants) = schema.get("anyOf").and_then(Value::as_array) {
        return Union::new(variants.iter().map(value)).boxed();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        return prop_oneof![
            4 => proptest::sample::select(values.clone()),
            1 => "[a-z_]{1,12}".prop_map(Value::from),
        ]
        .boxed();
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("object") => object(schema),
        Some("array") => proptest::collection::vec(value(&schema["items"]), 0..6)
            .prop_map(Value::Array)
            .boxed(),
        Some("string") if schema.get("format").and_then(Value::as_str) == Some("date") => date(),
        Some("string") => prop_oneof![
            // Sleep phase and activity class codes.
            "[0-5]{0,30}",
            "[a-z0-9_.]{0,12}",
            any::<String>(),
        ]
        .prop_map(Value::from)
        .boxed(),
        // Mostly values that fit a score, a percentage or a short duration, so most documents
        // convert; now and then one that cannot.
        Some("integer") => prop_oneof![
            30 => 0..=100i64,
            2 => 0..200_000i64,
            1 => -100..0i64,
            1 => any::<i64>(),
        ]
        .prop_map(Value::from)
        .boxed(),
        Some("number") => prop_oneof![
            30 => 0.0..=100.0f64,
            2 => -5.0..5.0f64,
            1 => 0.0..200_000.0f64,
            1 => any::<f64>().prop_filter("JSON has no NaN or infinity", |n| n.is_finite()),
        ]
        .prop_map(|number| json!(number))
        .boxed(),
        Some("boolean") => any::<bool>().prop_map(Value::from).boxed(),
        Some("null") => Just(Value::Null).boxed(),
        other => panic!("the generator does not handle schema type {other:?}: {schema}"),
    }
}

/// Required properties always, optional ones sometimes.
fn object(schema: &'static Value) -> BoxedStrategy<Value> {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let fields: Vec<BoxedStrategy<Option<(String, Value)>>> = schema["properties"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, property)| {
            let name = name.clone();
            if required.contains(&name.as_str()) {
                value(property)
                    .prop_map(move |value| Some((name.clone(), value)))
                    .boxed()
            } else {
                proptest::option::of(value(property))
                    .prop_map(move |value| value.map(|value| (name.clone(), value)))
                    .boxed()
            }
        })
        .collect();
    fields
        .prop_map(|fields| Value::Object(fields.into_iter().flatten().collect()))
        .boxed()
}

/// Mostly recent dates, and now and then any year the format allows, past what databases
/// store.
fn date() -> BoxedStrategy<Value> {
    let year = prop_oneof![30 => 1970..2100i32, 1 => 0..=9999i32];
    (year, 1..=12u32, 1..=28u32)
        .prop_map(|(year, month, day)| Value::from(format!("{year:04}-{month:02}-{day:02}")))
        .boxed()
}

fn offset() -> BoxedStrategy<String> {
    (-12..=14i32, prop::sample::select(vec![0, 30, 45]))
        .prop_map(|(hours, minutes)| {
            let sign = if hours < 0 { '-' } else { '+' };
            format!("{sign}{:02}:{minutes:02}", hours.abs())
        })
        .boxed()
}

fn timestamp(offset: BoxedStrategy<String>) -> BoxedStrategy<Value> {
    (date(), 0..24u32, 0..60u32, 0..60u32, offset)
        .prop_map(|(date, hour, minute, second, offset)| {
            let date = date.as_str().unwrap().to_owned();
            Value::from(format!("{date}T{hour:02}:{minute:02}:{second:02}{offset}"))
        })
        .boxed()
}

/// Runs `property` on the documents of generated pages of `schema`, after checking that each
/// page decodes.
fn check<T: DeserializeOwned>(
    schema: &'static str,
    property: impl Fn(Vec<T>) -> Result<(), TestCaseError>,
) {
    let pages = proptest::collection::vec(value(&SCHEMAS[schema]), 0..4);
    let mut runner = TestRunner::new(Config {
        failure_persistence: None,
        ..Config::default()
    });
    let result = runner.run(&pages, |documents| property(decode(schema, documents)?));
    if let Err(error) = result {
        panic!("{schema}: {error}");
    }
}

fn decode<T: DeserializeOwned>(
    schema: &str,
    documents: Vec<Value>,
) -> Result<Vec<T>, TestCaseError> {
    let page = json!({ "data": documents, "next_token": null });
    let decoded: Page<T> = serde_json::from_value(page.clone()).map_err(|error| {
        TestCaseError::fail(format!("{schema} page does not decode: {error}\n{page:#}"))
    })?;
    Ok(decoded.data)
}

/// Each document becomes one value of the batch or one convert error.
fn kept_or_reported<T>(
    documents: Vec<T>,
    put: fn(&mut OuraResponses, Vec<T>),
    kept: fn(&OuraBatch) -> usize,
) -> Result<(), TestCaseError> {
    let total = documents.len();
    let mut responses = OuraResponses::default();
    put(&mut responses, documents);
    let (batch, errors) = OuraBatch::from_oura(&responses);
    prop_assert_eq!(kept(&batch) + errors.len(), total, "errors: {:?}", errors);
    Ok(())
}

#[test]
fn heart_rate_rows() {
    check::<HeartRateRow>("PublicHeartRateRow", |rows| {
        kept_or_reported(rows, |r, d| r.heart_rates = d, |b| b.heart_rates.len())
    });
}

#[test]
fn ring_battery_rows() {
    check::<RingBatteryRow>("PublicRingBatteryLevelRow", |rows| {
        kept_or_reported(
            rows,
            |r, d| r.ring_batteries = d,
            |b| b.ring_batteries.len(),
        )
    });
}

#[test]
fn sleep_documents() {
    check::<SleepDocument>("PublicModifiedSleepModel", |documents| {
        // Periods the user deleted or rejected are left out on purpose.
        let removed = documents
            .iter()
            .filter(|document| {
                document
                    .sleep_type
                    .as_deref()
                    .is_some_and(|kind| SleepType::from(kind).is_removed())
            })
            .count();
        let total = documents.len();
        let responses = OuraResponses {
            sleeps: documents,
            ..OuraResponses::default()
        };
        let (batch, errors) = OuraBatch::from_oura(&responses);
        prop_assert_eq!(batch.sleeps.len() + errors.len() + removed, total);
        Ok(())
    });
}

#[test]
fn daily_sleep_documents() {
    check::<DailySleepDocument>("PublicDailySleep", |documents| {
        kept_or_reported(
            documents,
            |r, d| r.daily_sleeps = d,
            |b| b.daily_sleeps.len(),
        )
    });
}

#[test]
fn daily_readiness_documents() {
    check::<DailyReadinessDocument>("PublicDailyReadiness", |documents| {
        kept_or_reported(
            documents,
            |r, d| r.daily_readiness = d,
            |b| b.readiness.len(),
        )
    });
}

#[test]
fn daily_activity_documents() {
    check::<DailyActivityDocument>("PublicDailyActivity", |documents| {
        kept_or_reported(
            documents,
            |r, d| r.daily_activities = d,
            |b| b.activities.len(),
        )
    });
}

#[test]
fn daily_stress_documents() {
    check::<DailyStressDocument>("PublicDailyStress", |documents| {
        kept_or_reported(documents, |r, d| r.daily_stress = d, |b| b.stress.len())
    });
}

#[test]
fn daily_spo2_documents() {
    check::<DailySpo2Document>("PublicDailySpO2", |documents| {
        kept_or_reported(documents, |r, d| r.daily_spo2 = d, |b| b.spo2.len())
    });
}

#[test]
fn daily_resilience_documents() {
    check::<DailyResilienceDocument>("DailyResilienceModel", |documents| {
        kept_or_reported(
            documents,
            |r, d| r.daily_resilience = d,
            |b| b.resilience.len(),
        )
    });
}

#[test]
fn cardiovascular_age_documents() {
    check::<CardiovascularAgeDocument>("PublicDailyCardiovascularAge", |documents| {
        kept_or_reported(
            documents,
            |r, d| r.cardiovascular_ages = d,
            |b| b.cardiovascular_ages.len(),
        )
    });
}

#[test]
fn vo2_max_documents() {
    check::<Vo2MaxDocument>("PublicVO2Max", |documents| {
        kept_or_reported(documents, |r, d| r.vo2_maxes = d, |b| b.vo2_maxes.len())
    });
}

#[test]
fn sleep_time_documents() {
    check::<SleepTimeDocument>("PublicSleepTime", |documents| {
        kept_or_reported(documents, |r, d| r.sleep_times = d, |b| b.sleep_times.len())
    });
}

#[test]
fn ring_configuration_documents() {
    check::<RingConfigurationDocument>("PublicRingConfiguration", |documents| {
        prop_assert_eq!(Ring::current(&documents).is_some(), !documents.is_empty());
        Ok(())
    });
}

/// The schemas of one poll's pages. Ring configurations have their own endpoint and only
/// reach discovery.
const POLL: [&str; 13] = [
    "PublicHeartRateRow",
    "PublicModifiedSleepModel",
    "PublicDailySleep",
    "PublicDailyReadiness",
    "PublicDailyActivity",
    "PublicDailyStress",
    "PublicDailySpO2",
    "DailyResilienceModel",
    "PublicDailyCardiovascularAge",
    "PublicVO2Max",
    "PublicSleepTime",
    "PublicRingBatteryLevelRow",
    "PublicRingConfiguration",
];

#[test]
fn polls_render_to_valid_lines_and_mqtt_messages() {
    let pages: Vec<BoxedStrategy<(&str, Vec<Value>)>> = POLL
        .into_iter()
        .map(|schema| {
            proptest::collection::vec(value(&SCHEMAS[schema]), 0..4)
                .prop_map(move |documents| (schema, documents))
                .boxed()
        })
        .collect();
    let timezone = proptest::sample::select(chrono_tz::TZ_VARIANTS.to_vec());
    let mut runner = TestRunner::new(Config {
        failure_persistence: None,
        ..Config::default()
    });

    let result = runner.run(&(pages, timezone), |(pages, timezone)| {
        let mut pages: HashMap<&str, Vec<Value>> = pages.into_iter().collect();
        let mut page = |schema: &str| pages.remove(schema).unwrap_or_default();
        let responses = OuraResponses {
            heart_rates: decode("PublicHeartRateRow", page("PublicHeartRateRow"))?,
            sleeps: decode("PublicModifiedSleepModel", page("PublicModifiedSleepModel"))?,
            daily_sleeps: decode("PublicDailySleep", page("PublicDailySleep"))?,
            daily_readiness: decode("PublicDailyReadiness", page("PublicDailyReadiness"))?,
            daily_activities: decode("PublicDailyActivity", page("PublicDailyActivity"))?,
            daily_stress: decode("PublicDailyStress", page("PublicDailyStress"))?,
            daily_spo2: decode("PublicDailySpO2", page("PublicDailySpO2"))?,
            daily_resilience: decode("DailyResilienceModel", page("DailyResilienceModel"))?,
            cardiovascular_ages: decode(
                "PublicDailyCardiovascularAge",
                page("PublicDailyCardiovascularAge"),
            )?,
            vo2_maxes: decode("PublicVO2Max", page("PublicVO2Max"))?,
            sleep_times: decode("PublicSleepTime", page("PublicSleepTime"))?,
            ring_batteries: decode(
                "PublicRingBatteryLevelRow",
                page("PublicRingBatteryLevelRow"),
            )?,
        };
        let rings: Vec<RingConfigurationDocument> =
            decode("PublicRingConfiguration", page("PublicRingConfiguration"))?;
        let person = Person {
            id: PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone,
        };
        let (batch, _) = OuraBatch::from_oura(&responses);

        let lines = render_lines(&person, &batch)
            .map_err(|error| TestCaseError::fail(format!("rendering failed: {error}")))?;
        check_lines(&lines)?;

        let topics = Topics::new("homeassistant", "oura");
        let discovery = discovery(&person, Ring::current(&rings).as_ref(), &topics);
        check_states(&discovery, &states(&person, &topics, &batch))
    });
    if let Err(error) = result {
        panic!("{error}");
    }
}

/// Every line has a measurement, the person tag, fields with finite numbers and a
/// timestamp. Tag values here are the person id and fixed names, so nothing is escaped.
fn check_lines(text: &str) -> Result<(), TestCaseError> {
    prop_assert!(text.is_empty() || text.ends_with('\n'));
    for line in text.lines() {
        prop_assert!(!line.contains('\\'), "an escape in {}", line);
        let sections: Vec<&str> = line.split(' ').collect();
        let [series, fields, timestamp] = sections.as_slice() else {
            return Err(TestCaseError::fail(format!("not three sections: {line}")));
        };
        let mut series = series.split(',');
        prop_assert!(
            series
                .next()
                .is_some_and(|measurement| measurement.starts_with("oura_"))
        );
        let tags: Vec<(&str, &str)> = series.filter_map(|tag| tag.split_once('=')).collect();
        prop_assert!(
            tags.contains(&("person", "alice")),
            "no person tag: {}",
            line
        );
        prop_assert!(
            tags.iter()
                .all(|(key, value)| !key.is_empty() && !value.is_empty())
        );
        for field in fields.split(',') {
            let (key, value) = field.split_once('=').unwrap_or_default();
            let number = match value.strip_suffix('i') {
                Some(integer) => integer.parse::<i64>().is_ok(),
                None => value.parse::<f64>().is_ok_and(f64::is_finite),
            };
            prop_assert!(
                !key.is_empty() && number,
                "bad field {:?} in {}",
                field,
                line
            );
        }
        prop_assert!(
            timestamp.parse::<i64>().is_ok(),
            "bad timestamp in {}",
            line
        );
    }
    Ok(())
}

/// Each state message holds exactly the keys its discovered entities read, plus when the
/// value was observed, and each value is one Home Assistant accepts for its entity.
fn check_states(discovery: &MqttMessage, states: &[MqttMessage]) -> Result<(), TestCaseError> {
    let discovery: Value = serde_json::from_str(&discovery.payload).unwrap();
    let components = discovery["components"].as_object().unwrap();
    let mut topics = BTreeSet::new();
    for message in states {
        prop_assert!(message.retain);
        prop_assert!(
            topics.insert(&message.topic),
            "two states for {}",
            message.topic
        );
        let state: Map<String, Value> = serde_json::from_str(&message.payload).unwrap();
        let entities: Vec<(&String, &Value)> = components
            .iter()
            .filter(|(_, component)| component["state_topic"] == message.topic.as_str())
            .collect();
        prop_assert!(!entities.is_empty(), "no entity reads {}", message.topic);

        let observed: Vec<&String> = state
            .keys()
            .filter(|key| !components.contains_key(key.as_str()))
            .collect();
        match observed.as_slice() {
            [key] if key.as_str() == "day" => {
                prop_assert!(
                    state[*key]
                        .as_str()
                        .is_some_and(|day| day.parse::<NaiveDate>().is_ok())
                );
            }
            [key] if key.as_str() == "measured_at" => {
                prop_assert!(
                    state[*key]
                        .as_str()
                        .is_some_and(|at| DateTime::parse_from_rfc3339(at).is_ok())
                );
            }
            keys => prop_assert!(
                false,
                "{} has keys no entity reads: {:?}",
                message.topic,
                keys
            ),
        }

        for (id, component) in entities {
            prop_assert_eq!(
                &component["value_template"],
                &json!(format!("{{{{ value_json.{id} }}}}"))
            );
            let value = state.get(id.as_str());
            prop_assert!(value.is_some(), "{} has no {}", message.topic, id);
            check_value(id, component, value.unwrap_or(&Value::Null))?;
        }
    }
    Ok(())
}

fn check_value(id: &str, component: &Value, value: &Value) -> Result<(), TestCaseError> {
    let valid = match (
        component["platform"].as_str(),
        component["device_class"].as_str(),
    ) {
        _ if value.is_null() => true,
        (Some("binary_sensor"), _) => value == "ON" || value == "OFF",
        (_, Some("enum")) => component["options"]
            .as_array()
            .is_some_and(|options| options.contains(value)),
        (_, Some("timestamp")) => value
            .as_str()
            .is_some_and(|at| DateTime::parse_from_rfc3339(at).is_ok()),
        _ => value.is_number(),
    };
    prop_assert!(valid, "{} = {} does not fit {}", id, value, component);
    Ok(())
}
