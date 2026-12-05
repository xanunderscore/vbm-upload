use actix_web::HttpResponse;
use actix_web::get;
use actix_web::web::Data;
use async_zip::ZipEntryBuilder;
use tokio::io::AsyncWriteExt as _;
use tokio_util::compat::FuturesAsyncWriteCompatExt as _;
use tokio_util::compat::TokioAsyncWriteCompatExt as _;
use tokio_util::io::ReaderStream;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::util::RefstrExt;

#[get("/zip/{path:.+}")]
pub async fn zip(
    _: LoggedInUser,
    path: actix_web::web::Path<(String,)>,
    client: Data<AppState>,
) -> actix_web::Result<HttpResponse> {
    let p = path.into_inner().0;
    let path = p.try_strip_suffix("/");
    if path.is_empty() {
        return Ok(HttpResponse::NotFound().body("Not found"));
    }

    let response = client
        .s3
        .list_objects_v2()
        .bucket("vbm-upload")
        .prefix(path)
        .max_keys(100_000)
        .send()
        .await
        .map_err(|e| actix_web::error::ErrorBadRequest(e))?;

    let (reader, writer) = tokio::io::simplex(64 * 1024);

    actix_rt::spawn(async move {
        let mut zw = async_zip::tokio::write::ZipFileWriter::new(writer.compat_write());

        for item in response.contents() {
            if let Some(o) = item.key() {
                info!("zipping file {o}");
                let mut entry = zw
                    .write_entry_stream(ZipEntryBuilder::new(
                        o.into(),
                        async_zip::Compression::Stored,
                    ))
                    .await?
                    .compat_write();
                let data = client
                    .s3
                    .get_object()
                    .bucket("vbm-upload")
                    .key(o)
                    .send()
                    .await?;
                let bytes = tokio::io::copy(&mut data.body.into_async_read(), &mut entry).await?;
                info!("wrote {bytes} bytes");
                entry.into_inner().close().await?;
            }
        }
        zw.close().await?.into_inner().shutdown().await?;
        <Result<(), Box<dyn std::error::Error + Send + Sync>>>::Ok(())
    });

    Ok(HttpResponse::Ok()
        .content_type("application/zip")
        .append_header(("Content-Disposition", format!("{path}.zip")))
        .streaming(ReaderStream::new(reader)))
}
