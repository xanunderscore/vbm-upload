use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use futures_util::TryStreamExt as _;

use crate::{AppState, stream::ByteStreamStream};

pub async fn v2_migrate(state: AppState) -> crate::error::Result<()> {
    let mut token: Option<String> = None;
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();

    ctrlc::set_handler(move || {
        info!("ctrl-c, canceling after upload finishes");
        r.store(false, Ordering::SeqCst);
    })
    .expect("handler install failed");

    loop {
        let Some(next_token) = upload_page(&state, &running, token.take()).await? else {
            return Ok(());
        };

        token = Some(next_token);
    }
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

    if response.contents().is_empty() {
        info!("reached end of bucket");
        return Ok(None);
    }

    let next_token = response
        .next_continuation_token
        .expect("no continuation token");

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

        crate::v2::upload::upload_single(
            &state,
            ByteStreamStream::new(contents.body)
                .map_err(|e| crate::error::VbmError::Other(e.into())),
        )
        .await?;

        state
            .s3
            .delete_object()
            .bucket(&state.bucket_name)
            .key(&key)
            .send()
            .await?;
    }

    Ok(Some(next_token))
}
