//! Prometheus metrics (`GET /metrics`, OpenMetrics text format).
//!
//! Labels are bounded on purpose: the route is the matched route template (never the raw
//! path, which would let a client create one series per URL), the method is one of the
//! standard methods or `other`, and no label ever holds a client address, user or token.

use std::fmt;
use std::sync::Arc;

use axum::extract::State;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, Method};
use axum::response::{IntoResponse, Response};
use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::encoding::text::encode;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};
use prometheus_client::metrics::info::Info;
use prometheus_client::registry::Registry;
use stuffcloud_db::{Database, WaitingRemovals};

use crate::hosting::Hosting;
use crate::problem::Problem;
use crate::secrets::Stored;
use crate::site_routes::Standing;
use crate::state::AppState;
use crate::turned_away::TurnedAway;

/// Media type of the OpenMetrics text format.
pub const OPENMETRICS: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";

/// Route label of requests that matched no route.
pub const UNMATCHED: &str = "unmatched";

/// Labels of the request counter.
#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct RequestLabels {
    /// HTTP method (standard methods only, anything else is `other`).
    pub method: String,
    /// Matched route template.
    pub route: String,
    /// Response status code.
    pub status: String,
}

/// Labels of the latency histogram.
#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct RouteLabels {
    /// HTTP method.
    pub method: String,
    /// Matched route template.
    pub route: String,
}

/// Labels of the counter of refused authentication and CSRF checks.
#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct ReasonLabels {
    /// Why the request was refused: one of the fixed rule names of
    /// `stuffcloud_core::csrf::CsrfRefusal::code` or `invalid_authorization`.
    pub reason: String,
}

/// Labels of the counter of mail deliveries.
#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
pub struct MailLabels {
    /// What became of a mail: one of the fixed names in [`crate::mail`] (`sent`, `retry`,
    /// `failed`, `not_configured`, `dropped`).
    pub result: String,
}

type HistogramFamily = Family<RouteLabels, Histogram, fn() -> Histogram>;

fn latency_histogram() -> Histogram {
    // 1 ms to about 16 s.
    Histogram::new(exponential_buckets(0.001, 2.0, 15))
}

/// How the texts stand that can be read once (ADR 0074).
struct ReadOnceGauges {
    marks_unread: Gauge,
    unknown_texts: Gauge,
}

impl ReadOnceGauges {
    fn registered(registry: &mut Registry) -> Self {
        let marks_unread = Gauge::default();
        registry.register(
            "read_once_marks_unread",
            "1 when the marks of edge cannot be read: texts that were read stay on the disk, and their owners do not see it",
            marks_unread.clone(),
        );
        let unknown_texts = Gauge::default();
        registry.register(
            "read_once_texts_unknown",
            "Texts that nobody gets until the operator says whether they were read (site settle-texts)",
            unknown_texts.clone(),
        );
        Self {
            marks_unread,
            unknown_texts,
        }
    }
}

/// How the reports about sites stand (ADR 0082).
struct ReportGauges {
    open: Gauge,
    stuck: Gauge,
}

impl ReportGauges {
    fn registered(registry: &mut Registry) -> Self {
        let open = Gauge::default();
        registry.register(
            "site_report_cases_open",
            "Reported sites that wait for a moderator",
            open.clone(),
        );
        let stuck = Gauge::default();
        registry.register(
            "site_reports_stuck",
            "1 when the app cannot take every report over that edge left: the log says why",
            stuck.clone(),
        );
        Self { open, stuck }
    }
}

/// The registry and the metrics the middleware records.
pub struct Metrics {
    registry: Registry,
    requests: Family<RequestLabels, Counter>,
    durations: HistogramFamily,
    rejections: Family<ReasonLabels, Counter>,
    mails: Family<MailLabels, Counter>,
    secrets_unavailable: Gauge,
    routes_left_open: Gauge,
    routes_missing: Gauge,
    read_once: ReadOnceGauges,
    reports: ReportGauges,
    routes_unchecked: Gauge,
    storage_closed: Gauge,
    storage_unsettled: Gauge,
    removals_waiting: Gauge,
    removals_age: Gauge,
    turned_away: Arc<TurnedAway>,
}

impl fmt::Debug for Metrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Metrics")
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

/// The method as a bounded label value.
#[must_use]
pub fn method_label(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::DELETE => "DELETE",
        Method::PATCH => "PATCH",
        Method::OPTIONS => "OPTIONS",
        _ => "other",
    }
}

