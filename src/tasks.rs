use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aws_sdk_s3::types::ObjectAttributes;

use crate::AppState;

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

        let Ok(bytes) = i32::try_from(
            size.object_size
                .expect("size was missing from GetObject response"),
        ) else {
            info!("object size doesn't fit in an i32, gee whilikers");
            continue;
        };

        sqlx::query!(
            "UPDATE replay SET filesize = $1 WHERE id = $2",
            bytes,
            missing.id
        )
        .execute(&state.db)
        .await?;
        info!("updated {}", missing.id);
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

        info!(
            "transferring {key} ({} bytes)",
            contents.content_length.unwrap_or(0)
        );

        crate::v2::upload::upload_single(&state, contents.body.into_async_read()).await?;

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
