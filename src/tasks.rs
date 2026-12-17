use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aws_sdk_s3::types::ObjectAttributes;

use crate::AppState;
use crate::stream::ByteStreamExt;

const MAX_REPLAYS_KEPT: i64 = 50;

pub async fn v2_migrate(state: AppState) -> crate::error::Result<()> {
    let mut token: Option<String> = None;
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();

    ctrlc::set_handler(move || {
        info!("ctrl-c, canceling after upload finishes");
        r.store(false, Ordering::SeqCst);
    })
    .expect("handler install failed");

    info!("converting v1 objects");
    while let Some(next_token) = upload_page(&state, &running, token.take()).await? {
        token = Some(next_token);
    }

    info!("adding missing filesizes");
    for missing in sqlx::query!("SELECT id, path FROM replay WHERE filesize = 0")
        .fetch_all(&state.db)
        .await?
    {
        let size = state
            .s3
            .get_object_attributes()
            .object_attributes(ObjectAttributes::ObjectSize)
            .bucket(&state.bucket_name)
            .key(format!("blob/{}.log", missing.path))
            .send()
            .await?;

        let Ok(bytes) = i32::try_from(size.object_size.expect("size was missing from GetObject response")) else {
            info!("object size doesn't fit in an i32, gee whilikers");
            continue;
        };

        sqlx::query!("UPDATE replay SET filesize = $1 WHERE id = $2", bytes, missing.id)
            .execute(&state.db)
            .await?;
        info!("updated {}", missing.id);
    }

    for over_capacity in sqlx::query!(
        "SELECT cfc FROM replay_cfc GROUP BY cfc HAVING COUNT(*) > $1",
        MAX_REPLAYS_KEPT
    )
    .fetch_all(&state.db)
    .await?
    {
        prune_cfc(over_capacity.cfc, &state, &running).await?;
    }

    Ok(())
}

async fn upload_page(
    state: &AppState,
    running: &Arc<AtomicBool>,
    token: Option<String>,
) -> crate::error::Result<Option<String>> {
    let response = state
        .s3
        .list_objects_v2()
        .bucket(&state.bucket_name)
        .set_continuation_token(token)
        .send()
        .await?;

    let contents = response
        .contents
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| c.key)
        .filter(|c| !c.starts_with("blob/"));

    for key in contents {
        if !running.load(Ordering::SeqCst) {
            info!("goodbye");
            return Ok(None);
        }

        let contents = state
            .s3
            .get_object()
            .bucket(&state.bucket_name)
            .key(&key)
            .send()
            .await?;

        info!("transferring {key} ({} bytes)", contents.content_length.unwrap_or(0));

        crate::v2::upload::upload_single(&state, contents.body.into_stream()).await?;

        state
            .s3
            .delete_object()
            .bucket(&state.bucket_name)
            .key(&key)
            .send()
            .await?;
    }

    Ok(response.next_continuation_token)
}

async fn prune_cfc(cfc: i32, state: &AppState, running: &Arc<AtomicBool>) -> crate::error::Result<()> {
    info!("pruning replays for CFC {cfc}");

    let undesirables = sqlx::query!(
        r#"
        WITH delete_batch AS (
            SELECT id FROM replay
            INNER JOIN replay_cfc c ON c.replay_id = replay.id
            WHERE c.cfc = $1
            ORDER BY c.score DESC, filesize DESC
            OFFSET $2
        )
        DELETE FROM replay USING delete_batch as del WHERE replay.id = del.id
        RETURNING replay.id, replay.path"#,
        cfc,
        MAX_REPLAYS_KEPT
    )
    .fetch_all(&state.db)
    .await?;

    let n = undesirables.len();

    for (i, replay) in undesirables.into_iter().enumerate() {
        let full_path = format!("blob/{}.log", replay.path);

        info!("deleting {full_path} ({i}/{n} {cfc})");

        state
            .s3
            .delete_object()
            .bucket(&state.bucket_name)
            .key(full_path)
            .send()
            .await?;

        if !running.load(Ordering::SeqCst) {
            info!("goodbye");
            return Ok(());
        }
    }

    Ok(())
}
