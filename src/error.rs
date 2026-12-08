use actix_multipart::MultipartError;
use actix_web::{ResponseError, error::UrlGenerationError, http::StatusCode};
use aws_sdk_s3::{error::SdkError, primitives::ByteStreamError};
use oauth2::reqwest;
use thiserror::Error;

pub type Result<T, E = VbmError> = std::result::Result<T, E>;

#[derive(Error, Debug)]
pub enum VbmError {
    #[error("{0}")]
    Http(#[from] actix_web::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Payload(#[from] actix_web::error::PayloadError),
    #[error("{0}")]
    ByteStream(#[from] ByteStreamError),
    #[error("{0}")]
    Url(#[from] UrlGenerationError),
    #[error("{0}")]
    S3(Box<dyn std::error::Error>),
    #[error("{0}")]
    Sql(#[from] sqlx::Error),
    #[error("{0}")]
    Reqwest(#[from] reqwest::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Multipart(#[from] MultipartError),
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    NotFound(String),
}

impl<E: std::error::Error + 'static, R: std::fmt::Debug + 'static> From<SdkError<E, R>>
    for VbmError
{
    fn from(value: SdkError<E, R>) -> Self {
        Self::S3(Box::new(value))
    }
}

impl<'a> From<&'a str> for VbmError {
    fn from(value: &'a str) -> Self {
        Self::BadRequest(value.into())
    }
}

impl From<String> for VbmError {
    fn from(value: String) -> Self {
        Self::BadRequest(value)
    }
}

impl ResponseError for VbmError {
    fn status_code(&self) -> actix_web::http::StatusCode {
        match self {
            VbmError::Http(error) => error.as_response_error().status_code(),
            VbmError::Payload(p) => p.status_code(),
            VbmError::BadRequest(_) => StatusCode::BAD_REQUEST,
            VbmError::NotFound(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
