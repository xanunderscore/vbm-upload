use actix_web::{
    get,
    web::{self, Data},
};
use maud::{Markup,  html};
use num_traits::FromPrimitive as _;
use serde::Deserialize;

use crate::{AppState, list::webpage, util::RenderExt as _, v2::Class};

struct ReplayWithMeta {
    path: String,
    player_class: Option<i16>,
    player_level: Option<i16>,
    territory: Vec<i32>,
    cfc: Vec<i32>,
    actor: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct ListArgs {
    tt: Option<i32>,
    cfc: Option<i32>,
    oid: Option<i32>,
}

#[get("/")]
pub async fn list(st: Data<AppState>, args: web::Query<ListArgs>) -> crate::error::Result<Markup> {
    let all = sqlx::query_as!(
        ReplayWithMeta,
        r#"
            SELECT replay.path, replay.player_class, replay.player_level,
                array(SELECT territory FROM replay_territory WHERE replay_id = replay.id ORDER BY territory) as "territory!",
                array(SELECT cfc FROM replay_cfc WHERE replay_id = replay.id ORDER BY cfc) as "cfc!",
                array(SELECT json_array(oid, nameid) FROM replay_actor WHERE replay_id = replay.id ORDER BY (oid, nameid)) as "actor!"
            FROM replay
            WHERE ($1::int is null OR EXISTS(SELECT 1 FROM replay_territory tt WHERE tt.replay_id = replay.id AND tt.territory = $1))
            AND ($2::int is null OR EXISTS(SELECT 1 FROM replay_cfc cfc WHERE cfc.replay_id = replay.id AND cfc.cfc = $2))
            AND ($3::int is null OR EXISTS(SELECT 1 FROM replay_actor a WHERE a.replay_id = replay.id AND a.oid = $3))
        "#,
        args.tt.as_ref(),
        args.cfc.as_ref(),
        args.oid.as_ref()
        
    )
    .fetch_all(&st.db)
    .await?;

    Ok(webpage(html! {
        ul {
            @for r in all {
                li {
                    p { (r.path) " L" (r.player_level.unwrap_or(0)) " " (r.player_class.and_then(|c| Class::from_i16(c)).unwrap_or(Class::None)) }
                    ul {
                        li { "Territories: " (r.territory.into_iter().map(|i| html! {
                            span data-field="tt" data-value=(i) { (i) }
                        }).interp(", ")) }
                        li { "CFCs: " (r.cfc.into_iter().map(|i| html! {
                            span data-field="cfc" data-value=(i) { (i) }
                        }).interp(", ")) }
                        li { "Actors: " (r.actor.into_iter().map(|i| {
                            let [x,y] = i.as_array().unwrap().as_slice() else {
                                return Markup::default();
                            };
                            html! {
                                span data-field="nameid" data-value=(y) { (format!("{:#X}", x.as_u64().unwrap())) }
                            }
                        }).interp(", ")) }
                    }
                }
            }
        }
    }))
}
