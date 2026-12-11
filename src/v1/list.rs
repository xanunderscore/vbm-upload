use axum::body::Body;
use axum::extract::{Query, State};
use axum::response::Response;
use axum_extra::routing::TypedPath;
use maud::{Markup, html};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::error::Result;
use crate::stream::ByteStreamStream;
use crate::util::{OptionExt, RefstrExt as _, SdkGetExt};
use crate::v1::zip::ZipV1;
use crate::v2::list::webpage_v1;

#[derive(Deserialize, TypedPath)]
#[typed_path("/v1/list/{path}")]
pub struct ListV1 {
    path: String,
}

impl<'a> From<&'a str> for ListV1 {
    fn from(value: &'a str) -> Self {
        Self {
            path: value.to_string(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ListParams {
    pub token: Option<String>,
}

pub async fn list(
    ListV1 { path }: ListV1,
    _: LoggedInUser,
    Query(cont): Query<ListParams>,
    State(app): State<AppState>,
) -> Result<Markup> {
    let path = Some(path).filter(|p| p.len() > 0);
    let prefix = path.as_deref();

    let response = app
        .s3
        .list_objects_v2()
        .bucket(&app.bucket_name)
        .delimiter("/")
        .set_prefix(prefix.map(|x| x.to_string()))
        .set_continuation_token(cont.token.clone())
        .send()
        .await?;

    Ok(webpage_v1(html! {
        @if let Some(sub) = prefix {
            p {
                (sub) " (" (response.contents().len()) " items) "
                a href=(ZipV1::from(sub)) { "[download all]" }
            }
        }

        ul {
            @for pref in response.common_prefixes() {
                @if let Some(p) = pref.prefix() {
                    li {
                        a href=(ListV1::from(p)) {
                            (p.try_strip_prefix_m(prefix))
                        }
                    }
                }
            }

            @for item in response.contents() {
                @if let Some(k) = item.key() {
                    li {
                        a href=(RawV1::from(k)) {
                            (k.try_strip_prefix_m(prefix))
                        }
                        " " (item.size().unwrap_or(0)) " bytes"
                    }
                }
            }
        }

        @if let Some(n) = response.next_continuation_token() {
            a href=(ListV1::from("").with_query_params(ListParams {
                token: Some(n.to_string())
            })) { "next page" }
        }
    }))
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/v1/raw/{*path}")]
pub struct RawV1 {
    path: String,
}

impl<'a> From<&'a str> for RawV1 {
    fn from(value: &'a str) -> Self {
        Self {
            path: value.to_string(),
        }
    }
}

pub async fn raw(
    RawV1 { path }: RawV1,
    _: LoggedInUser,
    State(app): State<AppState>,
) -> Result<Response> {
    if path.is_empty() {
        return Err(crate::error::VbmError::NotFound("path".into()));
    }

    let obj = app
        .s3
        .get_object()
        .bucket(&app.bucket_name)
        .key(path)
        .send()
        .await
        .optional()?
        .or_404()?;

    Ok(Response::new(Body::from_stream(ByteStreamStream::new(
        obj.body,
    ))))
}
