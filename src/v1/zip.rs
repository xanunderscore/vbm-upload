use actix_web::web::{Bytes, Data};
use actix_web::{HttpResponse, get};
use async_zip::ZipEntryBuilder;
use async_zip::tokio::write::ZipFileWriter;
use futures_core::Stream;
use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio_util::compat::{FuturesAsyncWriteCompatExt as _, TokioAsyncWriteCompatExt as _};
use tokio_util::io::ReaderStream;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::error::Result;
use crate::util::{Http404Ext, RefstrExt, SdkGetExt};

#[get("/zip/{path:.+}", name = "v1/zip")]
pub async fn zip(
    _: LoggedInUser,
    path: actix_web::web::Path<(String,)>,
    app: Data<AppState>,
) -> Result<HttpResponse> {
    let p = path.into_inner().0;
    let path = p.try_strip_suffix("/").filter_404(|p| !p.is_empty())?;

    let response = app
        .s3
        .list_objects_v2()
        .bucket(&app.bucket_name)
        .prefix(path)
        .max_keys(100_000)
        .send()
        .await?;

    Ok(HttpResponse::Ok()
        .content_type("application/zip")
        .append_header((
            "Content-Disposition",
            format!("attachment; filename=\"{path}.zip\""),
        ))
        .streaming(zip_objects(
            app,
            response
                .contents
                .unwrap()
                .into_iter()
                .filter_map(|c| c.key().map(|x| x.to_string())),
        )))
}
