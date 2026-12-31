//! The admin page's HTML. `maud` escapes every value it splices in, so names and error
//! messages cannot inject markup.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use maud::{DOCTYPE, Html, display, html};

use crate::config::Person;
use crate::domain::ring::Ring;
use crate::oura::auth::TokenStatus;
use crate::poller::backfill::BackfillStatus;
use crate::poller::status::{PersonStatus, PollOutcome, PollReport, RingStatus};

/// Everything the page shows about one person.
pub(super) struct PersonView<'a> {
    pub person: &'a Person,
    /// The error with its sources when the token cannot be read.
    pub token: Result<TokenStatus, String>,
    pub status: PersonStatus,
    pub backfill: Option<BackfillStatus>,
}

impl PersonView<'_> {
    fn is_connected(&self) -> bool {
        matches!(self.token, Ok(TokenStatus::Connected { .. }))
    }

    fn is_backfilling(&self) -> bool {
        matches!(self.backfill, Some(BackfillStatus::Running { .. }))
    }

    /// Endpoints the last poll skipped, and the ring configuration when it was refused.
    fn missing_scopes(&self) -> Vec<&'static str> {
        let mut missing: Vec<&'static str> = match self.status.last_poll.as_ref() {
            Some(PollReport {
                outcome: PollOutcome::Success(summary),
                ..
            }) => summary
                .missing_scopes
                .iter()
                .map(|endpoint| endpoint.name())
                .collect(),
            Some(_) | None => Vec::new(),
        };
        if self.status.ring == RingStatus::NotGranted {
            missing.push("ring_configuration");
        }
        missing
    }

    fn health(&self) -> (Health, &'static str) {
        let outcome = self.status.last_poll.as_ref().map(|report| &report.outcome);
        match (&self.token, outcome) {
            (Err(_), _) => (Health::Bad, "Token unreadable"),
            (Ok(TokenStatus::NotConnected), _) => (Health::Warning, "Not connected"),
            (Ok(TokenStatus::Connected { .. }), Some(PollOutcome::Failed(_))) => {
                (Health::Bad, "Polls failing")
            }
            (Ok(TokenStatus::Connected { .. }), Some(PollOutcome::Success(_)))
                if !self.missing_scopes().is_empty() =>
            {
                (Health::Warning, "Scopes missing")
            }
            (Ok(TokenStatus::Connected { .. }), Some(PollOutcome::Success(_))) => {
                (Health::Good, "Polling")
            }
            (Ok(TokenStatus::Connected { .. }), Some(PollOutcome::NotConnected) | None) => {
                (Health::Waiting, "Waiting for a poll")
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Health {
    Good,
    Warning,
    Bad,
    Waiting,
}

impl Health {
    fn class(self) -> &'static str {
        match self {
            Health::Good => "badge good",
            Health::Warning => "badge warning",
            Health::Bad => "badge bad",
            Health::Waiting => "badge waiting",
        }
    }
}

pub(super) fn status_page(views: &[PersonView<'_>], now: DateTime<Utc>) -> Html {
    // Reloads itself while a backfill runs, to show its progress.
    let refresh = views.iter().any(PersonView::is_backfilling);
    layout(
        "Oura exporter",
        refresh,
        html! {
            @for view in views {
                (person_card(view, now))
            }
        },
    )
}

pub(super) fn error_page(message: &str) -> Html {
    layout(
        "Something went wrong",
        false,
        html! {
            section.card {
                p.error { (message) }
                p { a href="/" { "Back to the admin page" } }
            }
        },
    )
}

fn layout(title: &str, refresh: bool, body: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                @if refresh {
                    meta http-equiv="refresh" content="5";
                }
                title { (title) }
                // XSS-SAFETY: a constant written here, not input.
                style { (STYLE) }
            }
            body {
                header { h1 { (title) } }
                main { (body) }
            }
        }
    }
}

fn person_card(view: &PersonView<'_>, now: DateTime<Utc>) -> Html {
    let (health, label) = view.health();
    let timezone = view.person.timezone;
    html! {
        section.card {
            div.card-header {
                h2 {
                    (view.person.name)
                    span.muted { " " (view.person.id.as_str()) }
                }
                span class=(health.class()) { (label) }
            }
            div.sections {
                (account(view, now, timezone))
                (polling(&view.status, now, timezone))
                (ring(&view.status.ring, timezone))
                (backfill(view, now, timezone))
            }
        }
    }
}

fn account(view: &PersonView<'_>, now: DateTime<Utc>, timezone: Tz) -> Html {
    let missing = view.missing_scopes();
    html! {
        div.section {
            h3 { "Oura account" }
            dl {
                @match &view.token {
                    Ok(TokenStatus::NotConnected) => {
                        dt { "Status" }
                        dd { "Not connected" }
                    }
                    Ok(TokenStatus::Connected { expires_at }) => {
                        dt { "Status" }
                        dd { "Connected" }
                        dt { "Token expires" }
                        dd { (moment(*expires_at, now, timezone)) }
                    }
                    Err(error) => {
                        dt { "Status" }
                        dd.error { (error) }
                    }
                }
                @if !missing.is_empty() {
                    dt { "Not granted" }
                    dd.warning { (missing.join(", ")) ". Reconnect and allow them." }
                }
            }
            a.button href={ "/oauth/start?person=" (view.person.id.as_str()) } {
                @if view.is_connected() { "Reconnect" } @else { "Connect Oura account" }
            }
        }
    }
}

