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
use tokio::sync::Mutex;

#[cfg(debug_assertions)]
use crate::auth::initialize_dev;
use crate::auth::{generate_key, login_redirect};

mod auth;
mod classifier;
mod error;
mod list;
mod stream;
mod upload;
mod util;
mod zip;

#[derive(Debug)]
struct AppState {
    pub s3: aws_sdk_s3::Client,
    pub auth: Mutex<HashMap<String, PkceCodeVerifier>>,
    pub http: oauth2::reqwest::Client,
    pub bucket_name: String,
    #[cfg_attr(debug_assertions, allow(dead_code))]
    pub allowed_users: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AllowedUsers {
    users: Vec<String>,
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    env_logger::init_from_env(Env::default().default_filter_or("info"));

    #[cfg(debug_assertions)]
    initialize_dev()?;

    let config = aws_config::load_from_env().await;

    let client = aws_sdk_s3::Client::new(&config);

    let users = toml::from_str::<AllowedUsers>(
        &std::fs::read_to_string("users.toml").expect("users.toml missing"),
    )
    .unwrap();

    let appstate = Data::new(AppState {
        s3: client,
        auth: Default::default(),
        http: ClientBuilder::new()
            .redirect(oauth2::reqwest::redirect::Policy::none())
            .build()
            .expect("http client init failure"),
        bucket_name: std::env::var("BUCKET_NAME").unwrap_or_else(|_| "vbm-upload-dev".to_string()),
        allowed_users: users.users,
    });

    let key = generate_key()?;

    HttpServer::new(move || {
        App::new()
            .service(auth::login)
            .service(auth::callback)
            .service(list::list)
            .service(list::raw)
            .service(zip::zip)
            .service(upload::upload)
            .service(web::redirect("/", "/list/"))
            .service(Files::new("/static", "./static"))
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
