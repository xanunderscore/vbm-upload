#[macro_use]
extern crate log;

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::Request;
use axum::response::Redirect;
use axum::routing::get;
use axum::{Router, ServiceExt};
use axum_extra::routing::RouterExt;
use env_logger::Env;
use oauth2::PkceCodeVerifier;
use oauth2::reqwest::ClientBuilder;
use serde::Deserialize;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::Mutex;
use tower_http::normalize_path::NormalizePathLayer;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use tower_layer::Layer as _;
use tower_sessions::SessionManagerLayer;
use tower_sessions_file_store::FileSessionStorage;
use url::Url;

mod auth;
mod error;
mod replay;
mod stream;
mod util;
mod v1 {
    pub mod list;
    pub mod zip;
}
mod v2 {
    pub mod list;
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
    pub known_users: KnownUsers,
    pub enforce_auth: bool,
}

#[derive(Debug, Deserialize, Clone)]
struct KnownUsers {
    users: Arc<Vec<String>>,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    env_logger::init_from_env(Env::default().default_filter_or("info"));

    let url_txt =
        std::env::var("VBM_DATABASE_URL").unwrap_or_else(|_| "postgres://vbm@database/vbm".into());

    let mut url = Url::parse(&url_txt).expect("Failed to parse database URL");

    if let Ok(env) = std::env::var("POSTGRES_PASSWORD") {
        url.set_password(Some(env.as_str()))
            .expect("Failed to set password");
    }

    let url = PgConnectOptions::from_url(&url)
        .expect("parse failure!")
        .log_statements(log::LevelFilter::Debug);

    let db = PgPool::connect_with(url).await.expect("connect!");

    sqlx::migrate!().run(&db).await.expect("migration failure!");

    let config = aws_config::load_from_env().await;

    let client = aws_sdk_s3::Client::new(&config);

    let known_users = toml::from_str::<KnownUsers>(
        &std::fs::read_to_string("users.toml").expect("users.toml missing"),
    )
    .unwrap();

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
        enforce_auth: std::env::var("VBM_DISABLE_AUTH").is_err(),
    };

    if let Some(subcommand) = std::env::args().into_iter().nth(1) {
        if subcommand == "migrate" {
            tasks::v2_migrate(appstate).await.expect("migration failed");
            return Ok(());
        } else {
            panic!("unrecognized subcommand {subcommand:?}");
        }
    }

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
                .typed_get(v2::zip::zip),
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
        .layer(session_layer)
        .layer(TraceLayer::new_for_http())
        .with_state(appstate);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await?;

    axum::serve(
        listener,
        ServiceExt::<Request>::into_make_service(
            NormalizePathLayer::trim_trailing_slash().layer(app),
        ),
    )
    .await
}
