use actix_web::{
    HttpRequest, HttpResponse, get,
    http::header,
    web::{self, Data},
};
use maud::{Markup, Render, html};
use num_traits::FromPrimitive as _;

use crate::{
    AppState,
    auth::LoggedInUser,
    stream::ByteStreamStream,
    util::{Class, OptionExt, RenderExt as _, SdkGetExt},
    v1::list::webpage,
};

#[get("/", name = "v2/list")]
pub async fn list(
    _: LoggedInUser,
    st: Data<AppState>,
    req: HttpRequest,
) -> crate::error::Result<Markup> {
    let all = sqlx::query!(r#"SELECT * from replay"#)
        .fetch_all(&st.db)
        .await?;

    Ok(webpage(html! {
        ul {
            @for r in all {
                li {
                    a href=(req.url_for("v2/view", [&r.path])?) {
                        (r.path)
                    }
                }
            }
        }
    }))
}

#[get("/view/{key}", name = "v2/view")]
pub async fn view(
    _: LoggedInUser,
    st: Data<AppState>,
    req: HttpRequest,
    key: web::Path<String>,
) -> crate::error::Result<Markup> {
    let key = key.into_inner();

    let replay = sqlx::query!(
        r#"
            SELECT replay.player_class, replay.player_level,
                array(SELECT territory FROM replay_territory WHERE replay_id = replay.id ORDER BY territory) as "territory!",
                array(SELECT cfc FROM replay_cfc WHERE replay_id = replay.id ORDER BY cfc) as "cfc!",
                array(SELECT json_array(oid, nameid) FROM replay_actor WHERE replay_id = replay.id ORDER BY (oid, nameid)) as "actor!"
            FROM replay
            WHERE replay.path = $1
        "#,
        key,
        )
        .fetch_optional(&st.db)
        .await?
        .or_404()?;

    struct ReplayHeader {
        level: Option<i16>,
        class: Option<i16>,
    }

    impl Render for ReplayHeader {
        fn render(&self) -> Markup {
            html! {
                "L" (self.level.unwrap_or(0)) " "
                (self.class.and_then(Class::from_i16).unwrap_or(Class::ADV))
            }
        }
    }

    Ok(webpage(html! {
        a href=(req.url_for("v2/view", [&key])?) { (key) }
        " "
        a href=(req.url_for("v2/raw", [&key])?) { "[download]" }
        p { (ReplayHeader { level: replay.player_level, class: replay.player_class }) }
        p { "Territories: " (replay.territory.into_iter().map(|i| html! {
            span data-field="tt" data-value=(i) { (i) }
        }).interp(", ")) }
        p { "CFCs: " (replay.cfc.into_iter().map(|i| html! {
            span data-field="cfc" data-value=(i) { (i) }
        }).interp(", ")) }
        p { "Actors: " (replay.actor.into_iter().map(|i| {
            let [x,y] = i.as_array().unwrap().as_slice() else {
                return Markup::default();
            };
            html! {
                span data-field="nameid" data-value=(y) { (format!("{:#X}", x.as_u64().unwrap())) }
            }
        }).interp(", ")) }
    }))
}

#[get("/raw/{key}", name = "v2/raw")]
pub async fn raw(
    _: LoggedInUser,
    st: Data<AppState>,
    key: web::Path<String>,
) -> crate::error::Result<HttpResponse> {
    let key = key.into_inner();

    let obj = st
        .s3
        .get_object()
        .bucket(&st.bucket_name)
        .key(format!("blob/{key}.log"))
        .send()
        .await
        .optional()?
        .or_404()?;

    Ok(HttpResponse::Ok()
        .append_header((
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{key}.log\""),
        ))
        .streaming(ByteStreamStream::new(obj.body)))
}
