use axum::Json;
use axum::extract::{Query, State};
use axum_extra::routing::TypedPath;
use maud::{DOCTYPE, Markup, PreEscaped, html};
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::error::Result;
use crate::util::{FilterCategory, job_name};
use crate::v2::list::BOOT;

const PAGE_DEFAULT: i64 = 200;
const PAGE_MAX: i64 = 1000;

#[derive(Debug, Serialize)]
pub struct Replay {
    pub id: i32,
    /// the replay's uuid, as stored in replay.path; the log is at /raw/{uuid}
    pub uuid: String,
    /// recorder's job abbreviation (WAR, BLM...) and level, when the classifier found them
    pub job: Option<&'static str>,
    pub level: Option<i16>,
    pub territories: Vec<i32>,
    pub cfcs: Vec<i32>,
    pub oids: Vec<i32>,
    pub nameids: Vec<i32>,
}

#[derive(Debug, Serialize)]
pub struct ReplayPage {
    pub replays: Vec<Replay>,
    /// pass as `before` to get the next page; absent on the last page
    pub next: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct PageParams {
    pub before: Option<i32>,
    pub limit: Option<i64>,
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/api/replays/{category}/{id}")]
pub struct ApiReplays {
    pub category: FilterCategory,
    pub id: i32,
}

/// Replays with one territory, cfc, enemy oid or enemy nameid, newest first.
/// The matching zip is /zip/{category}/{id}.
pub async fn replays(
    ApiReplays { category, id }: ApiReplays,
    _: LoggedInUser,
    Query(paging): Query<PageParams>,
    State(app): State<AppState>,
) -> Result<Json<ReplayPage>> {
    let mut tt: Option<i32> = None;
    let mut cfc: Option<i32> = None;
    let mut oid: Option<i32> = None;
    let mut nameid: Option<i32> = None;

    *match category {
        FilterCategory::Territory => &mut tt,
        FilterCategory::CFC => &mut cfc,
        FilterCategory::OID => &mut oid,
        FilterCategory::NameID => &mut nameid,
    } = Some(id);

    let limit = paging.limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX);

    let rows = sqlx::query!(
        r#"SELECT r.id, r.path, r.player_class, r.player_level,
            array(SELECT DISTINCT t.territory FROM replay_territory t WHERE t.replay_id = r.id ORDER BY 1) AS "territories!",
            array(SELECT DISTINCT c.cfc FROM replay_cfc c WHERE c.replay_id = r.id ORDER BY 1) AS "cfcs!",
            array(SELECT DISTINCT a.oid FROM replay_actor a WHERE a.replay_id = r.id ORDER BY 1) AS "oids!",
            array(SELECT DISTINCT a.nameid FROM replay_actor a WHERE a.replay_id = r.id ORDER BY 1) AS "nameids!"
        FROM replay r
        WHERE ($1::int IS NULL OR EXISTS (SELECT 1 FROM replay_territory t WHERE t.replay_id = r.id AND t.territory = $1))
          AND ($2::int IS NULL OR EXISTS (SELECT 1 FROM replay_cfc c WHERE c.replay_id = r.id AND c.cfc = $2))
          AND ($3::int IS NULL OR EXISTS (SELECT 1 FROM replay_actor a WHERE a.replay_id = r.id AND a.oid = $3))
          AND ($4::int IS NULL OR EXISTS (SELECT 1 FROM replay_actor a WHERE a.replay_id = r.id AND a.nameid = $4))
          AND ($5::int IS NULL OR r.id < $5)
        ORDER BY r.id DESC
        LIMIT $6"#,
        tt,
        cfc,
        oid,
        nameid,
        paging.before,
        limit,
    )
    .fetch_all(&app.db)
    .await?;

    let replays: Vec<Replay> = rows
        .into_iter()
        .map(|r| Replay {
            id: r.id,
            uuid: r.path,
            job: r.player_class.and_then(job_name),
            level: r.player_level,
            territories: r.territories,
            cfcs: r.cfcs,
            oids: r.oids,
            nameids: r.nameids,
        })
        .collect();

    let next = (replays.len() as i64 == limit)
        .then(|| replays.last().map(|r| r.id))
        .flatten();
    Ok(Json(ReplayPage { replays, next }))
}

#[derive(Debug, Serialize)]
pub struct Count {
    pub id: i32,
    pub count: i64,
}

/// Everything the search box can match on, with how many replays have each value. Names are not stored, the page looks
/// them up itself.
#[derive(Debug, Serialize)]
pub struct Facets {
    pub total: i64,
    pub cfcs: Vec<Count>,
    pub territories: Vec<Count>,
    pub nameids: Vec<Count>,
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/api/facets")]
pub struct ApiFacets;

pub async fn facets(_: ApiFacets, _: LoggedInUser, State(app): State<AppState>) -> Result<Json<Facets>> {
    let total = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!" FROM replay"#)
        .fetch_one(&app.db)
        .await?;

    let cfcs = sqlx::query_as!(
        Count,
        r#"SELECT cfc AS id, COUNT(DISTINCT replay_id) AS "count!" FROM replay_cfc GROUP BY cfc ORDER BY cfc"#
    )
    .fetch_all(&app.db)
    .await?;

    let territories = sqlx::query_as!(
        Count,
        r#"SELECT territory AS id, COUNT(DISTINCT replay_id) AS "count!" FROM replay_territory GROUP BY territory ORDER BY territory"#
    )
    .fetch_all(&app.db)
    .await?;

    let nameids = sqlx::query_as!(
        Count,
        r#"SELECT nameid AS id, COUNT(DISTINCT replay_id) AS "count!" FROM replay_actor GROUP BY nameid ORDER BY nameid"#
    )
    .fetch_all(&app.db)
    .await?;

    Ok(Json(Facets {
        total,
        cfcs,
        territories,
        nameids,
    }))
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/search")]
pub struct SearchPage;

/// The Fancy view; all of it is drawn by static/search.js from the JSON routes above.
pub async fn page(_: SearchPage, _: LoggedInUser) -> Markup {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { "vbm-upload search" }
                script { (PreEscaped(BOOT)) }
                style type="text/css" { (PreEscaped(include_str!("../../static/style.css"))) }
                script src="/static/theme.js" defer {}
                script src="/static/quality.js" defer {}
                script src="/static/search.js" defer {}
            }
            body.search {
                nav.top {
                    a href="/" { "vbm-upload" }
                    a href="/v1/list" { "v1 folders" }
                }
                main #app {
                    noscript { "The search page needs JavaScript." }
                }
            }
        }
    }
}
