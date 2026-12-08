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

pub fn zip_objects<I: IntoIterator<Item = String> + 'static>(
    app: Data<AppState>,
    entries: I,
) -> impl Stream<Item = std::io::Result<Bytes>> {
    let (reader, writer) = tokio::io::simplex(64 * 1024);

    actix_rt::spawn(async move {
        let mut zw = async_zip::tokio::write::ZipFileWriter::new(writer.compat_write());

        let result = zip_entries(&app.bucket_name, &app.s3, &mut zw, entries).await;

        zw.close().await?.into_inner().shutdown().await?;

        result.inspect_err(|e| warn!("Error in zip process, output is incorrect: {e}"))
    });

    ReaderStream::new(reader)
}

pub async fn zip_entries<W: AsyncWrite + Unpin, I: IntoIterator<Item = String>>(
    bucket_name: &str,
    client: &aws_sdk_s3::Client,
    zw: &mut ZipFileWriter<W>,
    response: I,
) -> crate::error::Result<()> {
    for o in response {
        if let Some(data) = client
            .get_object()
            .bucket(bucket_name)
            .key(&o)
            .send()
            .await
            .optional()?
        {
            info!("zipping file {o}");
            let mut entry = zw
                .write_entry_stream(ZipEntryBuilder::new(
                    o.into(),
                    async_zip::Compression::Stored,
                ))
                .await?
                .compat_write();
            let bytes = tokio::io::copy(&mut data.body.into_async_read(), &mut entry).await?;
            info!("wrote {bytes} bytes");
            entry.into_inner().close().await?;
        } else {
            debug!("skipping file {o} (missing from bucket)");
        }
    }

    Ok(())
}
