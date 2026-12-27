//! Integration tests for the services API: a session is required, and a unit
//! name that is not a plain service name never reaches `systemctl`.
//!
//! The test server reads the sample units, so no test runs a program.

mod common;

use axum::http::{Method, StatusCode};
use common::*;
use rd_api::{AuditEntry, ServiceDetails, ServiceList, ServiceState};
use serde_json::json;

const ROUTES: [&str; 2] = [
    "/api/v1/services",
    "/api/v1/services/unit?name=nginx.service",
];

#[tokio::test]
async fn the_service_routes_need_a_session_with_a_changed_password() {
    let server = server().await;
    for route in ROUTES {
        let res = call(Method::GET, route).send(&server).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{route}");
    }
    let cookie = sign_in(&server, &server.password).await;
    for route in ROUTES {
        let res = call(Method::GET, route).cookie(&cookie).send(&server).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{route}");
        assert_eq!(error_code(res).await, "password_change_required", "{route}");
    }
}

#[tokio::test]
async fn the_list_and_the_details_are_served() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let res = call(Method::GET, ROUTES[0])
        .cookie(&cookie)
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list: ServiceList = json_body(res).await;
    assert!(list.sample);
    // The test server has no root program.
    assert!(!list.can_act);
    assert_eq!(list.units[0].state, ServiceState::Failed);

    let res = call(Method::GET, ROUTES[1])
        .cookie(&cookie)
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let details: ServiceDetails = json_body(res).await;
    assert_eq!(details.unit.name, "nginx.service");
}

#[tokio::test]
async fn a_name_that_is_not_a_service_name_is_refused() {
    let server = server().await;
    let cookie = active_session(&server).await;
    for (query, status, code) in [
        (
            "name=--help.service",
            StatusCode::BAD_REQUEST,
            "invalid_service_name",
        ),
        (
            "name=*.service",
            StatusCode::BAD_REQUEST,
            "invalid_service_name",
        ),
        (
            "name=nginx.timer",
            StatusCode::BAD_REQUEST,
            "invalid_service_name",
        ),
        (
            "name=a%20b.service",
            StatusCode::BAD_REQUEST,
            "invalid_service_name",
        ),
        ("", StatusCode::BAD_REQUEST, "bad_request"),
        (
            "name=nope.service",
            StatusCode::NOT_FOUND,
            "no_such_service",
        ),
    ] {
        let res = call(Method::GET, &format!("/api/v1/services/unit?{query}"))
            .cookie(&cookie)
            .send(&server)
            .await;
        assert_eq!(res.status(), status, "{query}");
        assert_eq!(error_code(res).await, code, "{query}");
    }
}

const ACTION: &str = "/api/v1/services/action";

#[tokio::test]
async fn an_action_needs_a_session_a_changed_password_and_the_same_site() {
    let server = server().await;
    let body = json!({"name": "nginx.service", "action": "restart"});
    let res = call(Method::POST, ACTION)
        .body(body.clone())
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    let cookie = sign_in(&server, &server.password).await;
    let res = call(Method::POST, ACTION)
        .cookie(&cookie)
        .body(body.clone())
        .send(&server)
        .await;
    assert_eq!(error_code(res).await, "password_change_required");

    let cookie = active_session(&server).await;
    let res = call(Method::POST, ACTION)
        .cookie(&cookie)
        .body(body)
        .sec_fetch_site(Some("cross-site"))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(res).await, "csrf_rejected");
}

#[tokio::test]
async fn an_action_is_refused_for_a_bad_request_and_without_the_root_program() {
    let server = server().await;
    let cookie = active_session(&server).await;
    for (body, status, code) in [
        (
            json!({"name": "--now.service", "action": "start"}),
            StatusCode::BAD_REQUEST,
            "invalid_service_name",
        ),
        (
            json!({"name": "nginx.service", "action": "mask"}),
            StatusCode::UNPROCESSABLE_ENTITY,
            "bad_request",
        ),
        (
            json!({"name": "rackdeskd.service", "action": "stop"}),
            StatusCode::FORBIDDEN,
            "service_protected",
        ),
        (
            json!({"name": "rackdesk-root.service", "action": "disable"}),
            StatusCode::FORBIDDEN,
            "service_protected",
        ),
        // A valid request: this server has no root program to do it.
        (
            json!({"name": "nginx.service", "action": "restart"}),
            StatusCode::BAD_REQUEST,
            "no_root_program",
        ),
    ] {
        let res = call(Method::POST, ACTION)
            .cookie(&cookie)
            .body(body.clone())
            .send(&server)
            .await;
        assert_eq!(res.status(), status, "{body}");
        assert_eq!(error_code(res).await, code, "{body}");
    }

    // A refused action is in the audit log, with the reason.
    let res = call(Method::GET, "/api/v1/audit")
        .cookie(&cookie)
        .send(&server)
        .await;
    let log: Vec<AuditEntry> = json_body(res).await;
    let find = |action: &str, target: &str| {
        log.iter()
            .find(|e| e.action == action && e.target == target)
            .map(|e| e.result.clone())
    };
    assert_eq!(
        find("root.service.restart", "nginx.service").as_deref(),
        Some("no_root_program")
    );
    assert_eq!(
        find("root.service.stop", "rackdeskd.service").as_deref(),
        Some("service_protected")
    );
}
