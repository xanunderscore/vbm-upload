use axum::extract::State;
use axum_extra::routing::TypedPath;
use maud::{DOCTYPE, Markup, PreEscaped, html};
use serde::Deserialize;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::stream::ByteStreamExt;
use crate::util::{Attachment, FilterCategory, OptionExt as _, SdkGetExt as _};
use crate::v2::delete::DeleteV2;
use crate::v2::zip::ZipV2;

/// Runs before first paint: applies a saved light/dark choice so the other theme never flashes, and
/// sends a browser that picked the Fancy view from / to /search (static/quality.js).
pub const BOOT: &str = r#"try{var t=localStorage.getItem("vbm.theme");if(t==="light"||t==="dark")document.documentElement.dataset.theme=t;if(location.pathname==="/"&&localStorage.getItem("vbm.quality")==="fancy")location.replace("/search"+location.hash)}catch(e){}"#;

fn webpage_impl(root: &'static str, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                title { "vbm-upload" }
                script { (PreEscaped(BOOT)) }
                style type="text/css" { (PreEscaped(include_str!("../../static/style.css"))) }
                script src="/static/theme.js" defer {}
                script src="/static/quality.js" defer {}
                // script src="/static/amixan-browser.user.js" defer {}
                // script src="/static/listing-browser.js" defer {}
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

pub async fn list(_: ListV2, _: LoggedInUser, State(app): State<AppState>) -> crate::error::Result<Markup> {
    let territories = sqlx::query!(
        r#"
        SELECT territory, count(*) as "count!"
        FROM replay_territory
        GROUP BY territory
        ORDER BY "count!" DESC, territory ASC
        "#
    )
    .fetch_all(&app.db)
    .await?;
    let cfcs = sqlx::query!(
        r#"
        SELECT cfc, count(*) as "count!"
        FROM replay_cfc
        GROUP BY cfc
        ORDER BY "count!" DESC, cfc ASC
        "#
    )
    .fetch_all(&app.db)
    .await?;

    Ok(webpage(html! {
        h4 { "CFC" }
        ul {
            @for cfc in cfcs {
                li {
                    span data-field="cfc" data-value=(cfc.cfc) { (cfc.cfc) } " - " (cfc.count) " rows "
                    a href=(ZipV2 { category: FilterCategory::CFC, id: cfc.cfc }) { "[download]" }
                    form method="post" action=(DeleteV2 { category: FilterCategory::CFC, id: cfc.cfc }) {
                        button type="submit" { "[delete all]" }
                    }
                }
            }
        }
        h4 { "Territory" }
        ul {
            @for tt in territories {
                li {
                    span data-field="tt" data-value=(tt.territory) { (tt.territory) } " - " (tt.count) " rows "
                    a href=(ZipV2 { category: FilterCategory::Territory, id: tt.territory }) { "[download]" }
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

pub async fn raw(GetRaw { key }: GetRaw, _: LoggedInUser, app: State<AppState>) -> crate::error::Result<Attachment> {
    Ok(Attachment::new(
        format!("{key}.log"),
        app.s3
            .get_object()
            .bucket(&app.bucket_name)
            .key(format!("blob/{key}.log"))
            .send()
            .await
            .optional()?
            .or_404()?
            .body
            .into_stream(),
    ))
}
