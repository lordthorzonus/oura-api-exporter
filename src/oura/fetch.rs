//! Fetching every endpoint for one poll window, and the ring configuration.

use chrono::{DateTime, Utc};

use super::client::{OuraApiError, OuraClient};
use super::endpoint::{Collection, Endpoint, UnrangedCollection};
use super::model::OuraResponses;
use super::model::ring::RingConfigurationDocument;

impl OuraClient {
    /// Fetches every endpoint at once. An endpoint whose scope is missing is skipped; any
    /// other error fails the whole poll, and the next poll fetches the window again.
    pub async fn fetch_all(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<(OuraResponses, Vec<Endpoint>), OuraApiError> {
        let (
            heart_rates,
            sleeps,
            daily_sleeps,
            daily_readiness,
            daily_activities,
            daily_stress,
            daily_spo2,
            daily_resilience,
            cardiovascular_ages,
            vo2_maxes,
            sleep_times,
            ring_batteries,
        ) = tokio::join!(
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
            self.fetch(start, end),
        );

        // Each fetch's document type, and so its endpoint, follows from the field it fills.
        let mut missing = Vec::new();
        let responses = OuraResponses {
            heart_rates: self.granted(heart_rates, &mut missing)?,
            sleeps: self.granted(sleeps, &mut missing)?,
            daily_sleeps: self.granted(daily_sleeps, &mut missing)?,
            daily_readiness: self.granted(daily_readiness, &mut missing)?,
            daily_activities: self.granted(daily_activities, &mut missing)?,
            daily_stress: self.granted(daily_stress, &mut missing)?,
            daily_spo2: self.granted(daily_spo2, &mut missing)?,
            daily_resilience: self.granted(daily_resilience, &mut missing)?,
            cardiovascular_ages: self.granted(cardiovascular_ages, &mut missing)?,
            vo2_maxes: self.granted(vo2_maxes, &mut missing)?,
            sleep_times: self.granted(sleep_times, &mut missing)?,
            ring_batteries: self.granted(ring_batteries, &mut missing)?,
        };
        Ok((responses, missing))
    }

    /// Every ring the account has set up, or `None` when the person did not grant the
    /// `ring_configuration` scope.
    pub async fn ring_configurations(
        &self,
    ) -> Result<Option<Vec<RingConfigurationDocument>>, OuraApiError> {
        let endpoint = RingConfigurationDocument::ENDPOINT;
        match self.fetch_every().await {
            Ok(rings) => {
                self.metrics.scope(self.auth().person(), endpoint, true);
                Ok(Some(rings))
            }
            Err(OuraApiError::MissingScope { .. }) => {
                self.metrics.scope(self.auth().person(), endpoint, false);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Treats a missing scope as no data, and remembers the endpoint for the log and the
    /// `missing_scope` metric.
    fn granted<T: Collection>(
        &self,
        result: Result<Vec<T>, OuraApiError>,
        missing: &mut Vec<Endpoint>,
    ) -> Result<Vec<T>, OuraApiError> {
        let is_missing = matches!(result, Err(OuraApiError::MissingScope { .. }));
        self.metrics
            .scope(self.auth().person(), T::ENDPOINT, !is_missing);
        if is_missing {
            missing.push(T::ENDPOINT);
            return Ok(Vec::new());
        }
        result
    }
}