impl Metrics {
    /// A registry with every metric registered.
    #[must_use]
    pub fn new() -> Self {
        let mut registry = Registry::with_prefix("stuffcloud");
        let requests = Family::<RequestLabels, Counter>::default();
        registry.register(
            "http_requests",
            "HTTP requests answered, by method, route and status",
            requests.clone(),
        );
        let durations: HistogramFamily = Family::new_with_constructor(latency_histogram);
        registry.register(
            "http_request_duration_seconds",
            "Time to answer an HTTP request, by method and route",
            durations.clone(),
        );
        let rejections = Family::<ReasonLabels, Counter>::default();
        registry.register(
            "auth_rejections",
            "Requests refused by the CSRF checks, an invalid Authorization header or the access policy, by rule",
            rejections.clone(),
        );
        let mails = Family::<MailLabels, Counter>::default();
        registry.register(
            "mail_deliveries",
            "Mails of the optional mailer, by result",
            mails.clone(),
        );
        let secrets_unavailable = Gauge::default();
        registry.register(
            "secrets_unavailable",
            "Stored secrets, TOTP secrets of accounts included, that cannot be decrypted with the configured secrets key",
            secrets_unavailable.clone(),
        );
        let routes_left_open = Gauge::default();
        registry.register(
            "site_routes_left_open",
            "Route files that have to go and could not be removed (these sites are still served), and the file of edge when an old password may still count",
            routes_left_open.clone(),
        );
        let routes_missing = Gauge::default();
        registry.register(
            "site_routes_missing",
            "Route files that could not be made, and sites with a password that edge does not know: nobody gets these sites",
            routes_missing.clone(),
        );
        let routes_unchecked = Gauge::default();
        registry.register(
            "site_routes_unchecked",
            "1 when the last comparison of the route files with the database could not read one of them",
            routes_unchecked.clone(),
        );
        let read_once = ReadOnceGauges::registered(&mut registry);
        let storage_closed = Gauge::default();
        registry.register(
            "site_storage_closed",
            "1 when STUFFCLOUD_SITES_DIR is set and the directory could not be opened",
            storage_closed.clone(),
        );
        let storage_unsettled = Gauge::default();
        registry.register(
            "site_storage_unsettled",
            "Interrupted publishes that could be neither undone nor finished and need the operator",
            storage_unsettled.clone(),
        );
        let removals_waiting = Gauge::default();
        registry.register(
            "site_removals_waiting",
            "Deleted sites and versions whose files are still to be deleted",
            removals_waiting.clone(),
        );
        let removals_age = Gauge::default();
        registry.register(
            "site_removals_oldest_seconds",
            "How long the oldest of them waits",
            removals_age.clone(),
        );
        let reports = ReportGauges::registered(&mut registry);
        let turned_away = TurnedAway::registered(&mut registry);
        registry.register(
            "build",
            "Version of the running build",
            Info::new(vec![(
                "version".to_owned(),
                env!("CARGO_PKG_VERSION").to_owned(),
            )]),
        );
        Self {
            registry,
            requests,
            durations,
            rejections,
            mails,
            secrets_unavailable,
            routes_left_open,
            routes_missing,
            read_once,
            reports,
            routes_unchecked,
            storage_closed,
            storage_unsettled,
            removals_waiting,
            removals_age,
            turned_away,
        }
    }

    /// The count of the clients that were turned away.
    #[must_use]
    pub const fn turned_away(&self) -> &Arc<TurnedAway> {
        &self.turned_away
    }

    /// Records how the route files of the sites stand.
    pub fn set_site_routes(&self, standing: &Standing) {
        let count = |number: usize| i64::try_from(number).unwrap_or(i64::MAX);
        let _before = self.routes_left_open.set(count(standing.left_open.len()));
        let _before = self.routes_missing.set(count(standing.missing));
        let _before = self
            .read_once
            .marks_unread
            .set(i64::from(standing.marks_unread));
        let _before = self
            .read_once
            .unknown_texts
            .set(count(standing.unknown_texts));
        let _before = self
            .routes_unchecked
            .set(i64::from(standing.unchecked.is_some()));
    }

    /// Records how many reported sites wait for a moderator, and whether reports do not get that far.
    pub fn set_reports(&self, open: u64, is_stuck: bool) {
        let open = i64::try_from(open).unwrap_or(i64::MAX);
        let _before = self.reports.open.set(open);
        let _before = self.reports.stuck.set(i64::from(is_stuck));
    }

