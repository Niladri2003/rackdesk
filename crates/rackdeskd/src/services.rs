//! The services API: the systemd service units of the server, read only.
//!
//! `rd_services` runs `systemctl` and checks the unit name of a request.
//! Nothing here changes a service (docs/security/SECURITY.md, V1).

use crate::error::ApiErr;
use crate::state::AppState;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use rd_api::{ServiceDetails, ServiceList};
use rd_services::{ServicesError, Source};
use serde::Deserialize;

impl From<ServicesError> for ApiErr {
    fn from(e: ServicesError) -> Self {
        let status = match &e {
            ServicesError::InvalidName => StatusCode::BAD_REQUEST,
            ServicesError::NotFound => StatusCode::NOT_FOUND,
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
