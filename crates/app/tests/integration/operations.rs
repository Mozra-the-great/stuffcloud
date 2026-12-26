//! Probes, metrics, the OpenAPI document, router errors, security headers and limits.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request};
use stuffcloud_app::access::MatrixPolicy;
use stuffcloud_app::auth::AuthSettings;
use stuffcloud_app::config::Limits;
use stuffcloud_app::middleware::SECURITY_HEADERS;
use stuffcloud_app::server::router;
use stuffcloud_app::state::{AppState, SystemClock};
use stuffcloud_db::Database;

use crate::common::{APP_ORIGIN, Policy, TIMEOUTS, TestApp, csrf_headers};

fn auth_settings() -> AuthSettings {
    AuthSettings {
        app_origin: stuffcloud_core::csrf::Origin::parse(APP_ORIGIN.as_bytes()).unwrap(),
        timeouts: TIMEOUTS,
        max_sessions: 10,
    }
}

#[tokio::test]
async fn the_api_boots_against_a_temporary_database() {
    let app = TestApp::new(Policy::Production);
    let live = app.get("/healthz").await;
    assert_eq!(live.status.as_u16(), 200);
    assert_eq!(live.json(), serde_json::json!({"status": "ok"}));
    let ready = app.get("/readyz").await;
    assert_eq!(ready.status.as_u16(), 200);
    assert_eq!(ready.json(), serde_json::json!({"status": "ready"}));
    assert!(app.dir.path().join("test.sqlite3").is_file());
}

#[tokio::test]
async fn readiness_fails_on_an_unmigrated_database() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("raw.sqlite3")).unwrap());
    let state = AppState::new(
        db,
        Arc::new(MatrixPolicy),
        Arc::new(SystemClock),
        Limits::default(),
        auth_settings(),
        crate::common::cheap_accounts(),
        stuffcloud_app::mail::Mailer::disabled(),
    );
    let app = router(state);
    let response =
        tower::ServiceExt::oneshot(app, Request::get("/readyz").body(Body::empty()).unwrap())
            .await
            .unwrap();
    assert_eq!(response.status().as_u16(), 503);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["detail"], "the database is not ready");
    assert!(json["type"].as_str().unwrap().ends_with("#not-ready"));
}

#[tokio::test]
async fn metrics_count_requests_by_route_template() {
    let app = TestApp::new(Policy::Production);
    let _ = app.get("/healthz").await;
    let _ = app.get("/api/v1/settings/reserved-names").await;
    let _ = app.get("/api/v1/does-not-exist?token=abc").await;
    let metrics = app.get("/metrics").await;
    assert_eq!(metrics.status.as_u16(), 200);
    assert_eq!(
        metrics.header("content-type"),
        Some(stuffcloud_app::metrics::OPENMETRICS)
    );
    let text = metrics.text();
    for line in [
        "stuffcloud_http_requests_total{method=\"GET\",route=\"/healthz\",status=\"200\"} 1",
        "stuffcloud_http_requests_total{method=\"GET\",route=\"/api/v1/settings/reserved-names\",status=\"404\"} 1",
        "stuffcloud_http_requests_total{method=\"GET\",route=\"unmatched\",status=\"404\"} 1",
    ] {
        assert!(text.contains(line), "missing {line} in\n{text}");
    }
    assert!(!text.contains("does-not-exist"));
    assert!(!text.contains("token"));
}

#[tokio::test]
async fn the_openapi_document_is_served() {
    let app = TestApp::new(Policy::Production);
    let reply = app.get("/api/v1/openapi.json").await;
    assert_eq!(reply.status.as_u16(), 200);
    let served = reply.json();
    let generated = serde_json::to_value(stuffcloud_app::openapi::document()).unwrap();
    assert_eq!(served, generated);
    assert!(served["paths"]["/api/v1/settings/reserved-names"]["put"].is_object());
}

