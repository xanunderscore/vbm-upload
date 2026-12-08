use std::collections::HashMap;

use actix_web::{get, web::Data};
use maud::{Markup, Render, html};
use oauth2::reqwest;
use url::Url;

use crate::{AppState, list::webpage, util::RenderExt as _};

struct ReplayWithMeta {
    path: String,
    territory: Vec<i32>,
    cfc: Vec<i32>,
    actor: Vec<serde_json::Value>,
}

#[get("/")]
pub async fn list(st: Data<AppState>) -> crate::error::Result<Markup> {
    let all = sqlx::query_as!(
        ReplayWithMeta,
        r#"SELECT replay.path,
            array(SELECT territory FROM replay_territory WHERE replay_id = replay.id) as "territory!",
            array(SELECT cfc FROM replay_cfc WHERE replay_id = replay.id) as "cfc!",
            array(SELECT json_array(oid, nameid) FROM replay_actor WHERE replay_id = replay.id) as "actor!"
        FROM replay"#
    )
    .fetch_all(&st.db)
    .await?;

    list_view(&st.http, all).await
}

async fn list_view(
    req: &reqwest::Client,
    items: Vec<ReplayWithMeta>,
) -> crate::error::Result<Markup> {
    Ok(webpage(html! {
        ul {
            @for r in items {
                li {
                    @let (t, c, n) = tokio::try_join!(
                        lookup_tt(req, &r.territory),
                        lookup_cfc(req, &r.cfc),
                        lookup_name(req, &r.actor)
                    )?;
                    p { (r.path) }
                    ul {
                        li { "Territories: " (t.interp(", ")) }
                        li { "CFCs: " (c.interp(", ")) }
                        li { "NPCs: " (n.interp(", ")) }
                    }
                }
            }
        }
    }))
}

async fn lookup_tt(d: &reqwest::Client, ids: &[i32]) -> crate::error::Result<Vec<TerritoryType>> {
    let mut url = Url::parse("https://v2.xivapi.com/api/sheet/TerritoryType").unwrap();
    url.query_pairs_mut()
        .append_pair("rows", &itertools::join(ids, ","))
        .append_pair("fields", "PlaceName");

    #[derive(serde_query::Deserialize, Debug)]
    struct TerritoryTypes {
        #[query(".rows")]
        values: Vec<TerritoryType>,
    }

    Ok(serde_json::from_str::<TerritoryTypes>(&d.get(url).send().await?.text().await?)?.values)
}

async fn lookup_cfc(d: &reqwest::Client, ids: &[i32]) -> crate::error::Result<Vec<CFC>> {
    let mut url = Url::parse("https://v2.xivapi.com/api/sheet/ContentFinderCondition").unwrap();
    url.query_pairs_mut()
        .append_pair("rows", &itertools::join(ids, ","))
        .append_pair("fields", "Name");

    #[derive(serde_query::Deserialize, Debug)]
    struct CFCs {
        #[query(".rows")]
        values: Vec<CFC>,
    }

    Ok(serde_json::from_str::<CFCs>(&d.get(url).send().await?.text().await?)?.values)
}

async fn lookup_name(
    d: &reqwest::Client,
    ids: &[serde_json::Value],
) -> crate::error::Result<Vec<Actor>> {
    let mut by_name: HashMap<u64, Actor> = Default::default();

    for item in ids {
        let arr = item.as_array().unwrap();
        by_name.insert(
            arr[1].as_u64().unwrap(),
            Actor {
                base_id: arr[0].as_u64().unwrap(),
                name: Default::default(),
            },
        );
    }

    let mut url = Url::parse("https://v2.xivapi.com/api/sheet/BNpcName").unwrap();
    url.query_pairs_mut()
        .append_pair("rows", &itertools::join(by_name.keys(), ","))
        .append_pair("fields", "Singular");

    #[derive(serde_query::Deserialize, Debug)]
    struct BNpcName {
        #[query(".row_id")]
        row: u64,
        #[query(".fields.Singular")]
        name: String,
    }

    #[derive(serde_query::Deserialize, Debug)]
    struct Names {
        #[query(".rows")]
        values: Vec<BNpcName>,
    }

    for name in serde_json::from_str::<Names>(&d.get(url).send().await?.text().await?)?.values {
        by_name.get_mut(&name.row).unwrap().name = name.name;
    }

    let mut v = by_name.into_values().collect::<Vec<_>>();

    v.sort_by_key(|v| v.base_id);

    Ok(v)
}

#[derive(serde_query::Deserialize, Debug)]
struct TerritoryType {
    #[query(".row_id")]
    row: i32,
    #[query(".fields.PlaceName.fields.Name")]
    name: String,
}

impl Render for TerritoryType {
    fn render(&self) -> Markup {
        html! { (self.row) " (" (&self.name) ")" }
    }
}

#[derive(serde_query::Deserialize, Debug)]
struct CFC {
    #[query(".row_id")]
    row: i32,
    #[query(".fields.Name")]
    name: String,
}

impl Render for CFC {
    fn render(&self) -> Markup {
        html! { (self.row) " (" (&self.name) ")" }
    }
}

struct Actor {
    base_id: u64,
    name: String,
}

impl Render for Actor {
    fn render(&self) -> Markup {
        html! { (format!("{:#X}", self.base_id)) " \"" (self.name) "\"" }
    }
}

#[tokio::test]
async fn test_tt_fetch() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("debug"));

    let x = reqwest::Client::new();
    let ids = lookup_tt(&x, &[627]).await?;
    assert_eq!(ids[0].name, "Dun Scaith");
    Ok(())
}
