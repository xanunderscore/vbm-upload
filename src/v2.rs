use actix_web::Scope;

pub mod list;
pub mod upload;

pub fn v2(scope: Scope) -> Scope {
    scope
        .service(upload::post_upload)
        .service(upload::put_upload)
        .service(list::list)
}
