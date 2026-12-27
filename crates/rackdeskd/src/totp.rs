//! The routes that turn the second step of the sign-in on and off.
//!
//! The sign-in itself checks the code in `auth::sign_in`. The code logic is
//! in `rd_auth::totp`. The rules come from docs/security/SECURITY.md, rows
//! A10 to A14.
//!
//! Turning it on takes 2 requests. `setup` checks the password and makes a
//! secret, which stays in memory. `enable` checks the first code and only
//! then saves the secret. So a setup that is not finished changes nothing.

use crate::audit::Actor;
use crate::auth::{new_session_cookie, unix_now};
use crate::error::ApiErr;
use crate::state::AppState;
use axum::extract::rejection::JsonRejection;
use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rd_api::{
    TotpDisableRequest, TotpEnableRequest, TotpEnabled, TotpSetup, TotpSetupRequest, TotpStatus,
};
use rd_auth::totp;
use std::time::Instant;

/// The name an authenticator app shows for the account.
const ISSUER: &str = "RackDesk";

fn already_on() -> ApiErr {
    ApiErr::new(
        StatusCode::CONFLICT,
        "totp_already_on",
        "Two-step sign-in is on already.",
    )
}

fn not_on() -> ApiErr {
    ApiErr::new(
        StatusCode::CONFLICT,
        "totp_not_on",
        "Two-step sign-in is not on.",
    )
}

/// Asks for the password again: with a stolen session alone, nobody can add
/// their own device or remove the second step. Wrong guesses count like
/// failed sign-ins.
async fn check_password(
    state: &AppState,
    actor: &Actor,
    action: &str,
    password: String,
    hash: String,
    now: Instant,
) -> Result<(), ApiErr> {
    let ip = actor.ip.to_string();
    state
        .ip_limiter()
        .check(&ip, now)
        .map_err(ApiErr::rate_limited)?;
    // Counted before the check and cleared after a correct password, as in
    // `auth::sign_in`.
    state.ip_limiter().failure(&ip, now);
    if !state.verify_password(password, Some(hash)).await? {
        tracing::warn!(%ip, "wrong current password on a change of the two-step sign-in");
        state
            .audit()
            .record(actor, action, "", Err("wrong_password"));
        return Err(ApiErr::new(
            StatusCode::FORBIDDEN,
            "wrong_password",
            "The current password is wrong.",
        ));
    }
    state.ip_limiter().success(&ip);
    Ok(())
}

/// Checks the limit on wrong codes and counts this attempt. The caller
/// clears the count after a right code.
fn count_code_attempt(
    state: &AppState,
    actor: &Actor,
    action: &str,
    now: Instant,
) -> Result<(), ApiErr> {
    if let Err(wait) = state.totp_limiter().check(&actor.username, now) {
        state.audit().record(actor, action, "", Err("rate_limited"));
        return Err(ApiErr::rate_limited(wait));
    }
    state.totp_limiter().failure(&actor.username, now);
    Ok(())
}

/// `GET /api/v1/account/totp`
pub async fn status(State(state): State<AppState>) -> Result<Json<TotpStatus>, ApiErr> {
    let creds = state.credentials().await?;
    Ok(Json(TotpStatus {
        enabled: creds.totp.is_some(),
        recovery_codes_left: creds
            .totp
            .map_or(0, |t| u8::try_from(t.recovery.len()).unwrap_or(u8::MAX)),
    }))
}

/// `POST /api/v1/account/totp/setup`
pub async fn setup(
    State(state): State<AppState>,
    Extension(actor): Extension<Actor>,
    body: Result<Json<TotpSetupRequest>, JsonRejection>,
) -> Result<Json<TotpSetup>, ApiErr> {
    let Json(request) = body?;
    let now = Instant::now();
    let creds = state.credentials().await?;
    if creds.totp.is_some() {
        return Err(already_on());
    }
    check_password(
        &state,
        &actor,
        "account.totp.setup",
        request.current_password,
        creds.password_hash,
        now,
    )
    .await?;

    let secret = totp::generate_secret().map_err(ApiErr::internal)?;
    state.start_totp_setup(&actor.session, &secret, now);
    let account = format!("{}@{}", creds.username, crate::hostname());
    Ok(Json(TotpSetup {
        uri: totp::otpauth_uri(ISSUER, &account, &secret),
        secret,
        server_time: unix_now(),
    }))
}

/// `POST /api/v1/account/totp/enable`
pub async fn enable(
    State(state): State<AppState>,
    Extension(actor): Extension<Actor>,
    body: Result<Json<TotpEnableRequest>, JsonRejection>,
) -> Result<Response, ApiErr> {
    const ACTION: &str = "account.totp.enable";
    let Json(request) = body?;
    if request.code.len() > totp::MAX_CODE_LEN {
        return Err(ApiErr::bad_request("The code is too long."));
    }
    let now = Instant::now();
    let creds = state.credentials().await?;
    if creds.totp.is_some() {
        return Err(already_on());
    }
    let Some(secret) = state.totp_setup(&actor.session, now) else {
        return Err(ApiErr::new(
            StatusCode::CONFLICT,
            "totp_setup_expired",
            "The setup was not started or is too old. Start it again.",
        ));
    };

    count_code_attempt(&state, &actor, ACTION, now)?;
    let Some(recovery_codes) = state.enable_totp(secret, &request.code, unix_now()).await? else {
        state
            .audit()
            .record(&actor, ACTION, "", Err("totp_invalid"));
        return Err(ApiErr::totp_invalid(StatusCode::FORBIDDEN));
    };
    state.totp_limiter().success(&actor.username);
    state.end_totp_setup();

    // Every session of the account ends, on every device, as after a
    // password change: a session that was stolen before does not outlive
    // this. This browser gets a new one.
    state.sessions().revoke_user(&actor.username);
    state.sessions().revoke(&actor.session);
    state.terminals().stop(None);
    let id = state
        .sessions()
        .create(&creds.username, now)
        .map_err(ApiErr::internal)?;
    tracing::info!(ip = %actor.ip, "two-step sign-in turned on");
    state.audit().record(&actor, ACTION, "", Ok(()));
    let cookie = new_session_cookie(&state, &id);
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(TotpEnabled { recovery_codes }),
    )
        .into_response())
}

/// `DELETE /api/v1/account/totp`
///
/// Needs the password and a code. The sessions stay signed in.
pub async fn disable(
    State(state): State<AppState>,
    Extension(actor): Extension<Actor>,
    body: Result<Json<TotpDisableRequest>, JsonRejection>,
) -> Result<StatusCode, ApiErr> {
    const ACTION: &str = "account.totp.disable";
    let Json(request) = body?;
    if request.code.len() > totp::MAX_CODE_LEN {
        return Err(ApiErr::bad_request("The code is too long."));
    }
    let now = Instant::now();
    let creds = state.credentials().await?;
    if creds.totp.is_none() {
        return Err(not_on());
    }
    check_password(
        &state,
        &actor,
        ACTION,
        request.current_password,
        creds.password_hash,
        now,
    )
    .await?;

    count_code_attempt(&state, &actor, ACTION, now)?;
    if !state.disable_totp(&request.code, unix_now()).await? {
        state
            .audit()
            .record(&actor, ACTION, "", Err("totp_invalid"));
        return Err(ApiErr::totp_invalid(StatusCode::FORBIDDEN));
    }
    state.totp_limiter().success(&actor.username);
    tracing::info!(ip = %actor.ip, "two-step sign-in turned off");
    state.audit().record(&actor, ACTION, "", Ok(()));
    Ok(StatusCode::NO_CONTENT)
}
