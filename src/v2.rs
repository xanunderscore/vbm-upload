use std::cell::Cell;

use actix_web::{Scope, get, web::Data};
use maud::{Markup, Render, html};
use oauth2::reqwest;
use url::Url;

use crate::{AppState, list::webpage};

pub mod list;
pub mod upload;

pub fn v2(scope: Scope) -> Scope {
    scope.service(upload::upload).service(list::list)
}
