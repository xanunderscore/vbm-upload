use actix_multipart::Multipart;
use actix_web::post;
use actix_web::web::Bytes;
use actix_web::web::BytesMut;
use actix_web::web::Data;
use actix_web::web::Payload;
use actix_web::{HttpResponse, put};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use futures_core::Stream;
use futures_util::TryStreamExt as _;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::AppState;
use crate::error::Result;
use crate::replay::Classifier;

const BUF_MAX: usize = 10 * 1024 * 1024;

// for curl -F
#[post("/upload")]
pub async fn post_upload(state: Data<AppState>, mut payload: Multipart) -> Result<HttpResponse> {
    while let Some(body) = payload
        .try_next()
        .await
        .map_err(|e| actix_web::error::ErrorBadRequest(e))?
    {
        upload_single(&*state, body.map_err(|e| e.into())).await?;
    }

    Ok(HttpResponse::Created().body("OK"))
}

// for curl -T
#[put("/upload")]
pub async fn put_upload(state: Data<AppState>, payload: Payload) -> Result<HttpResponse> {
    upload_single(&*state, payload.map_err(|e| e.into())).await?;

    Ok(HttpResponse::Created().body("OK"))
}

async fn upload_single<S: Stream<Item = crate::error::Result<Bytes>> + Unpin>(
    state: &AppState,
    mut body: S,
) -> crate::error::Result<()> {
    let uuid = Uuid::new_v4().to_string();
    let key = format!("blob/{uuid}.log");
    let mut parts = vec![];
    let mut i = 1i32;

    let (read, mut write) = tokio::io::simplex(BUF_MAX);

    let classify = actix_web::rt::spawn(async { Classifier::run(read).await });

    debug!("starting upload for {key}");
    let upload_res = state
        .s3
        .create_multipart_upload()
        .bucket(&state.bucket_name)
        .key(&key)
        .send()
        .await?;
    let upload_id: String = upload_res
        .upload_id()
        .expect("upload_id is missing")
        .to_string();

    let mut upload_part = async |buf: &mut BytesMut, i: i32| -> crate::error::Result<()> {
        use actix_web::web::Buf;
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

    while let Some(data) = body
        .try_next()
        .await
        .map_err(|e| actix_web::error::ErrorInternalServerError(e))?
    {
        write.write_all(&data).await?;
        buffer.extend(data);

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

    write.shutdown().await?;

    let completed = CompletedMultipartUpload::builder()
        .set_parts(Some(parts))
        .build();

    state
        .s3
        .complete_multipart_upload()
        .bucket(&state.bucket_name)
        .key(&key)
        .multipart_upload(completed)
        .upload_id(upload_id)
        .send()
        .await?;
    debug!("finished {key} upload");

    if let Ok(task_res) = classify.into_future().await {
        match task_res {
            Ok(c) => {
                let id = sqlx::query!(
                    r#"
                    INSERT INTO replay (path, player_class, player_level)
                    VALUES ($1, $2, $3) RETURNING (id)"#,
                    &uuid,
                    c.player.map(|p| p.class as i16),
                    c.player.map(|p| p.level as i16)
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

            Err(e) => error!("{e}"),
        }
    }

    Ok(())
}
