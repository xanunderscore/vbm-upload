use std::{cell::Cell, fmt::Display};

use aws_sdk_s3::{
    config::http::HttpResponse, error::SdkError, operation::get_object::GetObjectError,
};
use extend::ext;
use maud::{Markup, Render, html};
use num_derive::FromPrimitive;
use serde::Deserialize;
use url::{Url, UrlQuery};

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

struct Interp<A, B> {
    items: Cell<Option<A>>,
    interp: B,
}

impl<A: Render, B: Render, I: IntoIterator<Item = A>> Render for Interp<I, B> {
    fn render(&self) -> Markup {
        let items = self.items.take().expect("render() was called already");
        html! {
            @for (index, item) in items.into_iter().enumerate() {
                @if index > 0 {
                    (&self.interp)
                }
                (item)
            }
        }
    }
}

#[ext(name = RenderExt)]
pub impl<A: Render, B: Render, I: IntoIterator<Item = A>> I {
    fn interp(self, interp: B) -> impl Render {
        Interp {
            items: Cell::new(Some(self)),
            interp,
        }
    }
}

#[ext(name = OptionExt)]
pub impl<A> Option<A> {
    fn or_404(self) -> actix_web::error::Result<A> {
        self.or_404_with("Not found")
    }

    fn or_404_with<E: std::fmt::Debug + Display + 'static>(
        self,
        message: E,
    ) -> actix_web::error::Result<A> {
        self.ok_or_else(|| actix_web::error::ErrorNotFound(message))
    }
}

pub trait Http404Ext: Sized {
    fn filter_404<F: FnOnce(&Self) -> bool>(self, filter: F) -> actix_web::error::Result<Self> {
        Some(self).filter(filter).or_404()
    }

    #[allow(dead_code)]
    fn filter_404_with<E: std::fmt::Debug + Display + 'static, F: FnOnce(&Self) -> bool>(
        self,
        message: E,
        filter: F,
    ) -> actix_web::error::Result<Self> {
        Some(self).filter(filter).or_404_with(message)
    }
}

impl<A> Http404Ext for A {}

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

#[ext]
pub impl Url {
    fn with_query<F: FnOnce(&mut form_urlencoded::Serializer<'_, UrlQuery<'_>>)>(
        mut self,
        f: F,
    ) -> Self {
        f(self.query_pairs_mut().clear());
        self
    }
}

#[repr(u8)]
#[derive(FromPrimitive, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    ADV = 0,
    GLA = 1,
    PGL = 2,
    MRD = 3,
    LNC = 4,
    ARC = 5,
    CNJ = 6,
    THM = 7,
    CRP = 8,
    BSM = 9,
    ARM = 10,
    GSM = 11,
    LTW = 12,
    WVR = 13,
    ALC = 14,
    CUL = 15,
    MIN = 16,
    BTN = 17,
    FSH = 18,
    PLD = 19,
    MNK = 20,
    WAR = 21,
    DRG = 22,
    BRD = 23,
    WHM = 24,
    BLM = 25,
    ACN = 26,
    SMN = 27,
    SCH = 28,
    ROG = 29,
    NIN = 30,
    MCH = 31,
    DRK = 32,
    AST = 33,
    SAM = 34,
    RDM = 35,
    BLU = 36,
    GNB = 37,
    DNC = 38,
    RPR = 39,
    SGE = 40,
    VPR = 41,
    PCT = 42,
    BST = 43,
}

impl Display for Class {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

// #[derive(Debug, Deserialize)]
// pub enum FilterCategory {
//     #[serde(rename = "tt")]
//     Territory,
//     #[serde(rename = "cfc")]
//     CFC,
//     #[serde(rename = "oid")]
//     ActorOID,
// }
