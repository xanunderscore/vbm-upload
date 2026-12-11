use actix_web::{
    HttpResponse, get,
    web::{self, Data},
};
use serde::{Deserialize, Deserializer};

use crate::{AppState, auth::LoggedInUser, v1::zip::zip_objects};

#[derive(Deserialize, Debug)]
pub struct Filters {
    #[serde(default, deserialize_with = "commas")]
    tt: Vec<i32>,
    #[serde(default, deserialize_with = "commas")]
    cfc: Vec<i32>,
    #[serde(default, deserialize_with = "commas")]
    oid: Vec<i32>,
    #[serde(default = "twenty")]
    count: i64,
}

fn twenty() -> i64 {
    20
}

#[get("/zip", name = "v2/zip")]
pub async fn zip(
    _: LoggedInUser,
    filters: web::Query<Filters>,
    app: Data<AppState>,
) -> crate::error::Result<HttpResponse> {
    if filters.tt.is_empty() && filters.cfc.is_empty() && filters.oid.is_empty() {
        return Err(actix_web::error::ErrorBadRequest(
            "At least one of tt, cfc, or oid must be specified",
        )
        .into());
    }

    let matched = sqlx::query!(r#"
        SELECT * FROM replay WHERE
            (cardinality($1::int[]) = 0 OR EXISTS(SELECT 1 FROM replay_territory tt WHERE tt.replay_id = replay.id AND tt.territory = ANY($1))) AND
            (cardinality($2::int[]) = 0 OR EXISTS(SELECT 1 FROM replay_cfc cfc WHERE cfc.replay_id = replay.id AND cfc.cfc = ANY($2))) AND
            (cardinality($3::int[]) = 0 OR EXISTS(SELECT 1 FROM replay_actor a WHERE a.replay_id = replay.id AND a.oid = ANY($3)))
            LIMIT $4
        "#,
        &filters.0.tt,
        &filters.0.cfc,
        &filters.0.oid,
        &filters.0.count.clamp(1, 50)
    ).fetch_all(&app.db).await?;

    let mut filename = String::from("logs");

    if filters.tt.len() > 0 {
        filename.push_str(&format!("-tt{}", itertools::join(&filters.tt, ",")));
    }

    if filters.cfc.len() > 0 {
        filename.push_str(&format!("-cfc{}", itertools::join(&filters.cfc, ",")));
    }

    if filters.oid.len() > 0 {
        filename.push_str(&format!("-oid{}", itertools::join(&filters.oid, ",")));
    }

    filename.push_str(".zip");

    Ok(HttpResponse::Ok()
        .content_type("application/zip")
        .append_header((
            "Content-Disposition",
            format!("attachment; filename=\"{filename}\""),
        ))
        .streaming(zip_objects(
            app,
            matched.into_iter().map(|r| format!("blob/{}.log", r.path)),
        )))
}

fn commas<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<i32>, D::Error> {
    use serde::de::Error;
    Ok(String::deserialize(de)?
        .split(',')
        .map(|s| s.parse::<i32>().map_err(|e| D::Error::custom(e)))
        .collect::<Result<Vec<i32>, D::Error>>()?)
}
