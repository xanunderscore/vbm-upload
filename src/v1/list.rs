use actix_web::web::Data;
use actix_web::{HttpRequest, HttpResponse, get};
use maud::{DOCTYPE, Markup, html};
use serde::Deserialize;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::error::Result;
use crate::stream::ByteStreamStream;
use crate::util::{Http404Ext, OptionExt, RefstrExt as _, SdkGetExt};

#[derive(Debug, Deserialize)]
pub struct ListParams {
    pub token: Option<String>,
}

pub fn webpage(body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                title { "vbm-upload" }
                style type="text/css" { (include_str!("../../static/style.css")) }
                script src="/static/amixan-browser.user.js" defer {}
                script src="/static/listing-browser.js" defer {}
                script src="/static/inline.js" defer {}
            }
            body {
                h1 { a href="/" { "vbm-upload" } }
                (body)
            }
        }
    }
}

#[get("/list/{path:.*}", name = "v1/list")]
pub async fn list(
    req: HttpRequest,
    _: LoggedInUser,
    path: actix_web::web::Path<(String,)>,
    cont: actix_web::web::Query<ListParams>,
    app: Data<AppState>,
) -> Result<Markup> {
    let path = Some(path.into_inner().0).filter(|p| p.len() > 0);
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

    let next = response.next_continuation_token().map(|n| {
        let mut u = req.full_url();
        u.query_pairs_mut().clear().append_pair("token", n);
        u
    });

    Ok(webpage(html! {
        @if let Some(sub) = prefix {
            p {
                (sub) " (" (response.contents().len()) " items) "
                a href=(req.url_for("v1/zip", [sub])?) { "[download all]" }
            }
        }

        ul {
            @for pref in response.common_prefixes() {
                @if let Some(p) = pref.prefix() {
                    li {
                        a href=(req.url_for("v1/list", [p])?) {
                            (p.try_strip_prefix_m(prefix))
                        }
                    }
                }
            }

            @for item in response.contents() {
                @if let Some(k) = item.key() {
                    li {
                        a href=(req.url_for("v1/raw", [k])?) {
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

#[get("/raw/{path:.+}", name = "v1/raw")]
async fn raw(
    _: LoggedInUser,
    path: actix_web::web::Path<(String,)>,
    app: Data<AppState>,
) -> Result<HttpResponse> {
    let path = path.into_inner().0.filter_404(|p| !p.is_empty())?;

    let obj = app
        .s3
        .get_object()
        .bucket(&app.bucket_name)
        .key(path)
        .send()
        .await
        .optional()?
        .or_404()?;

    Ok(HttpResponse::Ok().streaming(ByteStreamStream::new(obj.body)))
}
