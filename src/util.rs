use std::fmt::Display;

use aws_sdk_s3::{
    config::http::HttpResponse, error::SdkError, operation::get_object::GetObjectError,
};
use axum::{
    body::Body,
    http::{
        HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use extend::ext;
use futures_core::TryStream;
use serde::Deserialize;

#[ext]
pub impl<'a> &'a str {
    fn try_strip_prefix(self, prefix: &str) -> &'a str {
        self.strip_prefix(prefix).unwrap_or(self)
    }

    fn try_strip_prefix_m(self, prefix: Option<&str>) -> &'a str {
        if let Some(p) = prefix {
            self.try_strip_prefix(p)
        } else {
            self
        }
    }

    fn try_strip_suffix(self, suffix: &str) -> &'a str {
        self.strip_suffix(suffix).unwrap_or(self)
    }
}

#[ext(name = OptionExt)]
pub impl<A> Option<A> {
    fn or_404(self) -> crate::error::Result<A> {
        self.or_404_with("Not found")
    }

    fn or_404_with<E: std::fmt::Debug + Display + 'static>(
        self,
        message: E,
    ) -> crate::error::Result<A> {
        self.ok_or_else(|| crate::error::VbmError::NotFound(message.to_string()))
    }
}

#[ext(name = SdkGetExt)]
pub impl<T> Result<T, SdkError<GetObjectError, HttpResponse>> {
    fn optional(self) -> Result<Option<T>, SdkError<GetObjectError, HttpResponse>> {
        match self {
            Ok(x) => Ok(Some(x)),
            Err(ref e) if let Some(GetObjectError::NoSuchKey(n)) = e.as_service_error() => {
                debug!("missing key: {n:?}");
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug, Deserialize)]
pub enum FilterCategory {
    #[serde(rename = "tt")]
    Territory,
    #[serde(rename = "cfc")]
    CFC,
    #[serde(rename = "oid")]
    ActorOID,
}

impl Display for FilterCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Territory => "tt",
                Self::CFC => "cfc",
                Self::ActorOID => "oid",
            }
        )
    }
}

pub struct Attachment {
    pub filename: String,
    pub content_type: String,
    pub body: Body,
}

impl Attachment {
    pub fn new<L: Into<String>, S: TryStream + Send + 'static>(name: L, body: S) -> Self
    where
        S::Ok: Into<Bytes>,
        S::Error: Into<Box<dyn std::error::Error + Send + Sync + 'static>>,
    {
        Self {
            filename: name.into(),
            content_type: "application/octet-stream".into(),
            body: Body::from_stream(body),
        }
    }

    pub fn content_type(mut self, i: impl Into<String>) -> Self {
        self.content_type = i.into();
        self
    }
}

impl IntoResponse for Attachment {
    fn into_response(self) -> axum::response::Response {
        let mut resp = Response::new(self.body);

        resp.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_str(&self.content_type).unwrap(),
        );
        let x = dbg!(format!(
            "attachment; filename*=UTF-8''{}",
            axum_extra::__private::utf8_percent_encode(
                &self.filename,
                axum_extra::__private::PATH_SEGMENT
            )
        ));
        resp.headers_mut()
            .insert(CONTENT_DISPOSITION, HeaderValue::from_str(&x).unwrap());

        resp
    }
}
