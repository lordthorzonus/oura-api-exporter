//! Admin HTTP server: connects Oura accounts, starts backfills and shows their status.
//!
//! Anyone who can reach this server can connect their own Oura account under a configured
//! person, so it must only listen where you trust everyone, such as localhost or a
//! cluster-internal address reached with `kubectl port-forward`.

mod page;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use tokio::net::TcpListener;
use tracing::error;

use crate::config::{Person, PersonId};
use crate::error_chain;
use crate::oura::auth::{AuthError, OAuthClient, PersonAuth, Pkce, random_token};
use crate::poller::backfill::{BackfillError, Backfiller};
use crate::poller::status::PollStatuses;
use page::PersonView;

/// How long a user has to finish logging in at Oura.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);

struct PendingLogin {
    person: PersonId,
    pkce_verifier: String,
    started: Instant,
}

struct ConnectedPerson {
    person: Person,
    auth: Arc<PersonAuth>,
}

pub struct AdminState {
    persons: BTreeMap<PersonId, ConnectedPerson>,
    oauth: Arc<OAuthClient>,
    backfiller: Arc<Backfiller>,
    statuses: Arc<PollStatuses>,
    /// Keyed by the OAuth `state` parameter.
    pending: Mutex<HashMap<String, PendingLogin>>,
}

impl AdminState {
    /// Never held across an `.await`, so a plain mutex. Logins are inserted and removed
    /// whole, so a map left by a panicking thread is still consistent.
    fn pending(&self) -> MutexGuard<'_, HashMap<String, PendingLogin>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AdminState {
    pub fn new(
        persons: Vec<(Person, Arc<PersonAuth>)>,
        oauth: Arc<OAuthClient>,
        backfiller: Arc<Backfiller>,
        statuses: Arc<PollStatuses>,
    ) -> AdminState {
        AdminState {
            persons: persons
                .into_iter()
                .map(|(person, auth)| (person.id.clone(), ConnectedPerson { person, auth }))
                .collect(),
            oauth,
            backfiller,
            statuses,
            pending: Mutex::new(HashMap::new()),
        }
    }
}

pub fn router(state: Arc<AdminState>) -> Router {
    Router::new()
        .route("/", get(status_page))
        .route("/oauth/start", get(start_login))
        .route("/oauth/callback", get(finish_login))
        .route("/backfill", post(start_backfill))
        .with_state(state)
}

pub async fn serve(listener: TcpListener, state: Arc<AdminState>) -> std::io::Result<()> {
    axum::serve(listener, router(state)).await
}

enum AdminError {
    UnknownPerson(String),
    UnknownLogin,
    OuraDenied(String),
    Auth(AuthError),
    Backfill(BackfillError),
}

impl IntoResponse for AdminError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            AdminError::UnknownPerson(person) => (
                StatusCode::NOT_FOUND,
                format!("No person '{person}' in the configuration."),
            ),
            AdminError::UnknownLogin => (
                StatusCode::BAD_REQUEST,
                "This login is unknown or expired. Start again from the admin page.".to_owned(),
            ),
            AdminError::OuraDenied(reason) => (
                StatusCode::BAD_REQUEST,
                format!("Oura did not grant access: {reason}"),
            ),
            AdminError::Backfill(backfill_error) => {
                (StatusCode::BAD_REQUEST, backfill_error.to_string())
            }
            AdminError::Auth(auth_error) => {
                let message = error_chain(&auth_error);
                error!(error = %message, "Oura login failed");
                (StatusCode::BAD_GATEWAY, message)
            }
        };
        (status, Html(page::error_page(&message).into_string())).into_response()
    }
}

impl From<AuthError> for AdminError {
    fn from(error: AuthError) -> AdminError {
        AdminError::Auth(error)
    }
}

async fn status_page(State(state): State<Arc<AdminState>>) -> Html<String> {
    let mut views = Vec::new();
    for (id, connected) in &state.persons {
        views.push(PersonView {
            person: &connected.person,
            token: connected
                .auth
                .status()
                .await
                .map_err(|error| error_chain(&error)),
            status: state.statuses.get(id),
            backfill: state.backfiller.status(id),
        });
    }
    Html(page::status_page(&views, Utc::now()).into_string())
}

#[derive(Deserialize)]
struct BackfillParams {
    person: String,
    from: NaiveDate,
}

async fn start_backfill(
    State(state): State<Arc<AdminState>>,
    Form(params): Form<BackfillParams>,
) -> Result<Redirect, AdminError> {
    let person = PersonId::parse(&params.person)
        .map_err(|_| AdminError::UnknownPerson(params.person.clone()))?;
    state
        .backfiller
        .start(&person, params.from)
        .map_err(AdminError::Backfill)?;
    Ok(Redirect::to("/"))
}

#[derive(Deserialize)]
struct StartParams {
    person: String,
}

async fn start_login(
    State(state): State<Arc<AdminState>>,
    Query(params): Query<StartParams>,
) -> Result<Redirect, AdminError> {
    let person = PersonId::parse(&params.person)
        .ok()
        .filter(|person| state.persons.contains_key(person))
        .ok_or(AdminError::UnknownPerson(params.person))?;

    let pkce = Pkce::generate()?;
    let login_state = random_token()?;
    let authorize_url = state.oauth.authorize_url(&login_state, &pkce.challenge);

    let mut pending = state.pending();
    pending.retain(|_, login| login.started.elapsed() < LOGIN_TIMEOUT);
    pending.insert(
        login_state,
        PendingLogin {
            person,
            pkce_verifier: pkce.verifier,
            started: Instant::now(),
        },
    );

    Ok(Redirect::to(authorize_url.as_str()))
}

#[derive(Deserialize)]
struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

async fn finish_login(
    State(state): State<Arc<AdminState>>,
    Query(params): Query<CallbackParams>,
) -> Result<Redirect, AdminError> {
    let login = match &params.state {
        Some(login_state) => state.pending().remove(login_state),
        None => None,
    }
    .filter(|login| login.started.elapsed() < LOGIN_TIMEOUT)
    .ok_or(AdminError::UnknownLogin)?;

    let code = match (params.code, params.error) {
        (Some(code), None) => code,
        (_, Some(error)) => return Err(AdminError::OuraDenied(error)),
        (None, None) => return Err(AdminError::OuraDenied("no code in callback".to_owned())),
    };

    let connected = state
        .persons
        .get(&login.person)
        .ok_or_else(|| AdminError::UnknownPerson(login.person.to_string()))?;
    let token = state
        .oauth
        .exchange_code(&code, &login.pkce_verifier)
        .await?;
    connected.auth.connect(token).await?;

    Ok(Redirect::to("/"))
}
