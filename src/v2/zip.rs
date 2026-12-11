use async_zip::{ZipEntryBuilder, tokio::write::ZipFileWriter};
use axum::{
    body::Body,
    extract::{Query, State},
    http::{
        HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    },
    response::Response,
};
use axum_extra::routing::TypedPath;
use bytes::Bytes;
use futures_core::Stream;
use serde::Deserialize;
use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio_util::{
    compat::{FuturesAsyncWriteCompatExt as _, TokioAsyncWriteCompatExt as _},
    io::ReaderStream,
};

use crate::{
    AppState,
    auth::LoggedInUser,
    util::{FilterCategory, SdkGetExt as _},
};

#[derive(Deserialize, Debug)]
pub struct Filters {
    #[serde(default = "twenty")]
    count: i64,
}

fn twenty() -> i64 {
    20
}

#[derive(Deserialize, TypedPath)]
#[typed_path("/zip/{category}/{id}")]
pub struct ZipV2 {
    pub category: FilterCategory,
    pub id: i32,
}

#[axum::debug_handler]
pub async fn zip(
    ZipV2 { category, id }: ZipV2,
    _: LoggedInUser,
    f: Query<Filters>,
    State(app): State<AppState>,
) -> crate::error::Result<Response> {
    let mut tt: Option<i32> = None;
    let mut cfc: Option<i32> = None;
    let mut oid: Option<i32> = None;

    let (field, filename_extra) = match category {
        FilterCategory::Territory => (&mut tt, format!("tt-{id}")),
        FilterCategory::CFC => (&mut cfc, format!("cfc-{id}")),
        FilterCategory::ActorOID => (&mut oid, format!("oid-{id}")),
    };

    *field = Some(id);

    let matched: Vec<_> = sqlx::query!(r#"
        SELECT * FROM replay WHERE
            ($1::int IS NULL OR EXISTS(SELECT 1 FROM replay_territory tt WHERE tt.replay_id = replay.id AND tt.territory = $1)) AND
            ($2::int IS NULL OR EXISTS(SELECT 1 FROM replay_cfc cfc WHERE cfc.replay_id = replay.id AND cfc.cfc = $2)) AND
            ($3::int IS NULL OR EXISTS(SELECT 1 FROM replay_actor a WHERE a.replay_id = replay.id AND a.oid = $3))
            LIMIT $4
        "#,
        tt,
        cfc,
        oid,
        f.count.clamp(1, 50)
    ).fetch_all(&app.db).await?;

    let filename = format!("logs-{filename_extra}.zip");

    let mut resp = Response::new(Body::from_stream(zip_objects(
        app,
        matched.into_iter().map(|r| format!("blob/{}.log", r.path)),
    )));

    resp.headers_mut().insert(
        CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))?,
    );
    resp.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_str("application/zip")?);

    Ok(resp)
}

pub fn zip_objects<I: Iterator<Item = String> + Send + 'static>(
    app: AppState,
    entries: I,
) -> impl Stream<Item = std::io::Result<Bytes>> {
    let (reader, writer) = tokio::io::simplex(64 * 1024);

    tokio::spawn(async move {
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
            info!("skipping file {o} (missing from bucket)");
        }
    }

    Ok(())
}
