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

pin_project! {
    pub struct BodyStream<S> {
        #[pin] inner: S
    }
}

// these constraints are useless, as the body stream is never passed to another thread
unsafe impl<S> Send for BodyStream<S> {}
unsafe impl<S> Sync for BodyStream<S> {}

impl<S> From<S> for BodyStream<S> {
    fn from(value: S) -> Self {
        Self { inner: value }
    }
}

impl<E, S: Stream<Item = Result<Bytes, E>>> http_body::Body for BodyStream<S> {
    type Data = Bytes;

    type Error = E;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        self.project()
            .inner
            .try_poll_next(cx)
            .map(|v| v.map(|v1| v1.map(Frame::data)))
    }
}
