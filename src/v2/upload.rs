use std::pin::pin;

use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum_extra::extract::Multipart;
use axum_extra::routing::TypedPath;
use bytes::{Buf as _, BytesMut};
use futures_util::TryStreamExt as _;
use serde::Deserialize;
use tokio::io::{AsyncBufRead, AsyncReadExt};
use tokio_util::io::StreamReader;
use tracing::instrument;
use uuid::Uuid;

use crate::AppState;
use crate::error::Result;
use crate::replay::Classifier;
use crate::stream::{BodyExt, io_error};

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
        upload_single(&state, StreamReader::new(body.map_err(io_error))).await?;
    }

    Ok((StatusCode::CREATED, "OK"))
}

// for curl -T
pub async fn put_upload(
    _: UploadV2,
    State(state): State<AppState>,
    request: Request,
) -> Result<(StatusCode, &'static str)> {
    upload_single(&state, request.into_body().into_async_read()).await?;

    Ok((StatusCode::CREATED, "OK"))
}

#[instrument(skip_all)]
pub async fn upload_single<S: AsyncBufRead + Send + Unpin + 'static>(
    state: &AppState,
    body: S,
) -> crate::error::Result<()> {
    let uuid = Uuid::new_v4().to_string();
    let key = format!("blob/{uuid}.log");
    let mut parts = vec![];
    let mut i = 1i32;

    let mut classifier = Classifier::default();

    let upload_id: String;
    let completed: CompletedMultipartUpload;

    {
        let mut stream = pin!(classifier.run2(body).await?);

        let upload_res = state
            .s3
            .create_multipart_upload()
            .bucket(&state.bucket_name)
            .key(&key)
            .send()
            .await?;
        upload_id = upload_res
            .upload_id()
            .expect("upload_id is missing")
            .to_string();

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

        let mut buffer = BytesMut::new();

        while stream.read_buf(&mut buffer).await? > 0 {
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

        completed = CompletedMultipartUpload::builder()
            .set_parts(Some(parts))
            .build();
    }

    info!("{:?}", classifier.player);

    /*
    if let Ok(task_res) = classify.into_future().await {
        match task_res {
            Ok(c) => {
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

                sqlx::query!(
                    r#"INSERT INTO replay_territory (replay_id, territory)
                        (SELECT $1, UNNEST FROM UNNEST($2::int[]))"#,
                    id,
                    &c.zones.iter().map(|z| *z as i32).collect::<Vec<_>>()
                )
                .execute(&state.db)
                .await?;

                sqlx::query!(
                    r#"INSERT INTO replay_cfc (replay_id, cfc)
                        (SELECT $1, UNNEST FROM UNNEST($2::int[]))"#,
                    id,
                    &c.cfcs.iter().map(|z| *z as i32).collect::<Vec<_>>()
                )
                .execute(&state.db)
                .await?;

                let (o, n): (Vec<i32>, Vec<i32>) = c
                    .enemies
                    .into_iter()
                    .map(|e| (e.0 as i32, e.1 as i32))
                    .unzip();

                sqlx::query!(
                    r#"INSERT INTO replay_actor (replay_id, oid, nameid)
                        (SELECT $1, UNNEST.* FROM UNNEST($2::int[], $3::int[]))"#,
                    id,
                    &o,
                    &n,
                )
                .execute(&state.db)
                .await?;
            }

            Err(e) => {
                warn!("{e}");
                warn!("classifier failed, deleting possibly corrupt file");

                state
                    .s3
                    .abort_multipart_upload()
                    .bucket(&state.bucket_name)
                    .key(&key)
                    .upload_id(upload_id)
                    .send()
                    .await?;
            }
        }
    }
    */

    Ok(())
}