fn polling(status: &PersonStatus, now: DateTime<Utc>, timezone: Tz) -> Html {
    html! {
        div.section {
            h3 { "Polling" }
            dl {
                dt { "Last success" }
                dd {
                    @match status.last_success {
                        Some(at) => (moment(at, now, timezone)),
                        None => "Never",
                    }
                }
                @if let Some(report) = &status.last_poll {
                    dt { "Last poll" }
                    dd {
                        (moment(report.started_at, now, timezone))
                        span.muted { ", took " (format!("{:.1}", report.duration.as_secs_f64())) " s" }
                    }
                    dt { "Window from" }
                    dd { (exact(report.window_start, timezone)) }
                    @match &report.outcome {
                        PollOutcome::Success(summary) => {
                            dt { "Fetched" }
                            dd {
                                (count(summary.values)) " values"
                                @if summary.convert_errors > 0 {
                                    span.warning { ", " (count(summary.convert_errors)) " documents skipped" }
                                }
                            }
                            dt { "Written" }
                            dd {
                                (count(summary.exported.lines)) " lines"
                                span.muted { ", " (count(summary.exported.lines_unchanged)) " unchanged" }
                            }
                            @if summary.exported.mqtt_messages > 0 {
                                dt { "Home Assistant" }
                                dd { (count(summary.exported.mqtt_messages)) " messages" }
                            }
                        }
                        PollOutcome::NotConnected => {
                            dt { "Result" }
                            dd { "No account connected" }
                        }
                        PollOutcome::Failed(error) => {
                            dt { "Error" }
                            dd.error { (error) }
                        }
                    }
                }
                dt { "Next poll" }
                dd {
                    @match status.next_poll {
                        Some(at) => (moment(at, now, timezone)),
                        None => "Not scheduled",
                    }
                }
            }
        }
    }
}

fn ring(status: &RingStatus, timezone: Tz) -> Html {
    html! {
        div.section {
            h3 { "Ring" }
            @match status {
                RingStatus::Unknown => p.muted { "Fetched after the account is connected." },
                RingStatus::NotGranted => p.warning { "Not shown: the ring_configuration scope was not granted." },
                RingStatus::NoRing => p.muted { "No ring is set up on this account." },
                RingStatus::Known(ring) => (ring_details(ring, timezone)),
            }
        }
    }
}

fn ring_details(ring: &Ring, timezone: Tz) -> Html {
    html! {
        dl {
            dt { "Model" }
            dd { (ring.model()) }
            @if let Some(appearance) = ring.appearance() {
                dt { "Looks" }
                dd { (appearance) }
            }
            @if let Some(firmware) = &ring.firmware_version {
                dt { "Firmware" }
                dd { (firmware) }
            }
            @if let Some(set_up_at) = ring.set_up_at {
                dt { "Set up" }
                dd { (display(set_up_at.with_timezone(&timezone).format("%-d %b %Y"))) }
            }
        }
    }
}

fn backfill(view: &PersonView<'_>, now: DateTime<Utc>, timezone: Tz) -> Html {
    let today = now.with_timezone(&timezone).date_naive();
    html! {
        div.section {
            h3 { "Backfill" }
            @match &view.backfill {
                None => p.muted { "None since the exporter started." },
                Some(BackfillStatus::Running { from, chunks_done, chunks_total, lines_written }) => {
                    p {
                        "From " (display(from)) ": " (chunks_done) " of " (chunks_total) " chunks, "
                        (count(*lines_written)) " lines"
                    }
                    progress value=(chunks_done) max=(chunks_total) {}
                }
                Some(BackfillStatus::Finished { from, finished_at, lines_written }) => p {
                    "From " (display(from)) ", finished " (moment(*finished_at, now, timezone)) ": "
                    (count(*lines_written)) " lines"
                },
                Some(BackfillStatus::Failed { from, failed_chunk_start, error }) => p.error {
                    "From " (display(from)) ", failed at the chunk starting "
                    (exact(*failed_chunk_start, timezone)) ": " (error)
                },
            }
            form.inline method="post" action="/backfill" {
                input type="hidden" name="person" value=(view.person.id.as_str());
                label {
                    "From "
                    input type="date" name="from" max=(display(today)) required;
                }
                button type="submit" disabled[view.is_backfilling() || !view.is_connected()] {
                    "Start backfill"
                }
            }
        }
    }
}

/// A moment as "3 min ago" or "in 4 h", with the exact local time beside it.
fn moment(at: DateTime<Utc>, now: DateTime<Utc>, timezone: Tz) -> Html {
    html! {
        time datetime=(at.to_rfc3339()) { (relative(at, now)) }
        span.muted { " · " (exact(at, timezone)) }
    }
}

fn exact(at: DateTime<Utc>, timezone: Tz) -> String {
    at.with_timezone(&timezone)
        .format("%-d %b %Y %H:%M")
        .to_string()
}

