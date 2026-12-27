//! The second step of the sign-in (docs/security/SECURITY.md, rows A10 to
//! A14): the 4 account routes and the code check in the sign-in.
//!
//! The tests compute codes with `rd_auth::totp::code_at` and the real time.
//! A code is accepted for the current 30 s step and 1 step each way, and a
//! step is used up by its code. So each test uses at most 2 codes: the one
//! of the current step to turn the second step on, then the one of the next
//! step. Both stay valid if the clock moves to the next step in between.

mod common;

use axum::http::{Method, StatusCode};
use common::*;
use rd_api::{TotpEnabled, TotpSetup, TotpStatus};
use serde_json::json;

const ROUTE: &str = "/api/v1/account/totp";
const SETUP: &str = "/api/v1/account/totp/setup";
const ENABLE: &str = "/api/v1/account/totp/enable";

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// The code of the step that is `offset` steps from now.
fn code(secret: &str, offset: i64) -> String {
    let step = (unix_now() / 30) as i64 + offset;
    rd_auth::totp::code_at(secret, step as u64).unwrap()
}

/// 6 digits that are not a code of any step near now.
fn wrong_code(secret: &str) -> String {
    let near: Vec<String> = (-3..=3).map(|offset| code(secret, offset)).collect();
    (0..10)
        .map(|n| format!("{n:06}"))
        .find(|c| !near.contains(c))
        .unwrap()
}

struct On {
    secret: String,
    /// The session that the server gave when the second step was turned on.
    cookie: String,
    recovery_codes: Vec<String>,
}

async fn start_setup(server: &Server, cookie: &str) -> TotpSetup {
    let res = call(Method::POST, SETUP)
        .cookie(cookie)
        .body(json!({"current_password": NEW_PASSWORD}))
        .send(server)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await
}

/// Turns the second step on with the code of the current step.
async fn turn_on(server: &Server, cookie: &str) -> On {
    let setup = start_setup(server, cookie).await;
    let res = call(Method::POST, ENABLE)
        .cookie(cookie)
        .body(json!({"code": code(&setup.secret, 0)}))
        .send(server)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = cookie_pair(&res);
    let enabled: TotpEnabled = json_body(res).await;
    On {
        secret: setup.secret,
        cookie,
        recovery_codes: enabled.recovery_codes,
    }
}

async fn status(server: &Server, cookie: &str) -> TotpStatus {
    let res = call(Method::GET, ROUTE).cookie(cookie).send(server).await;
    assert_eq!(res.status(), StatusCode::OK);
    json_body(res).await
}

fn sign_in_with(code: &str) -> Call {
    call(Method::POST, "/api/v1/session")
        .body(json!({"username": "admin", "password": NEW_PASSWORD, "code": code}))
}

/// The 4 routes with a body that would be accepted.
fn routes() -> Vec<(Method, &'static str, serde_json::Value)> {
    vec![
        (Method::GET, ROUTE, json!(null)),
        (
            Method::POST,
            SETUP,
            json!({"current_password": NEW_PASSWORD}),
        ),
        (Method::POST, ENABLE, json!({"code": "123456"})),
        (
            Method::DELETE,
            ROUTE,
            json!({"current_password": NEW_PASSWORD, "code": "123456"}),
        ),
    ]
}

fn route_call(method: &Method, path: &str, body: &serde_json::Value) -> Call {
    let request = call(method.clone(), path);
    if body.is_null() {
        request
    } else {
        request.body(body.clone())
    }
}

#[tokio::test]
async fn every_route_needs_a_session() {
    let server = server().await;
    for (method, path, body) in routes() {
        let res = route_call(&method, path, &body).send(&server).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{method} {path}");
    }
}

#[tokio::test]
async fn a_cross_site_request_is_refused() {
    let server = server().await;
    let cookie = active_session(&server).await;
    for (method, path, body) in routes() {
        if method == Method::GET {
            continue;
        }
        let res = route_call(&method, path, &body)
            .cookie(&cookie)
            .sec_fetch_site(Some("cross-site"))
            .send(&server)
            .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(error_code(res).await, "csrf_rejected", "{method} {path}");
    }
    assert!(!status(&server, &cookie).await.enabled);
}

#[tokio::test]
async fn every_route_is_refused_before_the_first_password_change() {
    let server = server().await;
    let cookie = sign_in(&server, &server.password).await;
    for (method, path, body) in routes() {
        let res = route_call(&method, path, &body)
            .cookie(&cookie)
            .send(&server)
            .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(
            error_code(res).await,
            "password_change_required",
            "{method} {path}"
        );
    }
}

