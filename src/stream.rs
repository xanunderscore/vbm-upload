use aws_sdk_s3::primitives::ByteStream;
use axum::body::{Body, Bytes};
use extend::ext;
use futures_core::Stream;
use futures_util::TryStreamExt;
use tokio::io::{AsyncBufRead, AsyncRead};
use tokio_util::io::StreamReader;

use crate::error::VbmError;

#[ext]
pub impl Body {
    fn into_async_read(self) -> impl AsyncBufRead {
        StreamReader::new(self.into_data_stream().map_err(io_error))
    }
}

pub fn io_error<E: Into<Box<dyn std::error::Error + Send + Sync + 'static>>>(
    err: E,
) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, err)
}
