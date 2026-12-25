#[macro_use]
extern crate tracing;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::Request;
use axum::response::Redirect;
use axum::routing::get;
use axum::{Router, ServiceExt};
use axum_extra::routing::RouterExt;
use oauth2::PkceCodeVerifier;
use oauth2::reqwest::ClientBuilder;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::Mutex;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tower_http::normalize_path::NormalizePathLayer;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use tower_layer::Layer as _;
use tower_sessions::SessionManagerLayer;
use tower_sessions_file_store::FileSessionStorage;
use url::Url;

use crate::ignores::Ignores;

mod auth;
mod error;
mod ignores;
mod replay;
mod stream;
mod util;
mod v1 {
    pub mod list;
    pub mod zip;
}
mod v2 {
    pub mod delete;
    pub mod list;
    pub mod search;
    pub mod upload;
    pub mod zip;
}
mod tasks;

#[derive(Debug, Clone)]
struct AppState {
    pub s3: aws_sdk_s3::Client,
    pub db: PgPool,
    pub auth: Arc<Mutex<HashMap<String, PkceCodeVerifier>>>,
    pub http: oauth2::reqwest::Client,
    pub bucket_name: String,
    pub known_users: Arc<Vec<String>>,
    pub ignores: Arc<Ignores>,
    pub enforce_auth: bool,
}

async fn run_frontend(state: AppState, cancel: CancellationToken) -> crate::error::Result<()> {
    let session_layer = SessionManagerLayer::new(FileSessionStorage::new_in_folder(
        std::env::var("SESSION_DIR")
            .map(|d| Cow::Owned(PathBuf::from(d)))
            .unwrap_or(Cow::Borrowed(Path::new(".sessions"))),
    ))
    .with_secure(false)
    .with_same_site(tower_sessions::cookie::SameSite::Lax);

    let app = Router::new()
        .typed_get(auth::callback)
        .typed_get(auth::login)
        .merge(
            Router::new()
                .typed_post(v2::upload::post_upload)
                .typed_put(v2::upload::put_upload)
                .typed_get(v2::list::list)
                .typed_get(v2::list::raw)
                .typed_get(v2::zip::zip)
                .typed_get(v2::search::page)
                .typed_get(v2::search::replays)
                .typed_get(v2::search::facets)
                .typed_post(v2::delete::delete),
        )
        .merge(
            Router::new()
                .route("/v1", get(|| async { Redirect::permanent("/v1/list") }))
                .route(
                    "/v1/list",
                    get(|a, b, c| v1::list::list(crate::v1::list::ListV1::from(""), a, b, c)),
                )
                .typed_get(v1::list::list)
                .typed_get(v1::list::raw)
                .typed_get(v1::zip::zip),
        )
        .nest_service("/static", ServeDir::new("static"))
        .layer(TraceLayer::new_for_http())
        .layer(session_layer)
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;

    axum::serve(
        listener,
        ServiceExt::<Request>::into_make_service(NormalizePathLayer::trim_trailing_slash().layer(app)),
    )
    .with_graceful_shutdown(cancel.cancelled_owned())
    .await?;

    Ok(())
}

async fn run_tasks(state: AppState, cancel: CancellationToken) -> crate::error::Result<()> {
    loop {
        if let Err(e) = tasks::cleanup(&state, &cancel).await {
            error!("Worker panicked: {e:?}");
            return Ok(());
        }

        tokio::select! {
            _ = cancel.cancelled() => { return Ok(()) },
            _ = sleep(Duration::from_hours(1)) => {}
        }
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    tracing_subscriber::fmt::init();
    stable_eyre::install().unwrap();

    let enforce_auth = !matches!(std::env::var("VBM_DISABLE_AUTH").as_deref(), Ok("true"));
    let known_users = if enforce_auth {
        Arc::new(
            std::env::var("VBM_TRUSTED_USERS")
                .expect("VBM_TRUSTED_USERS must be set unless VBM_DISABLE_AUTH=true")
                .split(' ')
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
        )
    } else {
        warn!("VBM_DISABLE_AUTH is set - any client can access any endpoint");
        Default::default()
    };

    let mut url = Url::parse("postgres://vbm@database/vbm").expect("Failed to parse database URL");

    if let Ok(env) = std::env::var("POSTGRES_PASSWORD") {
        url.set_password(Some(env.as_str())).expect("Failed to set password");
    }

    let url = PgConnectOptions::from_url(&url)
        .expect("parse failure!")
        .log_statements(log::LevelFilter::Debug);

    let db = PgPool::connect_with(url).await.expect("connect!");

    sqlx::migrate!().run(&db).await.expect("migration failure!");

    let config = aws_config::load_from_env().await;

    let client = aws_sdk_s3::Client::new(&config);

    let ignores_txt = tokio::fs::read_to_string("ignorelist.toml").await?;

    let appstate = AppState {
        s3: client,
        db,
        auth: Default::default(),
        http: ClientBuilder::new()
            .redirect(oauth2::reqwest::redirect::Policy::none())
            .build()
            .expect("http client init failure"),
        bucket_name: std::env::var("BUCKET_NAME").expect("BUCKET_NAME not set"),
        known_users,
        ignores: Arc::new(toml::from_str(&ignores_txt).expect("parse error")),
        enforce_auth,
    };

    let tasks = TaskTracker::new();
    let cancel = CancellationToken::new();

    tasks.spawn(run_frontend(appstate.clone(), cancel.clone()));
    tasks.spawn(run_tasks(appstate, cancel.clone()));
    tasks.spawn(async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("unable to register SIGTERM handler");

        tokio::select! {
            _ = term.recv() => {
                debug!("received SIGTERM");
                cancel.cancel();
            }
            _ = tokio::signal::ctrl_c() => {
                debug!("received SIGINT");
                cancel.cancel();
            }
            _ = cancel.cancelled() => {}
        }
    });
    tasks.close();

    tasks.wait().await;

    Ok(())
}
