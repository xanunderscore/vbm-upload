use std::sync::Arc;

use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum_extra::extract::Multipart;
use axum_extra::routing::TypedPath;
use bytes::{Buf as _, Bytes, BytesMut};
use futures_core::Stream;
use futures_util::TryStreamExt as _;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::AppState;
use crate::error::Result;
use crate::replay::Classifier;
use crate::replay::classifier::ErrorChannel;
use crate::util::FilterCategory;

const BUF_MAX: usize = 10 * 1024 * 1024;

#[derive(Deserialize, TypedPath)]
#[typed_path("/upload")]
pub struct UploadV2;

// for curl -F
pub async fn post_upload(
    _: UploadV2,
    State(state): State<AppState>,
    mut payload: Multipart,
) -> Result<(StatusCode, &'static str)> {
    while let Some(body) = payload.next_field().await? {
        upload_single(&state, body.map_err(|e| e.into())).await?;
    }

    Ok((StatusCode::CREATED, "OK"))
}

// for curl -T
pub async fn put_upload(
    _: UploadV2,
    State(state): State<AppState>,
    request: Request,
) -> Result<(StatusCode, &'static str)> {
    upload_single(
        &state,
        request
            .into_body()
            .into_data_stream()
            .map_err(|e| crate::error::VbmError::Other(e.into())),
    )
    .await?;

    Ok((StatusCode::CREATED, "OK"))
}

#[instrument(skip_all)]
pub async fn upload_single<S: Stream<Item = crate::error::Result<Bytes>>>(
    state: &AppState,
    body: S,
) -> crate::error::Result<()> {
    let uuid = Uuid::new_v4().to_string();
    let key = format!("blob/{uuid}.log");
    let mut parts = vec![];
    let mut i = 1i32;
    let mut body = std::pin::pin!(body);

    let (read, mut write) = tokio::io::simplex(BUF_MAX);

    let cerror = ErrorChannel::default();

    let ig = Arc::clone(&state.ignores);
    let ce = Arc::clone(&cerror);
    let classify = tokio::spawn(async move { Classifier::run(read, &ig, ce).await });

    let upload_res = state
        .s3
        .create_multipart_upload()
        .bucket(&state.bucket_name)
        .key(&key)
        .send()
        .await?;
    let upload_id: String = upload_res.upload_id().expect("upload_id is missing").to_string();

    let mut size_total = 0i32;

    let mut upload_part = async |buf: &mut BytesMut, i: i32| -> crate::error::Result<()> {
        size_total += buf.len() as i32;
        let upload_part_res = state
            .s3
            .upload_part()
            .key(&key)
            .bucket(&state.bucket_name)
            .upload_id(&upload_id)
            .body(ByteStream::from(buf.copy_to_bytes(buf.len())))
            .part_number(i)
            .send()
            .await?;
        parts.push(
            CompletedPart::builder()
                .e_tag(upload_part_res.e_tag.unwrap_or_default())
                .part_number(i)
                .build(),
        );
        Ok(())
    };

    macro_rules! check_abort {
        () => {
            if let Some(err) = cerror.lock().await.take() {
                warn!("classifier rejected file, aborting upload");

                write.shutdown().await?;

                state
                    .s3
                    .abort_multipart_upload()
                    .bucket(&state.bucket_name)
                    .key(&key)
                    .upload_id(&upload_id)
                    .send()
                    .await?;

                return Err(err.into());
            }
        };
    }

    let mut buffer = BytesMut::new();

    while let Some(data) = body.try_next().await? {
        write.write_all(&data).await?;
        buffer.extend(data);

        check_abort!();

        if buffer.len() >= BUF_MAX {
            debug!("uploading part {i} size {}", buffer.len());
            upload_part(&mut buffer, i).await?;
            i += 1;
        }
    }

    if buffer.len() > 0 {
        debug!("uploading trailing part {i} size {}", buffer.len());
        upload_part(&mut buffer, i).await?;
    }

    let completed = CompletedMultipartUpload::builder().set_parts(Some(parts)).build();

    write.shutdown().await?;

    let Ok(result) = classify.into_future().await else {
        return Ok(());
    };

    let Some(c) = result else {
        check_abort!();
        return Ok(());
    };

    state
        .s3
        .complete_multipart_upload()
        .bucket(&state.bucket_name)
        .key(&key)
        .multipart_upload(completed)
        .upload_id(upload_id)
        .send()
        .await?;

    let id = sqlx::query!(
        r#"INSERT INTO replay (path, player_class, player_level, filesize)
                        VALUES ($1, $2, $3, $4) RETURNING (id)"#,
        &uuid,
        c.player.map(|p| p.class as i16),
        c.player.map(|p| p.level as i16),
        size_total
    )
    .fetch_one(&state.db)
    .await?
    .id;

    let zones: Vec<i32> = c.zones.into_iter().map(|z| z as i32).collect::<Vec<_>>();

    sqlx::query!(
        r#"INSERT INTO replay_territory (replay_id, territory)
           (SELECT $1, UNNEST FROM UNNEST($2::int[]))"#,
        id,
        &zones
    )
    .execute(&state.db)
    .await?;

    let (cfcids, scores): (Vec<i32>, Vec<i16>) = c
        .cfcs
        .into_iter()
        .map(|z| (z.0 as i32, Classifier::score(z.1, c.eof)))
        .unzip();

    sqlx::query!(
        r#"INSERT INTO replay_cfc (replay_id, cfc, score)
           (SELECT $1, UNNEST.* FROM UNNEST($2::int[], $3::smallint[]))"#,
        id,
        &cfcids,
        &scores
    )
    .execute(&state.db)
    .await?;

    let (oids, mut nameids): (Vec<i32>, Vec<i32>) =
        c.enemies.into_iter().map(|e| (e.oid as i32, e.nameid as i32)).unzip();

    sqlx::query!(
        r#"INSERT INTO replay_actor (replay_id, oid, nameid)
           (SELECT $1, UNNEST.* FROM UNNEST($2::int[], $3::int[]))"#,
        id,
        &oids,
        &nameids,
    )
    .execute(&state.db)
    .await?;

    // now update total count statistics
    sqlx::query!(
        r#"INSERT INTO counters (category, id, count)
            (SELECT $1, UNNEST, 1 FROM UNNEST($2::int[]))
            ON CONFLICT (category, id) DO UPDATE SET count = counters.count + 1"#,
        FilterCategory::Territory.to_string(),
        &zones
    )
    .execute(&state.db)
    .await?;

    sqlx::query!(
        r#"INSERT INTO counters (category, id, count)
            (SELECT $1, UNNEST, 1 FROM UNNEST($2::int[]))
            ON CONFLICT (category, id) DO UPDATE SET count = counters.count + 1"#,
        FilterCategory::CFC.to_string(),
        &cfcids
    )
    .execute(&state.db)
    .await?;

    // remove duplicate NameIDs (can happen when, for example, non-0x233C helpers in older content get renamed as multiple bosses)
    // (postgres won't perform ON CONFLICT for the same row multiple times in a query)
    nameids.sort();
    nameids.dedup();

    sqlx::query!(
        r#"INSERT INTO counters (category, id, count)
            (SELECT $1, UNNEST, 1 FROM UNNEST($2::int[]))
            ON CONFLICT (category, id) DO UPDATE SET count = counters.count + 1"#,
        FilterCategory::NameID.to_string(),
        &nameids
    )
    .execute(&state.db)
    .await?;

    Ok(())
}
