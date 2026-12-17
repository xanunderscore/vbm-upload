use axum::extract::State;
use axum_extra::routing::TypedPath;
use serde::Deserialize;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::error::Result;
use crate::util::{Attachment, RefstrExt};
use crate::v2::zip::zip_objects;

#[derive(Deserialize, TypedPath)]
#[typed_path("/v1/zip/{path}")]
pub struct ZipV1 {
    path: String,
}

impl<'a> From<&'a str> for ZipV1 {
    fn from(value: &'a str) -> Self {
        Self {
            path: value.to_string(),
        }
    }
}

pub async fn zip(ZipV1 { path }: ZipV1, _: LoggedInUser, State(app): State<AppState>) -> Result<Attachment> {
    let path = path.try_strip_suffix("/");
    if path.is_empty() {
        return Err(crate::error::VbmError::NotFound("key".into()));
    }

    let response = app
        .s3
        .list_objects_v2()
        .bucket(&app.bucket_name)
        .prefix(path)
        .max_keys(100_000)
        .send()
        .await?;

    Ok(Attachment::new(
        format!("{path}.zip"),
        zip_objects(
            app,
            response
                .contents
                .unwrap()
                .into_iter()
                .filter_map(|c| c.key().map(|x| x.to_string()))
                .map(|x| (x.clone(), x)),
        ),
    )
    .content_type("application/zip"))
}
