use actix_multipart::Multipart;
use actix_web::HttpResponse;
use actix_web::web::BytesMut;
use actix_web::{post, web::Data};
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use futures_util::TryStreamExt as _;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::AppState;
use crate::error::Result;
use crate::replay::Classifier;

const BUF_MAX: usize = 10 * 1024 * 1024;

#[post("/uploadv2")]
pub async fn upload(state: Data<AppState>, mut payload: Multipart) -> Result<HttpResponse> {
    while let Some(mut body) = payload
        .try_next()
        .await
        .map_err(|e| actix_web::error::ErrorInternalServerError(e))?
    {
        let key = format!("blob/{}.log", Uuid::new_v4());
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
                    let id =
                        sqlx::query!("INSERT INTO replay (path) VALUES ($1) RETURNING (id)", &key)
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

                    sqlx::query!(
                        r#"INSERT INTO replay_oid (replay_id, actor_oid)
                        (SELECT $1, UNNEST FROM UNNEST($2::int[]))"#,
                        id,
                        &c.enemies.iter().map(|z| *z as i32).collect::<Vec<_>>()
                    )
                    .execute(&state.db)
                    .await?;

                    sqlx::query!(
                        r#"INSERT INTO replay_nameid (replay_id, actor_nameid)
                        (SELECT $1, UNNEST FROM UNNEST($2::int[]))"#,
                        id,
                        &c.names.iter().map(|z| *z as i32).collect::<Vec<_>>()
                    )
                    .execute(&state.db)
                    .await?;
                }

                Err(e) => error!("{e}"),
            }
        }
    }

    Ok(HttpResponse::Created().body("OK"))
}
