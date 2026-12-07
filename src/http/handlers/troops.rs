use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL};
use axum::response::{IntoResponse, Response};
use laravel::config::Section;
use laravel::container::Inject;
use laravel::http::{Query, Request};
use serde_json::json;

use crate::arena::{Faction, Game, NotAdded, Troop, class_named, tag};
use crate::config::arena::Arena;
use crate::http::handlers::game_socket::origin_of;

/// The class a viewer asks for, a grunt when left out.
#[laravel::query]
pub struct Choice {
    #[default = "grunt".to_owned()]
    class: String,
}

/// Adds a Crustacean of the class in `?class=` for the viewer, with each class's wait per IP address,
/// while Crustaceanz is under its cap. Only the client's pages, or callers sending no Origin, may
/// add troops.
pub async fn store(
    Query(choice): Query<Choice>,
    arena: Section<Arena>,
    game: Inject<Game>,
    request: Request,
) -> Response {
    let origin = origin_of(&arena.client_url).to_owned();
    if request.header("origin").is_some_and(|sent| sent != origin) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let game = Arc::<Game>::from(game);
    let (status, body) = match class_named(&choice.class) {
        Some(class) => added_body(game.reinforce(request.ip(), class), &choice.class, &game),
        None => (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "message": "unknown class, use grunt, heavy, scout, sniper or medic" }),
        ),
    };
    let headers = [
        (ACCESS_CONTROL_ALLOW_ORIGIN, origin),
        (CACHE_CONTROL, "no-store".to_owned()),
    ];

    (status, headers, Json(body)).into_response()
}

/// The status and body for an add of the class.
fn added_body(added: Result<Troop, NotAdded>, class: &str, game: &Game) -> (StatusCode, serde_json::Value) {
    match added {
        Ok(troop) => (
            StatusCode::CREATED,
            json!({
                "id": troop.id,
                "tag": tag(Faction::Crustaceanz, troop.adjective, troop.noun),
                "faction": Faction::Crustaceanz,
                "class": class,
                "x": troop.x,
                "y": troop.y,
            }),
        ),
        Err(NotAdded::Wait(seconds)) => (
            StatusCode::TOO_MANY_REQUESTS,
            json!({
                "message": format!("wait before adding another {class}"),
                // At most five seconds, so the cast cannot overflow.
                "retryAfterMillis": (seconds * 1000.0).ceil() as u64,
            }),
        ),
        Err(NotAdded::Full) => (
            StatusCode::CONFLICT,
            json!({ "message": format!("Crustaceanz is at its cap of {} troops", game.max_troops()) }),
        ),
        Err(NotAdded::ClassFull) => (
            StatusCode::CONFLICT,
            json!({ "message": "Crustaceanz already has its 20 heavies" }),
        ),
    }
}
