#[macro_use]
extern crate log;

use std::collections::HashMap;

use actix_files::Files;
use actix_session::SessionMiddleware;
use actix_session::config::{CookieContentSecurity, PersistentSession, SessionLifecycle};
use actix_session::storage::CookieSessionStore;
use actix_web::http::StatusCode;
use actix_web::middleware::{ErrorHandlers, Logger};
use actix_web::web::{self, Data};
use actix_web::{App, HttpServer};
use env_logger::Env;
use oauth2::PkceCodeVerifier;
use oauth2::reqwest::ClientBuilder;
use serde::Deserialize;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, PgPool};
use tokio::sync::Mutex;
use url::Url;

use crate::auth::{generate_key, login_redirect};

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

#[derive(Debug)]
struct AppState {
    pub s3: aws_sdk_s3::Client,
    pub db: PgPool,
    pub auth: Mutex<HashMap<String, PkceCodeVerifier>>,
    pub http: oauth2::reqwest::Client,
    pub bucket_name: String,
    pub allowed_users: Vec<String>,
    pub enforce_auth: bool,
}

#[derive(Debug, Deserialize)]
struct AllowedUsers {
    users: Vec<String>,
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    env_logger::init_from_env(Env::default().default_filter_or("info"));

    let mut url = Url::parse("postgres://vbm@database/vbm").expect("Failed to parse database URL");

    if let Ok(env) = std::env::var("POSTGRES_PASSWORD") {
        url.set_password(Some(env.as_str()))
            .expect("Failed to set password");
    }

    let url = PgConnectOptions::from_url(&url)
        .expect("parse failure!")
        .log_statements(log::LevelFilter::Info);

    let db = PgPool::connect_with(url).await.expect("connect!");

    sqlx::migrate!().run(&db).await.expect("migration failure!");

    let config = aws_config::load_from_env().await;

    let client = aws_sdk_s3::Client::new(&config);

    let users = toml::from_str::<AllowedUsers>(
        &std::fs::read_to_string("users.toml").expect("users.toml missing"),
    )
    .unwrap();

    let appstate = Data::new(AppState {
        s3: client,
        db,
        auth: Default::default(),
        http: ClientBuilder::new()
            .redirect(oauth2::reqwest::redirect::Policy::none())
            .build()
            .expect("http client init failure"),
        bucket_name: std::env::var("BUCKET_NAME").expect("BUCKET_NAME not set"),
        allowed_users: users.users,
        enforce_auth: std::env::var("VBM_DISABLE_AUTH").is_err(),
    });

    let key = generate_key()?;

    HttpServer::new(move || {
        App::new()
            .service(auth::login)
            .service(auth::callback)
            .service(Files::new("/static", "./static"))
            .service(
                web::scope("/v1")
                    .service(v1::list::list)
                    .service(v1::list::raw)
                    .service(v1::zip::zip)
                    .service(web::redirect("/", "list/")),
            )
            .service(
                web::scope("")
                    .service(v2::upload::post_upload)
                    .service(v2::upload::put_upload)
                    .service(v2::list::list)
                    .service(v2::list::view)
                    .service(v2::list::raw)
                    .service(v2::zip::zip),
            )
            .app_data(Data::clone(&appstate))
            .wrap(
                SessionMiddleware::builder(CookieSessionStore::default(), key.clone())
                    .session_lifecycle(SessionLifecycle::PersistentSession(
                        PersistentSession::default(),
                    ))
                    .cookie_secure(false)
                    .cookie_content_security(CookieContentSecurity::Private)
                    .cookie_http_only(true)
                    .build(),
            )
            .wrap(ErrorHandlers::new().handler(StatusCode::UNAUTHORIZED, login_redirect))
            .wrap(Logger::default())
    })
    .bind(("0.0.0.0", 8080))?
    .run()
    .await
}