/// With a stolen session alone, nobody can add their own device.
#[tokio::test]
async fn setup_with_a_wrong_password_starts_nothing() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let res = call(Method::POST, SETUP)
        .cookie(&cookie)
        .body(json!({"current_password": "not the password"}))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(res).await, "wrong_password");

    // No setup was started, so a code has nothing to be checked against.
    let res = call(Method::POST, ENABLE)
        .cookie(&cookie)
        .body(json!({"code": "123456"}))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(error_code(res).await, "totp_setup_expired");
    assert!(!status(&server, &cookie).await.enabled);
}

#[tokio::test]
async fn enable_needs_a_right_code_from_the_session_that_started_the_setup() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let other = sign_in(&server, NEW_PASSWORD).await;
    let setup = start_setup(&server, &cookie).await;

    let res = call(Method::POST, ENABLE)
        .cookie(&cookie)
        .body(json!({"code": wrong_code(&setup.secret)}))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(res).await, "totp_invalid");

    // Another session of the same account, with a right code.
    let res = call(Method::POST, ENABLE)
        .cookie(&other)
        .body(json!({"code": code(&setup.secret, 0)}))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(error_code(res).await, "totp_setup_expired");

    assert!(!status(&server, &cookie).await.enabled);
    let saved = std::fs::read_to_string(server.dir.path().join("credentials.json")).unwrap();
    assert!(!saved.contains("totp"), "a half-done setup was saved");
}

#[tokio::test]
async fn turning_it_on_ends_the_other_sessions_and_saves_the_file_owner_only() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let other = sign_in(&server, NEW_PASSWORD).await;
    let on = turn_on(&server, &cookie).await;

    assert_eq!(who_am_i(&server, &other).await, StatusCode::UNAUTHORIZED);
    assert_eq!(who_am_i(&server, &cookie).await, StatusCode::UNAUTHORIZED);
    assert_eq!(who_am_i(&server, &on.cookie).await, StatusCode::OK);
    let state = status(&server, &on.cookie).await;
    assert!(state.enabled);
    assert_eq!(state.recovery_codes_left, 10);

    // A second setup is refused while it is on.
    let res = call(Method::POST, SETUP)
        .cookie(&on.cookie)
        .body(json!({"current_password": NEW_PASSWORD}))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(error_code(res).await, "totp_already_on");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(server.dir.path().join("credentials.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[tokio::test]
async fn the_password_alone_does_not_sign_in() {
    let server = server().await;
    let cookie = active_session(&server).await;
    turn_on(&server, &cookie).await;

    let res = sign_in_call(NEW_PASSWORD).send(&server).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res.headers().get("set-cookie").is_none());
    assert_eq!(error_code(res).await, "totp_required");
}

/// The answer does not show that the code was right, and the code does not
/// stand in for the password.
#[tokio::test]
async fn a_wrong_password_with_a_right_code_is_refused_as_a_wrong_password() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let on = turn_on(&server, &cookie).await;

    let res = call(Method::POST, "/api/v1/session")
        .body(json!({
            "username": "admin",
            "password": "not the password",
            "code": code(&on.secret, 1),
        }))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res.headers().get("set-cookie").is_none());
    assert_eq!(error_code(res).await, "invalid_credentials");
}

#[tokio::test]
async fn a_code_signs_in_once() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let on = turn_on(&server, &cookie).await;

    // The code that turned it on is used up.
    let res = sign_in_with(&code(&on.secret, 0)).send(&server).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(res).await, "totp_invalid");

    let next = code(&on.secret, 1);
    let res = sign_in_with(&next).send(&server).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(who_am_i(&server, &cookie_pair(&res)).await, StatusCode::OK);

    let res = sign_in_with(&next).send(&server).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res.headers().get("set-cookie").is_none());
    assert_eq!(error_code(res).await, "totp_invalid");
}

#[tokio::test]
async fn a_code_that_is_too_long_is_refused() {
    let server = server().await;
    let res = sign_in_with(&"1".repeat(33)).send(&server).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

/// Each request comes from another address, so the per-IP limit is not what
/// stops them.
#[tokio::test]
async fn wrong_codes_lock_the_second_step() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let on = turn_on(&server, &cookie).await;
    let wrong = wrong_code(&on.secret);

    for peer in ["10.0.1.1", "10.0.1.2", "10.0.1.3", "10.0.1.4", "10.0.1.5"] {
        let res = sign_in_with(&wrong).peer(peer).send(&server).await;
        assert_eq!(error_code(res).await, "totp_invalid", "{peer}");
    }
    // A right code during the lock is refused, and is not used up.
    let res = sign_in_with(&code(&on.secret, 1))
        .peer("10.0.1.6")
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(res.headers().get("retry-after").is_some());
    assert!(res.headers().get("set-cookie").is_none());
}

