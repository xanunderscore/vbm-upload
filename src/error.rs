use async_zip::error::ZipError;
use aws_sdk_s3::error::SdkError;
use aws_sdk_s3::primitives::ByteStreamError;
use axum::http::StatusCode;
use axum::http::header::InvalidHeaderValue;
use axum::response::{IntoResponse, Redirect};
use axum_extra::extract::multipart::MultipartError;
use oauth2::{RequestTokenError, reqwest};
use std::error::Error as StdError;
use thiserror::Error;

use crate::replay::classifier::ClassifierError;

pub type Result<T, E = VbmError> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum VbmError {
    #[error("{0}")]
    Other(eyre::Error),
    #[error("Unauthorized")]
    Unauthorized,
    #[error("Access denied")]
    Forbidden,
    #[error("{0}")]
    NotFound(String),
    #[allow(dead_code)]
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}: {1}")]
    Plain(StatusCode, &'static str),
    #[error("{0}")]
    Classifier(#[from] ClassifierError),
}

impl From<(StatusCode, &'static str)> for VbmError {
    fn from((a, b): (StatusCode, &'static str)) -> Self {
        Self::Plain(a, b)
    }
}

macro_rules! impl_other {
    ($t:ty) => {
        impl From<$t> for VbmError {
            fn from(value: $t) -> Self {
                Self::Other(value.into())
            }
        }
    };
    ({$($constraints:tt)+}, $t:ty) => {
        impl<$($constraints)+> From<$t> for VbmError {
            fn from(value: $t) -> Self {
                Self::Other(value.into())
            }
        }
    }
}

impl_other!({ E: StdError + Send + Sync, T: oauth2::ErrorResponse + Send + Sync }, RequestTokenError<E, T>);
impl_other!({ E: StdError + Send + Sync + 'static, R: std::fmt::Debug + Send + Sync + 'static }, SdkError<E, R>);
impl_other!(InvalidHeaderValue);
impl_other!(reqwest::Error);
impl_other!(sqlx::Error);
impl_other!(std::io::Error);
impl_other!(MultipartError);
impl_other!(serde_json::Error);
impl_other!(tower_sessions::session::Error);
impl_other!(ByteStreamError);
impl_other!(ZipError);

impl IntoResponse for VbmError {
    fn into_response(self) -> axum::response::Response {
        match self {
            VbmError::Other(r) => {
                error!("{r:?}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "An error occurred while processing the request.",
                )
                    .into_response()
            }
            VbmError::NotFound(n) => (StatusCode::NOT_FOUND, n).into_response(),
            VbmError::BadRequest(n) => (StatusCode::BAD_REQUEST, n).into_response(),
            VbmError::Forbidden => (StatusCode::FORBIDDEN, "Access denied").into_response(),
            VbmError::Unauthorized => Redirect::temporary("/login").into_response(),
            VbmError::Plain(a, b) => (a, b).into_response(),
            VbmError::Classifier(c) => {
                error!("{c:?}");
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "The request body was malformed.",
                )
                    .into_response()
            }
        }
    }
}
