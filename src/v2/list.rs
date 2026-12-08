use actix_web::{get, web::Data};
use maud::{Markup, Render, html};
use oauth2::reqwest;
use url::Url;

use crate::{AppState, list::webpage, util::RenderExt as _};

#[get("/")]
pub async fn list(st: Data<AppState>) -> crate::error::Result<Markup> {
    let all = sqlx::query!(
        r#"SELECT replay.path,
            array(SELECT territory FROM replay_territory WHERE replay_id = replay.id) as territory,
            array(SELECT cfc FROM replay_cfc WHERE replay_id = replay.id) as cfc,
            array(SELECT json_array(oid, nameid) FROM replay_actor WHERE replay_id = replay.id) as actor
        FROM replay"#
    )
    .fetch_all(&st.db)
    .await?;

    Ok(webpage(html! {
        ul {
            @for r in all {
                li {
                    p { (r.path) }
                    ul {
                        li { "Territories: " (tt_ids(&st.http, &r.territory.unwrap()).await?.interp(", ")) }
                    }
                }
            }
        }
    }))
}

async fn tt_ids(d: &reqwest::Client, ids: &[i32]) -> crate::error::Result<Vec<TerritoryType>> {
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

#[tokio::test]
async fn test_tt_fetch() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("debug"));

    let x = reqwest::Client::new();
    let ids = tt_ids(&x, &[627]).await?;
    assert_eq!(ids[0].name, "Dun Scaith");
    Ok(())
}
