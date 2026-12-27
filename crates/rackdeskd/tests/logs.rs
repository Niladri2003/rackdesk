//! The logs routes: who may open the stream (a real WebSocket) and the
//! summary, what a query may hold, and what happens without the root program.
//!
//! The test server reads the sample lines, so no test runs a program. The
//! end of `journalctl` when a window closes is tested in `rackdesk-root`.

mod common;

use axum::http::{Method, StatusCode};
use common::*;
use futures_util::StreamExt;
use rd_api::{AuditEntry, LogSummary};
use serde_json::Value;
use std::net::SocketAddr;

const ROUTE: &str = "/api/v1/logs";

async fn logs_server() -> (Server, SocketAddr, String, String) {
    let server = server().await;
    let addr = listen(&server).await;
    let cookie = active_session(&server).await;
    let origin = format!("http://{addr}");
    (server, addr, cookie, origin)
}

/// Reads the next JSON message.
async fn next(socket: &mut Socket) -> Value {
    let message = socket.next().await.unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn logs_need_a_session_a_changed_password_and_the_right_origin() {
    let (server, addr, cookie, origin) = logs_server().await;
    let open = |cookie: Option<String>, origin: Option<String>| async move {
        status_of(open_at(addr, ROUTE, cookie.as_deref(), origin.as_deref(), "").await)
    };
    assert_eq!(
        open(None, Some(origin.clone())).await,
        StatusCode::UNAUTHORIZED
    );
    // A page on another site, and a client that says nothing about itself.
    assert_eq!(
        open(Some(cookie.clone()), Some("https://evil.example".into())).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        open(Some(cookie.clone()), None).await,
        StatusCode::FORBIDDEN
    );

    // A session that still has the initial password.
    let fresh = common::server().await;
    let fresh_addr = listen(&fresh).await;
    let initial = sign_in(&fresh, &fresh.password).await;
    let fresh_origin = format!("http://{fresh_addr}");
    assert_eq!(
        status_of(open_at(fresh_addr, ROUTE, Some(&initial), Some(&fresh_origin), "").await),
        StatusCode::FORBIDDEN
    );
    drop(server);
}

#[tokio::test]
async fn a_query_that_is_not_valid_opens_nothing() {
    let (_server, addr, cookie, origin) = logs_server().await;
    for query in [
        "unit=--file%3D/etc/shadow",
        "unit=*.service",
        "unit=nginx",
        "unit=_TRANSPORT%3Dkernel",
        "lines=0",
        "lines=1001",
        "since_secs=0",
        "level=loud",
        "follow=maybe",
    ] {
        assert_eq!(
            status_of(open_at(addr, ROUTE, Some(&cookie), Some(&origin), query).await),
            StatusCode::BAD_REQUEST,
            "{query}"
        );
    }
}

#[tokio::test]
async fn the_lines_follow_the_query_and_then_the_stream_ends() {
    let (_server, addr, cookie, origin) = logs_server().await;
    let mut socket = open_at(
        addr,
        ROUTE,
        Some(&cookie),
        Some(&origin),
        "unit=backup.service&level=error",
    )
    .await
    .unwrap();
    let first = next(&mut socket).await;
    assert_eq!(first["type"], "lines");
    let lines = first["lines"].as_array().unwrap();
    assert!(!lines.is_empty());
    for line in lines {
        assert_eq!(line["source"], "backup.service");
        assert!(line["level"].as_u64().unwrap() <= 3);
    }
    assert_eq!(next(&mut socket).await["type"], "end");
}

#[tokio::test]
async fn without_the_root_program_there_are_no_logs_and_the_try_is_recorded() {
    // This server would read the real journal, and has no root program.
    let server = server_from(|config| config.services = rd_services::Source::Systemd).await;
    let addr = listen(&server).await;
    let cookie = active_session(&server).await;
    let origin = format!("http://{addr}");
    let mut socket = open_at(
        addr,
        ROUTE,
        Some(&cookie),
        Some(&origin),
        "unit=nginx.service",
    )
    .await
    .unwrap();
    let message = next(&mut socket).await;
    assert_eq!(message["type"], "error");
    assert_eq!(message["code"], "no_root_program");

    let res = call(Method::GET, "/api/v1/audit")
        .cookie(&cookie)
        .send(&server)
        .await;
    let log: Vec<AuditEntry> = json_body(res).await;
    let entry = log
        .iter()
        .find(|e| e.action == "root.journal.read")
        .expect("the read is in the audit log");
    assert_eq!(
        (entry.target.as_str(), entry.result.as_str()),
        ("nginx.service", "no_root_program")
    );
}

#[tokio::test]
async fn the_summary_needs_a_session_and_counts_by_source() {
    let server = server().await;
    let route = "/api/v1/logs/summary?since_secs=86400";
    let res = call(Method::GET, route).send(&server).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    // A session that still has the initial password.
    let initial = sign_in(&server, &server.password).await;
    let res = call(Method::GET, route)
        .cookie(&initial)
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let cookie = active_session(&server).await;
    for bad in ["", "?since_secs=0", "?since_secs=99999999", "?since_secs=x"] {
        let res = call(Method::GET, &format!("/api/v1/logs/summary{bad}"))
            .cookie(&cookie)
            .send(&server)
            .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad}");
    }

    let res = call(Method::GET, route).cookie(&cookie).send(&server).await;
    assert_eq!(res.status(), StatusCode::OK);
    let summary: LogSummary = json_body(res).await;
    assert_eq!(summary.buckets.len(), 24);
    // Errors first. A source with normal lines only is not listed.
    assert_eq!(summary.sources[0].source, "nginx.service");
    assert_eq!(summary.sources[0].errors, 4);
    assert_eq!(summary.sources[0].top_count, 3);
    assert!(summary.sources.iter().all(|s| s.errors + s.warnings > 0));
    let ssh = summary
        .sources
        .iter()
        .find(|s| s.source == "ssh.service")
        .unwrap();
    assert_eq!((ssh.errors, ssh.warnings, ssh.top_count), (0, 4, 4));
}

#[tokio::test]
async fn a_summary_without_the_root_program_is_refused_and_recorded() {
    let server = server_from(|config| config.services = rd_services::Source::Systemd).await;
    let cookie = active_session(&server).await;
    let res = call(Method::GET, "/api/v1/logs/summary?since_secs=3600")
        .cookie(&cookie)
        .send(&server)
        .await;
    assert_eq!(error_code(res).await, "no_root_program");
    let res = call(Method::GET, "/api/v1/audit")
        .cookie(&cookie)
        .send(&server)
        .await;
    let log: Vec<AuditEntry> = json_body(res).await;
    assert!(log
        .iter()
        .any(|e| e.action == "root.journal.summary" && e.result == "no_root_program"));
}
