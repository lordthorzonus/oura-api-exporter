//! Sending rendered lines to a database's `/api/v2/write`.

use std::fmt;
use std::io::Write;

use bytes::Bytes;
use flate2::Compression;
use flate2::write::GzEncoder;
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, CONTENT_ENCODING, HeaderValue};
use thiserror::Error;
use url::Url;

use super::line::{TimestampOutOfRange, ToLineProtocol, Written, render_text};
use crate::config::{InfluxDbConfig, Person, VictoriaMetricsConfig};
use crate::http::retry::send_with_retries;

/// A write target that cannot be set up from its configuration.
#[derive(Debug, Error)]
pub enum LineProtocolConfigError {
    #[error("invalid line protocol write URL")]
    Url(#[source] url::ParseError),

    #[error("InfluxDB token contains characters not allowed in an HTTP header")]
    InvalidToken,
}

/// The databases that accept line protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Database {
    VictoriaMetrics,
    InfluxDb,
}

impl Database {
    pub fn name(self) -> &'static str {
        match self {
            Database::VictoriaMetrics => "victoriametrics",
            Database::InfluxDb => "influxdb",
        }
    }
}

impl fmt::Display for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Sending to one database failed.
#[derive(Debug, Error)]
pub enum LineProtocolError {
    /// Nothing was sent, because the batch could not be rendered.
    #[error(transparent)]
    Render(TimestampOutOfRange),

    #[error("write request to {url} failed")]
    Request {
        url: Url,
        #[source]
        source: reqwest::Error,
    },

    #[error("line protocol write to {url} returned {status}: {body}")]
    Status {
        url: Url,
        status: StatusCode,
        body: String,
    },
}

/// A gzip-compressed request body. Rendered once and shared by every database; cloning it
/// only counts a reference.
#[derive(Debug, Clone)]
pub struct Body {
    lines: usize,
    unchanged: usize,
    gzip: Bytes,
    window: Written,
}

impl Body {
    /// Lines in the body.
    pub fn lines(&self) -> usize {
        self.lines
    }

    /// Lines left out because they were already written.
    pub fn unchanged(&self) -> usize {
        self.unchanged
    }

    /// Every line of the window, written now or before. Once every database accepted the
    /// body, this is what the next poll can skip; lines that left the window drop out.
    pub fn into_written(self) -> Written {
        self.window
    }
}

/// Renders every line not in `written` into one compressed body. Lines without fields are
/// left out.
pub fn render<T: ToLineProtocol + ?Sized>(
    person: &Person,
    value: &T,
    written: Option<&Written>,
) -> Result<Body, TimestampOutOfRange> {
    let text = render_text(person, value, written)?;
    Ok(Body {
        lines: text.lines,
        unchanged: text.unchanged,
        gzip: gzip(&text.text),
        window: text.window,
    })
}

#[expect(clippy::expect_used, reason = "compressing into memory does not fail")]
fn gzip(text: &str) -> Bytes {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(text.as_bytes())
        .expect("compressing into memory does not fail");
    Bytes::from(
        encoder
            .finish()
            .expect("compressing into memory does not fail"),
    )
}

#[derive(Debug, Clone)]
pub struct LineProtocolExporter {
    database: Database,
    http: reqwest::Client,
    write_url: Url,
    authorization: Option<HeaderValue>,
}

fn write_url(base_url: &Url) -> Result<Url, LineProtocolConfigError> {
    base_url
        .join("api/v2/write")
        .map_err(LineProtocolConfigError::Url)
}

impl LineProtocolExporter {
    pub fn victoriametrics(
        http: reqwest::Client,
        config: &VictoriaMetricsConfig,
    ) -> Result<LineProtocolExporter, LineProtocolConfigError> {
        Ok(LineProtocolExporter {
            database: Database::VictoriaMetrics,
            http,
            write_url: write_url(&config.url)?,
            authorization: None,
        })
    }

    /// InfluxDB 3 takes the database as `bucket` and ignores `org`.
    pub fn influxdb(
        http: reqwest::Client,
        config: &InfluxDbConfig,
    ) -> Result<LineProtocolExporter, LineProtocolConfigError> {
        let mut url = write_url(&config.url)?;
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("bucket", &config.bucket);
            if let Some(org) = &config.org {
                query.append_pair("org", org);
            }
            query.append_pair("precision", "ns");
        }
        let authorization = config
            .token
            .as_ref()
            .map(|token| {
                let mut value = HeaderValue::from_str(&format!("Token {}", token.expose()))
                    .map_err(|_| LineProtocolConfigError::InvalidToken)?;
                // Keeps the token out of debug output.
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        Ok(LineProtocolExporter {
            database: Database::InfluxDb,
            http,
            write_url: url,
            authorization,
        })
    }

    pub fn database(&self) -> Database {
        self.database
    }

    pub async fn write(&self, body: &Body) -> Result<(), LineProtocolError> {
        if body.lines == 0 {
            return Ok(());
        }

        let request_error = |source| LineProtocolError::Request {
            url: self.write_url.clone(),
            source,
        };
        // A body that failed to send is sent again whole; databases overwrite points with
        // the same timestamp.
        let response = send_with_retries(
            &self.write_url,
            |_: &reqwest::Error| true,
            || {
                let mut request = self
                    .http
                    .post(self.write_url.clone())
                    .header(CONTENT_ENCODING, "gzip")
                    .body(body.gzip.clone());
                if let Some(authorization) = &self.authorization {
                    request = request.header(AUTHORIZATION, authorization.clone());
                }
                request.send()
            },
        )
        .await
        .map_err(request_error)?;
        let status = response.status();

        if !status.is_success() {
            let body = response.text().await.map_err(request_error)?;
            return Err(LineProtocolError::Status {
                url: self.write_url.clone(),
                status,
                body,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;

    fn timestamp() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2024-06-01T10:00:00Z")
            .unwrap()
            .to_utc()
    }

    #[test]
    fn body_is_gzip_of_the_text() {
        use std::io::Read;

        let person = crate::config::Person {
            id: crate::config::PersonId::parse("alice").unwrap(),
            name: "Alice".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        };
        let battery = crate::domain::ring::RingBattery {
            timestamp: timestamp(),
            level: crate::domain::units::Percent::try_from(67.0).unwrap(),
            charging: None,
            in_charger: None,
        };

        let body = render(&person, std::slice::from_ref(&battery), None).unwrap();
        let mut text = String::new();
        flate2::read::GzDecoder::new(body.gzip.as_ref())
            .read_to_string(&mut text)
            .unwrap();

        assert_eq!(body.lines(), 1);
        assert_eq!(
            text,
            "oura_ring_battery,person=alice percent=67 1717236000000000000\n"
        );
    }
}