    /// Records whether the storage of the sites is usable, and what of it needs the operator.
    pub fn set_site_storage(&self, hosting: &Hosting) {
        let unsettled = hosting.opened().map(|store| store.unsettled().len());
        let closed = hosting.is_configured() && unsettled.is_none();
        let _before = self.storage_closed.set(i64::from(closed));
        let count = i64::try_from(unsettled.unwrap_or_default()).unwrap_or(i64::MAX);
        let _before = self.storage_unsettled.set(count);
    }

    /// Records the files that wait at `now` to be deleted.
    pub fn set_removals(&self, waiting: &WaitingRemovals, now: i64) {
        let count = i64::try_from(waiting.count).unwrap_or(i64::MAX);
        let _before = self.removals_waiting.set(count);
        let age = waiting
            .oldest
            .map_or(0, |since| now.saturating_sub(since).max(0) / 1000);
        let _before = self.removals_age.set(age);
    }

    /// Records how many stored secrets cannot be used now.
    pub fn set_secrets_unavailable(&self, count: usize) {
        let _before = self
            .secrets_unavailable
            .set(i64::try_from(count).unwrap_or(i64::MAX));
    }

    /// Records what became of one mail. `result` must come from the fixed set of names in
    /// [`crate::mail`], so the label stays bounded.
    pub fn record_mail(&self, result: &'static str) {
        let _total = self
            .mails
            .get_or_create(&MailLabels {
                result: result.to_owned(),
            })
            .inc();
    }

    /// Records one request refused by an authentication rule. `reason` must come from a fixed
    /// set of rule names (never from the request), so the label stays bounded.
    pub fn record_rejection(&self, reason: &'static str) {
        let _total = self
            .rejections
            .get_or_create(&ReasonLabels {
                reason: reason.to_owned(),
            })
            .inc();
    }

    /// Records one answered request.
    pub fn record(&self, method: &Method, route: &str, status: u16, seconds: f64) {
        let method = method_label(method).to_owned();
        let _total = self
            .requests
            .get_or_create(&RequestLabels {
                method: method.clone(),
                route: route.to_owned(),
                status: status.to_string(),
            })
            .inc();
        self.durations
            .get_or_create(&RouteLabels {
                method,
                route: route.to_owned(),
            })
            .observe(seconds);
    }

    /// The registry in the OpenMetrics text format.
    ///
    /// # Errors
    ///
    /// Only if formatting fails, which writing to a `String` does not.
    pub fn render(&self) -> Result<String, fmt::Error> {
        let mut out = String::new();
        encode(&mut out, &self.registry)?;
        Ok(out)
    }
}