/// The attempt is counted before the code is checked. Without that, requests
/// sent at once all pass the lock before the first of them is counted.
#[tokio::test]
async fn wrong_codes_sent_at_once_do_not_pass_the_lock() {
    const PEERS: [&str; 20] = [
        "10.0.2.1",
        "10.0.2.2",
        "10.0.2.3",
        "10.0.2.4",
        "10.0.2.5",
        "10.0.2.6",
        "10.0.2.7",
        "10.0.2.8",
        "10.0.2.9",
        "10.0.2.10",
        "10.0.2.11",
        "10.0.2.12",
        "10.0.2.13",
        "10.0.2.14",
        "10.0.2.15",
        "10.0.2.16",
        "10.0.2.17",
        "10.0.2.18",
        "10.0.2.19",
        "10.0.2.20",
    ];
    let server = server().await;
    let cookie = active_session(&server).await;
    let on = turn_on(&server, &cookie).await;
    let wrong = wrong_code(&on.secret);

    let attempts = PEERS
        .iter()
        .map(|peer| sign_in_with(&wrong).peer(peer).send(&server));
    let mut checked = 0;
    for res in futures_util::future::join_all(attempts).await {
        assert_ne!(res.status(), StatusCode::OK);
        if error_code(res).await == "totp_invalid" {
            checked += 1;
        }
    }
    assert!((1..=5).contains(&checked), "{checked} codes were checked");
}

#[tokio::test]
async fn a_recovery_code_signs_in_once() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let on = turn_on(&server, &cookie).await;
    let recovery = &on.recovery_codes[3];

    let res = sign_in_with(recovery).send(&server).await;
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = cookie_pair(&res);
    assert_eq!(status(&server, &cookie).await.recovery_codes_left, 9);

    let res = sign_in_with(recovery).send(&server).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(error_code(res).await, "totp_invalid");
    assert_eq!(status(&server, &cookie).await.recovery_codes_left, 9);
}

/// With a stolen session alone, nobody can turn the second step off.
#[tokio::test]
async fn turning_it_off_needs_the_password_and_a_code() {
    let server = server().await;
    let cookie = active_session(&server).await;
    let on = turn_on(&server, &cookie).await;
    let disable = |password: &str, code: &str| {
        call(Method::DELETE, ROUTE)
            .cookie(&on.cookie)
            .body(json!({"current_password": password, "code": code}))
    };

    let res = disable("not the password", &code(&on.secret, 1))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(res).await, "wrong_password");

    let res = disable(NEW_PASSWORD, &wrong_code(&on.secret))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(res).await, "totp_invalid");
    assert!(status(&server, &on.cookie).await.enabled);

    let res = disable(NEW_PASSWORD, &code(&on.secret, 1))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(!status(&server, &on.cookie).await.enabled);
    let saved = std::fs::read_to_string(server.dir.path().join("credentials.json")).unwrap();
    assert!(!saved.contains("totp"));

    // The password alone signs in again.
    sign_in(&server, NEW_PASSWORD).await;
    let res = disable(NEW_PASSWORD, "123456").send(&server).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(error_code(res).await, "totp_not_on");
}

/// `rackdeskd reset-password` is the way back in after a lost phone. It
/// writes the file while the server runs.
#[tokio::test]
async fn a_reset_on_disk_turns_the_second_step_off_in_the_running_server() {
    let server = server().await;
    let cookie = active_session(&server).await;
    turn_on(&server, &cookie).await;

    let store = rd_auth::CredentialStore::new(server.dir.path());
    let (_, password) = store.reset().unwrap();
    let res = sign_in_call(&password.0).send(&server).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_audit_log_holds_the_actions_and_no_secret() {
    let server = server().await;
    let cookie = active_session(&server).await;
    call(Method::POST, SETUP)
        .cookie(&cookie)
        .body(json!({"current_password": "not the password"}))
        .send(&server)
        .await;
    let on = turn_on(&server, &cookie).await;
    let wrong = wrong_code(&on.secret);
    sign_in_call(NEW_PASSWORD).send(&server).await;
    sign_in_with(&wrong).send(&server).await;
    let recovery = &on.recovery_codes[0];
    let res = sign_in_with(recovery).send(&server).await;
    let cookie = cookie_pair(&res);
    let last = code(&on.secret, 1);
    let res = call(Method::DELETE, ROUTE)
        .cookie(&cookie)
        .body(json!({"current_password": NEW_PASSWORD, "code": last}))
        .send(&server)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let log = std::fs::read_to_string(server.dir.path().join("audit.log")).unwrap();
    for wanted in [
        r#""action":"account.totp.setup""#,
        r#""action":"account.totp.enable""#,
        r#""action":"account.totp.disable""#,
        "totp_required",
        "totp_invalid",
        "recovery_code",
    ] {
        assert!(log.contains(wanted), "{wanted} is not in: {log}");
    }
    let bare = recovery.replace('-', "");
    for secret in [&on.secret, &wrong, &last, recovery, &bare] {
        assert!(!log.contains(secret.as_str()), "a secret is in: {log}");
    }
}
