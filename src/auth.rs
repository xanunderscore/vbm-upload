use axum::extract::{FromRequestParts, Query, State};
use axum::response::Redirect;
use axum_extra::routing::TypedPath;
use oauth2::basic::BasicClient;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse, TokenUrl,
};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;

use crate::AppState;
use crate::error::VbmError;

#[derive(Debug, Deserialize, Serialize)]
pub struct LoggedInUser(pub String);

impl FromRequestParts<AppState> for LoggedInUser {
    type Rejection = VbmError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if !state.enforce_auth {
            return Ok(Self("anyone".into()));
        }

        let session = Session::from_request_parts(parts, state).await?;
        match session.get::<LoggedInUser>("user").await {
            Ok(Some(l)) => {
                if state.known_users.users.contains(&l.0) {
                    Ok(l)
                } else {
                    Err(VbmError::Forbidden)
                }
            }
            _ => Err(VbmError::Unauthorized),
        }
    }
}

#[derive(TypedPath, Deserialize)]
#[typed_path("/login")]
pub struct Login;

pub async fn login(_: Login, State(app): State<AppState>) -> Redirect {
    let client = get_client();
    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();

    let (auth_url, csrf_token) = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("openid".into()))
        .add_scope(Scope::new("identify".into()))
        .set_pkce_challenge(pkce_challenge)
        .url();

    {
        app.auth
            .lock()
            .await
            .insert(csrf_token.into_secret(), pkce_verifier);
    }

    Redirect::temporary(&auth_url.to_string())
}

#[derive(Debug, Deserialize)]
pub struct AuthFields {
    pub code: AuthorizationCode,
    pub state: CsrfToken,
}

#[derive(Debug, Deserialize)]
struct DiscordWhoami {
    pub username: String,
}

#[derive(TypedPath, Deserialize)]
#[typed_path("/oauth2/callback")]
pub struct AuthCallback;

pub async fn callback(
    _: AuthCallback,
    Query(fields): Query<AuthFields>,
    State(app): State<AppState>,
    session: Session,
) -> crate::error::Result<Redirect> {
    let pkce: PkceCodeVerifier;

    {
        let mut auth = app.auth.lock().await;
        let Some(tok) = auth.remove(fields.state.secret()) else {
            return Err(crate::error::VbmError::Unauthorized);
        };
        pkce = tok;
    }

    let result = get_client()
        .exchange_code(fields.code.clone())
        .set_pkce_verifier(pkce)
        .request_async(&app.http)
        .await?;

    let whoami = app
        .http
        .get("https://discord.com/api/v10/users/@me")
        .bearer_auth(result.access_token().secret())
        .send()
        .await
        .and_then(|x| x.error_for_status())?;

    let body = whoami.text().await?;

    let obj = serde_json::from_str::<DiscordWhoami>(&body)?;

    info!(
        "user was already {:?}",
        session.get::<LoggedInUser>("user").await?
    );

    session.insert("user", LoggedInUser(obj.username)).await?;

    info!(
        "user was set to {:?}",
        session.get::<LoggedInUser>("user").await?
    );

    Ok(Redirect::to("/"))
}

fn get_client()
-> BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet> {
    BasicClient::new(ClientId::new(
        std::env::var("OID_CLIENT_ID").expect("OID_CLIENT_ID not set"),
    ))
    .set_client_secret(ClientSecret::new(
        std::env::var("OID_CLIENT_SECRET").expect("OID_CLIENT_SECRET not set"),
    ))
    .set_auth_uri(AuthUrl::new("https://discord.com/oauth2/authorize".into()).unwrap())
    .set_token_uri(TokenUrl::new("https://discord.com/api/oauth2/token".into()).unwrap())
    .set_redirect_uri(
        RedirectUrl::new(std::env::var("OID_REDIRECT").expect("OID_REDIRECT not set")).unwrap(),
    )
}
