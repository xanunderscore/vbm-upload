use actix_web::web::Bytes;
use aws_sdk_s3::primitives::{ByteStream, ByteStreamError};
use futures_core::{Stream, TryStream};
use http_body::Frame;
use pin_project_lite::pin_project;

pin_project! {
    pub struct ByteStreamStream {
        #[pin]
        inner: ByteStream
    }
}

impl ByteStreamStream {
    pub fn new(b: ByteStream) -> Self {
        Self { inner: b }
    }
}

impl Stream for ByteStreamStream {
    type Item = Result<Bytes, ByteStreamError>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        ByteStream::poll_next(self.project().inner, cx)
    }
}
