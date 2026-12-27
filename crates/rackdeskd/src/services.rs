//! The services API: the systemd service units of the server.
//!
//! Reading: `rd_services` runs `systemctl` as the user of the server
//! (docs/security/SECURITY.md, V1).
//!
//! Actions (start, stop, restart, enable, disable) need root. The server
//! sends them to the root program and records each one in the audit log
//! (V2). Without the root program they are refused.

use crate::audit::Actor;
use crate::error::ApiErr;
use crate::root::no_root;
use crate::state::AppState;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Extension, Query, State};
use axum::http::StatusCode;
use axum::Json;
use rd_api::{ServiceAction, ServiceActionRequest, ServiceDetails, ServiceList};
use rd_root_proto::Request;
use rd_services::{ServicesError, Source};
use serde::Deserialize;

impl From<ServicesError> for ApiErr {
    fn from(e: ServicesError) -> Self {
        let status = match &e {
            ServicesError::InvalidName => StatusCode::BAD_REQUEST,
            ServicesError::NotFound => StatusCode::NOT_FOUND,
            ServicesError::Protected => StatusCode::FORBIDDEN,
            ServicesError::ActionFailed(_) => StatusCode::CONFLICT,
            ServicesError::Unavailable(detail) => {
                // The detail can hold a path or an exit status. It stays in
                // the log.
                tracing::warn!(%detail, "could not read the services");
                StatusCode::SERVICE_UNAVAILABLE
            }
        };
        ApiErr::new(status, e.code(), e.to_string())
    }
}

/// Runs a read of the services off the async runtime. Only a few run at
/// once: each one starts a program.
async fn read<T, F>(state: &AppState, op: F) -> Result<T, ApiErr>
where
    T: Send + 'static,
    F: FnOnce(Source) -> Result<T, ServicesError> + Send + 'static,
{
    let _permit = state.services_permit().await?;
    let source = state.config().services;
    tokio::task::spawn_blocking(move || op(source))
        .await
        .map_err(ApiErr::internal)?
        .map_err(ApiErr::from)
}

/// `GET /api/v1/services`
pub async fn list(State(state): State<AppState>) -> Result<Json<ServiceList>, ApiErr> {
    let units = read(&state, Source::list).await?;
    Ok(Json(ServiceList {
        units,
        sample: state.config().services == Source::Sample,
        can_act: state.root().is_some(),
    }))
}

#[derive(Debug, Deserialize)]
pub struct UnitQuery {
    name: String,
}

/// `GET /api/v1/services/unit?name=nginx.service`
pub async fn unit(
    State(state): State<AppState>,
    query: Result<Query<UnitQuery>, QueryRejection>,
) -> Result<Json<ServiceDetails>, ApiErr> {
    let Query(q) = query?;
    // Checked here too, so a bad name is refused before it waits for a slot.
    rd_services::check_name(&q.name)?;
    Ok(Json(
        read(&state, move |source| source.details(&q.name)).await?,
    ))
}

/// `POST /api/v1/services/action`
///
/// The action is done by the root program. The request and its result are
/// written to the audit log, also when it is refused.
pub async fn action(
    State(state): State<AppState>,
    Extension(actor): Extension<Actor>,
    body: Result<Json<ServiceActionRequest>, JsonRejection>,
) -> Result<StatusCode, ApiErr> {
    let Json(req) = body?;
    let verb = match req.action {
        ServiceAction::Start => "start",
        ServiceAction::Stop => "stop",
        ServiceAction::Restart => "restart",
        ServiceAction::Enable => "enable",
        ServiceAction::Disable => "disable",
    };
    // The root program checks the request again. This check gives an answer
    // without a call to it, and keeps a bad name out of the audit log.
    rd_services::check_name(&req.name)?;
    let done = match rd_services::check_action(req.action, &req.name) {
        Err(e) => Err(ApiErr::from(e)),
        Ok(()) => match state.root() {
            Some(program) => program
                .call(Request::Service {
                    action: req.action,
                    name: req.name.clone(),
                })
                .await
                .map(|_| ()),
            None => Err(no_root()),
        },
    };
    let result = done.as_ref().map(|_| ()).map_err(ApiErr::code);
    state
        .audit()
        .record(&actor, &format!("root.service.{verb}"), &req.name, result);
    done.map(|()| StatusCode::NO_CONTENT)
}