#[tokio::test]
async fn unknown_routes_and_methods_are_problems() {
    let app = TestApp::new(Policy::Production);
    for path in [
        "/",
        "/api",
        "/api/v1",
        "/api/v2/settings/reserved-names",
        "/nope",
    ] {
        app.get(path).await.assert_problem(404, "not-found");
    }
    // With the CSRF checks passed, the router reports the method.
    let post = app
        .call(
            Method::POST,
            "/api/v1/settings/reserved-names",
            &csrf_headers(),
            None,
        )
        .await;
    post.assert_problem(405, "method-not-allowed");
    let allow = post.header("allow").unwrap_or_default().to_owned();
    for method in ["GET", "PUT", "DELETE"] {
        assert!(allow.contains(method), "{allow}");
    }
    let patch = app
        .call(Method::PATCH, "/healthz", &csrf_headers(), None)
        .await;
    patch.assert_problem(405, "method-not-allowed");
    // Without them the CSRF check answers first, for known and unknown routes alike.
    let bare = app
        .send(
            Request::builder()
                .method(Method::PATCH)
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    bare.assert_problem(403, "csrf-rejected");
}

#[tokio::test]
async fn every_response_has_the_security_headers() {
    let app = TestApp::new(Policy::Production);
    let replies = [
        app.get("/healthz").await,
        app.get("/metrics").await,
        app.get("/api/v1/settings/reserved-names").await,
        app.get("/missing").await,
        app.put_json(
            "/api/v1/settings/reserved-names",
            &serde_json::json!({}),
            &[],
        )
        .await,
    ];
    for reply in replies {
        for (name, value) in SECURITY_HEADERS {
            assert_eq!(
                reply.header(name),
                Some(value),
                "{name} on {}",
                reply.status
            );
        }
    }
}

/// Takes longer than the limit of the test.
async fn a_while() -> &'static str {
    tokio::time::sleep(Duration::from_millis(200)).await;
    "done"
}

#[tokio::test]
async fn slow_requests_hit_the_time_limit() {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(Database::open(&dir.path().join("t.sqlite3")).unwrap());
    let limits = Limits {
        request_timeout: Duration::from_millis(50),
        ..Limits::default()
    };
    let state = AppState::new(
        db,
        Arc::new(MatrixPolicy),
        Arc::new(SystemClock),
        limits,
        auth_settings(),
        crate::common::cheap_accounts(),
        stuffcloud_app::mail::Mailer::disabled(),
    );
    // The middleware of the real router around a handler that is too slow and one that is not.
    let app = axum::Router::new()
        .route(
            "/slow",
            axum::routing::get(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                "late"
            }),
        )
        .route("/fast", axum::routing::get(|| async { "quick" }))
        .route(
            "/api/v1/sites/{domain}/{name}/versions/{version}/files/{*path}",
            axum::routing::put(a_while).delete(a_while),
        )
        .route(
            "/api/v1/sites/{domain}/{name}/archive",
            axum::routing::post(a_while).put(a_while),
        )
        .route(
            "/api/v1/sites/{domain}/{name}/versions",
            axum::routing::post(a_while),
        )
        .route("/api/v1/sites/{domain}/{name}", axum::routing::put(a_while))
        .route(
            "/api/v1/sites/{domain}/{name}/text",
            axum::routing::put(a_while).get(a_while),
        )
        .route(
            "/api/v1/edit-link/text",
            axum::routing::put(a_while).get(a_while),
        )
        .layer(axum::middleware::from_fn_with_state(
            state,
            stuffcloud_app::middleware::timeout,
        ));
    let slow = tower::ServiceExt::oneshot(
        app.clone(),
        Request::get("/slow").body(Body::empty()).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(slow.status().as_u16(), 503);
    let body = axum::body::to_bytes(slow.into_body(), usize::MAX)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(json["type"].as_str().unwrap().ends_with("#timeout"));
    assert_eq!(json["detail"], "the request took longer than 50 ms");
    // Of the slow ones only an upload goes on, of a file, an archive or a text: it has a time of its own (ADR 0057, ADR 0067).
    let site = "/api/v1/sites/example.org/garden";
    let file = "/api/v1/sites/example.org/garden/versions/1/files/a.html";
    for (request, status) in [
        (Request::get("/fast"), 200),
        (Request::put(file), 200),
        (Request::delete(file), 503),
        (Request::post(format!("{site}/archive")), 200),
        (Request::put(format!("{site}/archive")), 503),
        (Request::post(format!("{site}/versions")), 503),
        (Request::put(format!("{site}/text")), 200),
        (Request::get(format!("{site}/text")), 503),
        (Request::put("/api/v1/edit-link/text"), 200),
        (Request::get("/api/v1/edit-link/text"), 503),
        (Request::put("/api/v1/sites/example.org/garden"), 503),
    ] {
        let request = request.body(Body::empty()).unwrap();
        let what = format!("{} {}", request.method(), request.uri());
        let answer = tower::ServiceExt::oneshot(app.clone(), request)
            .await
            .unwrap();
        assert_eq!(answer.status().as_u16(), status, "{what}");
    }
}