fn relative(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let seconds = (at - now).num_seconds();
    let distance = seconds.unsigned_abs();
    let amount = match distance {
        0..45 => return "just now".to_owned(),
        45..5_400 => format!("{} min", distance.div_ceil(60)),
        5_400..172_800 => format!("{} h", (distance + 1_800) / 3_600),
        _ => format!("{} days", (distance + 43_200) / 86_400),
    };
    if seconds > 0 {
        format!("in {amount}")
    } else {
        format!("{amount} ago")
    }
}

/// Groups thousands with a thin space, such as "8 464".
fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('\u{2009}');
        }
        grouped.push(digit);
    }
    grouped
}

const STYLE: Html = Html::from_already_escaped_const(
    r#"
:root {
  color-scheme: light dark;
  --bg: #f6f7f9; --card: #fff; --text: #1d2228; --muted: #6b7380; --line: #e3e6ea;
  --accent: #3d5afe; --good: #1b873f; --warning: #b26a00; --bad: #c62828; --waiting: #6b7380;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #111418; --card: #1a1f25; --text: #e6e9ed; --muted: #949ca8; --line: #2a3038;
    --accent: #8c9eff; --good: #4caf50; --warning: #ffb74d; --bad: #ef5350; --waiting: #949ca8;
  }
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--text);
  font: 15px/1.5 system-ui, -apple-system, "Segoe UI", sans-serif; }
header, main { max-width: 64rem; margin: 0 auto; padding: 1.5rem 1rem 0; }
h1 { font-size: 1.4rem; margin: 0; }
.card { background: var(--card); border: 1px solid var(--line); border-radius: 12px;
  padding: 1.25rem 1.5rem; margin-bottom: 1.5rem; }
.card-header { display: flex; align-items: center; justify-content: space-between; gap: 1rem; }
h2 { font-size: 1.2rem; margin: 0; }
h3 { font-size: .8rem; text-transform: uppercase; letter-spacing: .06em; color: var(--muted);
  margin: 0 0 .5rem; }
.sections { display: grid; grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr));
  gap: 1.25rem 2rem; margin-top: 1rem; }
dl { display: grid; grid-template-columns: max-content 1fr; gap: .2rem 1rem; margin: 0 0 .75rem; }
dt { color: var(--muted); }
dd { margin: 0; overflow-wrap: anywhere; }
p { margin: 0 0 .75rem; }
.muted { color: var(--muted); }
.warning { color: var(--warning); }
.error { color: var(--bad); overflow-wrap: anywhere; }
.badge { font-size: .8rem; font-weight: 600; padding: .2rem .7rem; border-radius: 999px;
  border: 1px solid currentColor; white-space: nowrap; }
.badge.good { color: var(--good); }
.badge.warning { color: var(--warning); }
.badge.bad { color: var(--bad); }
.badge.waiting { color: var(--waiting); }
.button, button { display: inline-block; font: inherit; font-weight: 600; color: #fff;
  background: var(--accent); border: 0; border-radius: 8px; padding: .4rem .9rem;
  text-decoration: none; cursor: pointer; }
button:disabled { opacity: .45; cursor: not-allowed; }
form.inline { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem; }
input[type=date] { font: inherit; color: inherit; background: transparent;
  border: 1px solid var(--line); border-radius: 8px; padding: .3rem .5rem; }
progress { width: 100%; margin-bottom: .75rem; }
a { color: var(--accent); }
"#,
);

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().to_utc()
    }

    #[test]
    fn relative_times_read_naturally() {
        let now = utc("2026-12-31T12:00:00Z");
        let at = |value: &str| relative(utc(value), now);

        assert_eq!(at("2026-12-31T11:59:30Z"), "just now");
        assert_eq!(at("2026-12-31T11:57:00Z"), "3 min ago");
        assert_eq!(at("2026-12-31T12:04:10Z"), "in 5 min");
        assert_eq!(at("2026-12-31T07:00:00Z"), "5 h ago");
        assert_eq!(at("2027-01-01T11:00:00Z"), "in 23 h");
        assert_eq!(at("2026-12-20T12:00:00Z"), "11 days ago");
    }

    #[test]
    fn values_are_escaped() {
        let person = Person {
            id: crate::config::PersonId::parse("mallory").unwrap(),
            name: "<script>alert(1)</script>".to_owned(),
            timezone: chrono_tz::Europe::Helsinki,
        };
        let view = PersonView {
            person: &person,
            token: Err("bad \"token\" <file>".to_owned()),
            status: PersonStatus::default(),
            backfill: None,
        };

        let page = status_page(&[view], utc("2026-12-31T12:00:00Z")).into_string();

        assert!(!page.contains("<script>alert"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(page.contains("bad &quot;token&quot; &lt;file&gt;"));
        assert!(page.contains(r#"class="badge bad">Token unreadable"#));
    }

    #[test]
    fn counts_group_thousands() {
        assert_eq!(count(7), "7");
        assert_eq!(count(8_464), "8\u{2009}464");
        assert_eq!(count(1_234_567), "1\u{2009}234\u{2009}567");
    }
}
