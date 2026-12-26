//! Integration tests for the services API: a session is required, and a unit
//! name that is not a plain service name never reaches `systemctl`.
//!
//! The test server reads the sample units, so no test runs a program.

mod common;

use axum::http::{Method, StatusCode};
use common::*;
use rd_api::{ServiceDetails, ServiceList, ServiceState};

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