/// `GET /metrics`.
#[utoipa::path(
    get,
    path = "/metrics",
    tag = "operations",
    operation_id = "metrics",
    responses(
        (status = 200, description = "Metrics in the OpenMetrics text format", content_type = "application/openmetrics-text", body = String),
    ),
)]
pub async fn render(State(state): State<AppState>) -> Response {
    // Counted for every scrape: secrets change through the API and the command line. When the
    // database does not answer, the last count stays, and the other metrics are still there.
    if let Ok(stored) = state.db(Stored::read).await {
        let count = stored.unavailable_count(state.vault());
        state.metrics().set_secrets_unavailable(count);
    }
    if let Ok(waiting) = state.db(Database::waiting_removals).await {
        state.metrics().set_removals(&waiting, state.now_millis());
    }
    state.metrics().set_site_storage(state.hosting());
    state
        .metrics()
        .set_site_routes(&state.site_routes().standing());
    match state.metrics().render() {
        Ok(text) => {
            let mut response = text.into_response();
            let _previous = response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static(OPENMETRICS));
            response
        }
        Err(error) => Problem::internal(&error).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_labels_are_bounded() {
        for (method, label) in [
            (Method::GET, "GET"),
            (Method::HEAD, "HEAD"),
            (Method::POST, "POST"),
            (Method::PUT, "PUT"),
            (Method::DELETE, "DELETE"),
            (Method::PATCH, "PATCH"),
            (Method::OPTIONS, "OPTIONS"),
            (Method::TRACE, "other"),
            (Method::from_bytes(b"BREW").unwrap(), "other"),
        ] {
            assert_eq!(method_label(&method), label);
        }
    }

    #[test]
    fn renders_recorded_requests() {
        let metrics = Metrics::default();
        metrics.record(&Method::GET, "/healthz", 200, 0.25);
        metrics.record(&Method::GET, "/healthz", 200, 0.5);
        metrics.record(&Method::from_bytes(b"BREW").unwrap(), UNMATCHED, 404, 0.0);
        let text = metrics.render().unwrap();
        assert!(
            text.contains(
                "stuffcloud_http_requests_total{method=\"GET\",route=\"/healthz\",status=\"200\"} 2"
            ),
            "{text}"
        );
        assert!(text.contains(
            "stuffcloud_http_requests_total{method=\"other\",route=\"unmatched\",status=\"404\"} 1"
        ));
        assert!(text.contains(
            "stuffcloud_http_request_duration_seconds_count{method=\"GET\",route=\"/healthz\"} 2"
        ));
        assert!(text.contains(
            "stuffcloud_http_request_duration_seconds_sum{method=\"GET\",route=\"/healthz\"} 0.75"
        ));
        assert!(text.contains(&format!(
            "stuffcloud_build_info{{version=\"{}\"}} 1",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(text.ends_with("# EOF\n"));
        assert_eq!(format!("{metrics:?}"), "Metrics");
    }

    #[test]
    fn renders_the_number_of_unavailable_secrets() {
        let metrics = Metrics::default();
        let line = |count| format!("\nstuffcloud_secrets_unavailable {count}\n");
        assert!(metrics.render().unwrap().contains(&line(0)));
        metrics.set_secrets_unavailable(3);
        assert!(metrics.render().unwrap().contains(&line(3)));
        metrics.set_secrets_unavailable(1);
        assert!(metrics.render().unwrap().contains(&line(1)));
    }

    #[test]
    fn renders_how_the_site_routes_stand() {
        let metrics = Metrics::default();
        let lines = |open, missing, unchecked, marks, unknown| {
            [
                format!("\nstuffcloud_site_routes_left_open {open}\n"),
                format!("\nstuffcloud_site_routes_missing {missing}\n"),
                format!("\nstuffcloud_site_routes_unchecked {unchecked}\n"),
                format!("\nstuffcloud_read_once_marks_unread {marks}\n"),
                format!("\nstuffcloud_read_once_texts_unknown {unknown}\n"),
            ]
        };
        let shown = |lines: [String; 5]| {
            let text = metrics.render().unwrap();
            lines.iter().all(|line| text.contains(line))
        };
        assert!(shown(lines(0, 0, 0, 0, 0)));
        metrics.set_site_routes(&Standing {
            unchecked: Some("unreadable".to_owned()),
            left_open: ["a".into(), "b".into()].into(),
            missing: 3,
            error: None,
            marks_unread: true,
            unknown_texts: 4,
        });
        assert!(shown(lines(2, 3, 1, 1, 4)));
        metrics.set_site_routes(&Standing::default());
        assert!(shown(lines(0, 0, 0, 0, 0)));
    }

    #[test]
    fn renders_how_the_reports_stand() {
        let metrics = Metrics::default();
        let shown = |open, stuck| {
            let text = metrics.render().unwrap();
            text.contains(&format!("\nstuffcloud_site_report_cases_open {open}\n"))
                && text.contains(&format!("\nstuffcloud_site_reports_stuck {stuck}\n"))
        };
        assert!(shown(0, 0));
        metrics.set_reports(3, true);
        assert!(shown(3, 1));
        metrics.set_reports(2, false);
        assert!(shown(2, 0));
    }

    #[test]
    fn renders_rejections_by_reason() {
        let metrics = Metrics::default();
        metrics.record_rejection("missing_origin");
        metrics.record_rejection("missing_origin");
        metrics.record_rejection("token_mismatch");
        let text = metrics.render().unwrap();
        assert!(
            text.contains("stuffcloud_auth_rejections_total{reason=\"missing_origin\"} 2"),
            "{text}"
        );
        assert!(text.contains("stuffcloud_auth_rejections_total{reason=\"token_mismatch\"} 1"));
    }

    #[test]
    fn renders_mail_deliveries_by_result() {
        let metrics = Metrics::default();
        metrics.record_mail("sent");
        metrics.record_mail("sent");
        metrics.record_mail("failed");
        let text = metrics.render().unwrap();
        assert!(
            text.contains("stuffcloud_mail_deliveries_total{result=\"sent\"} 2"),
            "{text}"
        );
        assert!(text.contains("stuffcloud_mail_deliveries_total{result=\"failed\"} 1"));
    }

    #[test]
    fn latency_buckets() {
        let histogram = latency_histogram();
        histogram.observe(0.5);
        let metrics = Metrics::new();
        metrics.record(&Method::PUT, "/x", 201, 0.5);
        let text = metrics.render().unwrap();
        assert!(text.contains("le=\"0.001\""), "{text}");
        assert!(text.contains("le=\"16.384\""), "{text}");
        assert!(!text.contains("le=\"32.768\""), "{text}");
    }
}
