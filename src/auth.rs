use std::future::Future;
use std::pin::Pin;

use actix_session::Session;
use actix_web::cookie::Key;
use actix_web::http::{StatusCode, header};
use actix_web::middleware::ErrorHandlerResponse;
use actix_web::web::{Data, Query, Redirect};
use actix_web::{FromRequest, Responder, error, get};
use oauth2::basic::BasicClient;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse, TokenUrl,
};
use serde::Deserialize;

use crate::AppState;

pub struct LoggedInUser {
    #[allow(dead_code)]
    pub username: String,
}

impl FromRequest for LoggedInUser {
    type Error = error::Error;

    type Future = Pin<Box<dyn Future<Output = Result<Self, Self::Error>>>>;

    #[cfg(debug_assertions)]
    fn from_request(_: &actix_web::HttpRequest, _: &mut actix_web::dev::Payload) -> Self::Future {
        Box::pin(async move {
            Ok(LoggedInUser {
                username: "placeholder".into(),
            })
        })
    }

    #[cfg(not(debug_assertions))]
    fn from_request(req: &actix_web::HttpRequest, _: &mut actix_web::dev::Payload) -> Self::Future {
        let req = req.clone();
        Box::pin(async move {
            let sess = Session::extract(&req).await.unwrap();
            if let Ok(Some(u)) = sess.get("user") {
                let appstate = <Data<AppState> as FromRequest>::extract(&req).await?;
                return if appstate.allowed_users.contains(&u) {
                    Ok(LoggedInUser { username: u })
                } else {
                    Err(error::ErrorForbidden("Unauthorized"))
                };
            }

            Err(error::ErrorUnauthorized("Unauthorized"))
        })
    }
}

#[get("/login")]
pub async fn login(data: Data<AppState>) -> impl Responder {
    let client = get_client();
    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();

    let (auth_url, csrf_token) = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("openid".into()))
        .add_scope(Scope::new("identify".into()))
        .set_pkce_challenge(pkce_challenge)
        .url();

    {
        data.auth
            .lock()
            .await
            .insert(csrf_token.into_secret(), pkce_verifier);
    }

    Redirect::to(auth_url.to_string()).temporary()
}

#[derive(Debug, Deserialize)]
struct AuthFields {
    pub code: AuthorizationCode,
    pub state: CsrfToken,
}

#[derive(Debug, Deserialize)]
struct DiscordWhoami {
    pub username: String,
}

#[get("/oauth2/callback")]
pub async fn callback(
    fields: Query<AuthFields>,
    data: Data<AppState>,
    session: Session,
) -> actix_web::Result<Redirect> {
    let pkce: PkceCodeVerifier;

    {
        let mut auth = data.auth.lock().await;
        let Some(tok) = auth.remove(fields.0.state.secret()) else {
            return Err(error::ErrorUnauthorized("Bad request"));
        };
        pkce = tok;
    }

    let result = get_client()
        .exchange_code(fields.code.clone())
        .set_pkce_verifier(pkce)
        .request_async(&data.http)
        .await
        .map_err(error::ErrorInternalServerError)?;

    let whoami = data
        .http
        .get("https://discord.com/api/v10/users/@me")
        .bearer_auth(result.access_token().secret())
        .send()
        .await
        .and_then(|x| x.error_for_status())
        .map_err(error::ErrorInternalServerError)?;

    let body = whoami
        .text()
        .await
        .map_err(error::ErrorInternalServerError)?;

    let obj =
        serde_json::from_str::<DiscordWhoami>(&body).map_err(error::ErrorInternalServerError)?;

    session.insert("user", obj.username)?;

    Ok(Redirect::to("/list/").see_other())
}

fn get_client()
-> BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet> {
    BasicClient::new(ClientId::new(std::env::var("OID_CLIENT_ID").unwrap()))
        .set_client_secret(ClientSecret::new(
            std::env::var("OID_CLIENT_SECRET").unwrap(),
        ))
        .set_auth_uri(AuthUrl::new("https://discord.com/oauth2/authorize".into()).unwrap())
        .set_token_uri(TokenUrl::new("https://discord.com/api/oauth2/token".into()).unwrap())
        .set_redirect_uri(
            RedirectUrl::new(
                std::env::var("OID_REDIRECT")
                    .unwrap_or_else(|_| "http://localhost:8080/oauth2/callback".into()),
            )
            .unwrap(),
        )
}

pub fn login_redirect<B>(
    mut res: actix_web::dev::ServiceResponse<B>,
) -> actix_web::Result<ErrorHandlerResponse<B>> {
    *res.response_mut().status_mut() = StatusCode::TEMPORARY_REDIRECT;
    res.response_mut()
        .headers_mut()
        .insert(header::LOCATION, header::HeaderValue::from_static("/login"));

    Ok(ErrorHandlerResponse::Response(res.map_into_left_body()))
}

pub fn generate_key() -> std::io::Result<Key> {
    let file = std::env::var("SESSION_KEY").unwrap_or_else(|_| "session.key".into());

    if let Some(dirname) = std::path::Path::new(&file).parent() {
        std::fs::create_dir_all(dirname)?;
    }

    if let Ok(bytes) = std::fs::read(&file) {
        return Ok(Key::from(&bytes));
    }

    let k = Key::generate();

    std::fs::write(file, &k.master())?;
    Ok(k)
}

#[cfg(debug_assertions)]
pub fn initialize_dev() -> std::io::Result<()> {
    for entry in std::fs::read_dir("secrets")? {
        use std::io::{BufRead, BufReader};

        let path = entry?.path();
        let file = BufReader::new(std::fs::File::open(&path)?);

        for line in file.lines() {
            let line = line?;
            let parts = line.splitn(2, '=').collect::<Vec<_>>();
            match parts.as_slice() {
                [name, value] => unsafe { std::env::set_var(name, value) },
                _ => warn!("invalid env var in {}", path.display()),
            }
        }
    }

    Ok(())
}
