use actix_web::HttpResponse;
use actix_web::web::Data;
use actix_web::{HttpRequest, get};
use maud::{DOCTYPE, Markup, html};
use serde::Deserialize;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::stream::ByteStreamStream;
use crate::util::RefstrExt as _;

#[derive(Debug, Deserialize)]
pub struct ListParams {
    pub token: Option<String>,
}

fn webpage(body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                title { "vbm-upload" }
                style type="text/css" { (include_str!("../static/style.css")) }
                script src="/static/amixan-browser.user.js" defer {}
                script src="/static/listing-browser.js" defer {}
            }
            body {
                h1 { a href="/list/" { "vbm-upload" } }
                (body)
            }
        }
    }
}

#[get("/list/{path:.*}")]
pub async fn list(
    req: HttpRequest,
    _: LoggedInUser,
    path: actix_web::web::Path<(String,)>,
    cont: actix_web::web::Query<ListParams>,
    d: Data<AppState>,
) -> actix_web::Result<Markup> {
    let path = Some(path.into_inner().0).filter(|p| p.len() > 0);
    let prefix = path.as_deref();

    let response =
        d.s3.list_objects_v2()
            .bucket("vbm-upload")
            .delimiter("/")
            .set_prefix(prefix.map(|x| x.to_string()))
            .set_continuation_token(cont.token.clone())
            .send()
            .await
            .map_err(|e| actix_web::error::ErrorBadRequest(e))?;

    let next = response.next_continuation_token().map(|n| {
        let mut u = req.full_url();
        u.query_pairs_mut().clear().append_pair("token", n);
        u
    });

    Ok(webpage(html! {
        @if let Some(sub) = prefix {
            p {
                (sub) " (" (response.contents().len()) " items) "
                a href=(req.url_for("zip", [sub])?) { "[download all]" }
            }
        }

        ul {
            @for pref in response.common_prefixes() {
                @if let Some(p) = pref.prefix() {
                    li {
                        a href=(req.url_for("list", [p])?) {
                            (p.try_strip_prefix_m(prefix))
                        }
                    }
                }
            }

            @for item in response.contents() {
                @if let Some(k) = item.key() {
                    li {
                        a href=(req.url_for("raw", [k])?) {
                            (k.try_strip_prefix_m(prefix))
                        }
                        " " (item.size().unwrap_or(0)) " bytes"
                    }
                }
            }
        }

        @if let Some(n) = next {
            a href=(n) { "next page" }
        }
    }))
}

#[get("/raw/{path:.+}")]
async fn raw(
    _: LoggedInUser,
    path: actix_web::web::Path<(String,)>,
    client: Data<AppState>,
) -> actix_web::Result<HttpResponse> {
    let path = path.into_inner().0;
    if path.is_empty() {
        return Err(actix_web::error::ErrorNotFound("not found"));
    };

    let obj = client
        .s3
        .get_object()
        .bucket("vbm-upload")
        .key(path)
        .send()
        .await
        .map_err(|e| actix_web::error::ErrorNotFound(e))?;

    Ok(HttpResponse::Ok().streaming(ByteStreamStream::new(obj.body)))
}
