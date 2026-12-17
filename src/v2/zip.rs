use async_zip::ZipEntryBuilder;
use async_zip::tokio::write::ZipFileWriter;
use axum::extract::{Query, State};
use axum_extra::routing::TypedPath;
use bytes::Bytes;
use futures_core::Stream;
use serde::Deserialize;
use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio_util::compat::{FuturesAsyncWriteCompatExt as _, TokioAsyncWriteCompatExt as _};
use tokio_util::io::ReaderStream;

use crate::AppState;
use crate::auth::LoggedInUser;
use crate::util::{Attachment, FilterCategory, SdkGetExt as _, replay_file_name};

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

pub async fn zip(
    ZipV2 { category, id }: ZipV2,
    _: LoggedInUser,
    f: Query<Filters>,
    State(app): State<AppState>,
) -> crate::error::Result<Attachment> {
    let matched: Vec<_> = sqlx::query!(r#"
        SELECT * FROM replay WHERE
            ($1::int IS NULL OR EXISTS(SELECT 1 FROM replay_territory tt WHERE tt.replay_id = replay.id AND tt.territory = $1)) AND
            ($2::int IS NULL OR EXISTS(SELECT 1 FROM replay_cfc cfc WHERE cfc.replay_id = replay.id AND cfc.cfc = $2)) AND
            ($3::int IS NULL OR EXISTS(SELECT 1 FROM replay_actor a WHERE a.replay_id = replay.id AND a.oid = $3)) AND
            ($4::int IS NULL OR EXISTS(SELECT 1 FROM replay_actor a WHERE a.replay_id = replay.id AND a.nameid = $4))
            ORDER BY id DESC
            LIMIT $5
        "#,
        if category == FilterCategory::Territory { Some(id) } else { None },
        if category == FilterCategory::CFC { Some(id) } else { None },
        if category == FilterCategory::OID { Some(id) } else { None },
        if category == FilterCategory::NameID { Some(id) } else { None },
        f.count.clamp(1, 50)
    ).fetch_all(&app.db).await?;

    let zip_name = format!("logs-{category}-{id}.zip");

    Ok(Attachment::new(
        zip_name,
        zip_objects(
            app,
            matched.into_iter().map(|r| {
                let name = replay_file_name(&r.path, r.player_class, r.player_level);
                (format!("blob/{}.log", r.path), name)
            }),
        ),
    )
    .content_type("application/zip"))
}

pub fn zip_objects<I: Iterator<Item = (String, String)> + Send + 'static>(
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

#[instrument(skip_all)]
pub async fn zip_entries<W: AsyncWrite + Unpin, I: Iterator<Item = (String, String)>>(
    bucket_name: &str,
    client: &aws_sdk_s3::Client,
    zw: &mut ZipFileWriter<W>,
    response: I,
) -> crate::error::Result<()> {
    for (o, filename) in response {
        if let Some(data) = client
            .get_object()
            .bucket(bucket_name)
            .key(&o)
            .send()
            .await
            .optional()?
        {
            debug!("zipping file {o}");
            let mut entry = zw
                .write_entry_stream(ZipEntryBuilder::new(filename.into(), async_zip::Compression::Stored))
                .await?
                .compat_write();
            let bytes = tokio::io::copy(&mut data.body.into_async_read(), &mut entry).await?;
            debug!("wrote {bytes} bytes");
            entry.into_inner().close().await?;
        } else {
            debug!("skipping file {o} (missing from bucket)");
        }
    }

    Ok(())
}
