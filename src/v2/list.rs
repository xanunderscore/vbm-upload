use axum::{
    body::Body,
    extract::State,
    http::{HeaderValue, header::CONTENT_DISPOSITION},
    response::Response,
};
use axum_extra::routing::TypedPath;
use maud::{DOCTYPE, Markup, html};
use serde::Deserialize;

use crate::{
    AppState,
    auth::LoggedInUser,
    stream::ByteStreamStream,
    util::{FilterCategory, OptionExt as _, SdkGetExt as _},
    v2::zip::ZipV2,
};

fn webpage_impl(root: &'static str, body: Markup) -> Markup {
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
                h1 { a href=(root) { "vbm-upload" } }
                (body)
            }
        }
    }
}

pub fn webpage_v1(body: Markup) -> Markup {
    webpage_impl("/v1/list", body)
}

pub fn webpage(body: Markup) -> Markup {
    webpage_impl("/", body)
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/")]
pub struct ListV2;

#[axum::debug_handler]
pub async fn list(
    _: ListV2,
    _: LoggedInUser,
    State(app): State<AppState>,
) -> crate::error::Result<Markup> {
    let territories = sqlx::query!(
        r#"
        SELECT territory as "territory!", count(*) as "count!"
        FROM replay_territory
        GROUP BY territory
        ORDER BY "count!" DESC, territory ASC
        "#
    )
    .fetch_all(&app.db)
    .await?;
    let cfcs = sqlx::query!(
        r#"
        SELECT cfc as "cfc!", count(*) as "count!"
        FROM replay_cfc
        GROUP BY cfc
        ORDER BY "count!" DESC, cfc ASC
        "#
    )
    .fetch_all(&app.db)
    .await?;

    Ok(webpage(html! {
        h4 { "Territories" }
        ul {
            @for tt in territories {
                li {
                    span data-field="tt" data-value=(tt.territory) { (tt.territory) } " - " (tt.count) " rows "
                    a href=(ZipV2 { category: FilterCategory::Territory, id: tt.territory }) { "[download]" }
                }
            }
        }
        h4 { "CFCs" }
        ul {
            @for cfc in cfcs {
                li {
                    span data-field="cfc" data-value=(cfc.cfc) { (cfc.cfc) } " - " (cfc.count) " rows "
                    a href=(ZipV2 { category: FilterCategory::CFC, id: cfc.cfc }) { "[download]" }
                }
            }
        }
    }))
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/raw/{key}")]
pub struct GetRaw {
    key: String,
}

pub async fn raw(
    GetRaw { key }: GetRaw,
    _: LoggedInUser,
    app: State<AppState>,
) -> crate::error::Result<Response> {
    let obj = app
        .s3
        .get_object()
        .bucket(&app.bucket_name)
        .key(format!("blob/{key}.log"))
        .send()
        .await
        .optional()?
        .or_404()?;

    let mut resp = Response::new(Body::from_stream(ByteStreamStream::new(obj.body)));

    resp.headers_mut().insert(
        CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{key}.log\""))?,
    );

    Ok(resp)
}
