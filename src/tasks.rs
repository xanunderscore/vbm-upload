use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aws_sdk_s3::types::ObjectAttributes;
use tokio_util::sync::CancellationToken;

use crate::AppState;
use crate::replay::Classifier;
use crate::replay::classifier::ErrorChannel;
use crate::stream::ByteStreamExt;
use crate::util::{IterExt, SdkGetExt};

const MAX_REPLAYS_KEPT: i64 = 50;

#[instrument(skip_all)]
pub async fn cleanup(state: &AppState, cancel: &CancellationToken) -> crate::error::Result<()> {
    delete_ignored(&state).await?;
    add_filesize(&state).await?;
    add_pull_times(&state, cancel).await?;
    if cancel.is_cancelled() {
        return Ok(());
    }

    // COUNT(pull_time) skips nulls, so a duty is only pruned once all of its replays can be compared
    for over_capacity in sqlx::query!(
        "SELECT cfc FROM replay_cfc GROUP BY cfc HAVING COUNT(*) > $1 AND COUNT(*) = COUNT(pull_time) ORDER BY cfc ASC",
        MAX_REPLAYS_KEPT
    )
    .fetch_all(&state.db)
    .await?
    {
        prune_cfc(over_capacity.cfc, &state).await?;
        if cancel.is_cancelled() {
            return Ok(());
        }
    }

    info!("done");

    Ok(())
}

#[instrument(skip_all)]
async fn add_filesize(state: &AppState) -> Result<(), crate::error::VbmError> {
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
    Ok(())
}

/// Classifies replays that were uploaded before pull times were measured.
#[instrument(skip_all)]
async fn add_pull_times(state: &AppState, cancel: &CancellationToken) -> crate::error::Result<()> {
    info!("adding missing pull times");
    for missing in sqlx::query!(
        "SELECT id, path FROM replay WHERE EXISTS
            (SELECT 1 FROM replay_cfc c WHERE c.replay_id = replay.id AND c.pull_time IS NULL)"
    )
    .fetch_all(&state.db)
    .await?
    {
        if cancel.is_cancelled() {
            return Ok(());
        }

        // one failed download shouldn't stop the rest, it stays null and gets another try next time
        match add_pull_time(state, missing.id, &missing.path).await {
            Ok(()) => info!("updated {}", missing.id),
            Err(e) => warn!("unable to measure {}: {e}", missing.id),
        }
    }
    Ok(())
}

async fn add_pull_time(state: &AppState, id: i32, path: &str) -> crate::error::Result<()> {
    let object = state
        .s3
        .get_object()
        .bucket(&state.bucket_name)
        .key(format!("blob/{path}.log"))
        .send()
        .await
        .optional()?;

    if let Some(object) = object {
        // read everything first, so that a network error isn't mistaken for a broken replay
        let contents = object.body.collect().await?.into_bytes();

        let error = ErrorChannel::default();
        if let Some(c) = Classifier::run(std::io::Cursor::new(contents), &state.ignores, error.clone()).await {
            let (cfcids, scores, pull_times) = c.rank_cfcs();

            sqlx::query!(
                "UPDATE replay_cfc SET score = new.score, pull_time = new.pull_time
                FROM UNNEST($2::int[], $3::smallint[], $4::int[]) AS new (cfc, score, pull_time)
                WHERE replay_id = $1 AND replay_cfc.cfc = new.cfc",
                id,
                &cfcids,
                &scores,
                &pull_times
            )
            .execute(&state.db)
            .await?;
        } else {
            warn!("unable to classify {id}: {:?}", error.lock().await);
        }
    }

    // missing or unreadable, don't try it again
    sqlx::query!(
        "UPDATE replay_cfc SET pull_time = 0 WHERE replay_id = $1 AND pull_time IS NULL",
        id
    )
    .execute(&state.db)
    .await?;

    Ok(())
}

#[instrument(skip_all)]
async fn delete_ignored(state: &AppState) -> Result<(), crate::error::VbmError> {
    let cc_converted = state.ignores.cfc.iter().to_vecf(|i| *i as i32);

    let deleted = sqlx::query!(
        "DELETE FROM replay USING replay_cfc cfc WHERE cfc.replay_id = replay.id AND cfc.cfc = ANY ($1) RETURNING path",
        &cc_converted
    )
    .fetch_all(&state.db)
    .await?;

    bulk_delete(state, deleted.into_iter().map(|d| d.path)).await?;

    sqlx::query!(
        "DELETE FROM counters WHERE category = 'cfc' AND id = ANY ($1)",
        &cc_converted
    )
    .execute(&state.db)
    .await?;

    let oid_converted = state.ignores.oid.iter().to_vecf(|i| *i as i32);
    let nameid_converted = state.ignores.name.iter().to_vecf(|i| *i as i32);

    sqlx::query!(
        "DELETE FROM replay_actor WHERE oid = ANY ($1) OR nameid = ANY ($2)",
        &oid_converted,
        &nameid_converted
    )
    .execute(&state.db)
    .await?;

    sqlx::query!(
        "DELETE FROM counters WHERE category = 'name' AND id = ANY ($1)",
        &nameid_converted
    )
    .execute(&state.db)
    .await?;

    Ok(())
}

// stays here in case we need it for some reason, v1 upload endpoint is off though
#[allow(dead_code)]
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
            .await
            .inspect_err(|e| error!("get object: {e}"))?;

        info!("transferring {key} ({} bytes)", contents.content_length.unwrap_or(0));

        if let Err(e) = crate::v2::upload::upload_single(&state, contents.body.into_stream()).await {
            warn!("transfer failed: {e}");
        }

        state
            .s3
            .delete_object()
            .bucket(&state.bucket_name)
            .key(&key)
            .send()
            .await
            .inspect_err(|e| error!("delete object: {e}"))?;
    }

    Ok(response.next_continuation_token)
}

#[instrument(skip(state))]
async fn prune_cfc(cfc: i32, state: &AppState) -> crate::error::Result<()> {
    let undesirables = sqlx::query!(
        r#"
        WITH delete_batch AS (
            SELECT id FROM replay
            INNER JOIN replay_cfc c ON c.replay_id = replay.id
            WHERE c.cfc = $1
            ORDER BY c.score DESC, c.pull_time DESC, filesize DESC
            OFFSET $2
        )
        DELETE FROM replay USING delete_batch as del WHERE replay.id = del.id
        RETURNING replay.id, replay.path"#,
        cfc,
        MAX_REPLAYS_KEPT
    )
    .fetch_all(&state.db)
    .await?;

    bulk_delete(state, undesirables.into_iter().map(|u| u.path)).await
}

#[instrument(skip_all, fields(n = paths.len()))]
async fn bulk_delete<I: ExactSizeIterator<Item = String>>(state: &AppState, paths: I) -> crate::error::Result<()> {
    for (i, path) in paths.into_iter().enumerate() {
        let full_path = format!("blob/{path}.log");

        info!("deleting {full_path} #{i}");

        state
            .s3
            .delete_object()
            .bucket(&state.bucket_name)
            .key(full_path)
            .send()
            .await?;
    }

    Ok(())
}
