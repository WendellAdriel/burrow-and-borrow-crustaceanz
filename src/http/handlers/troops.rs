use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL};
use axum::response::{IntoResponse, Response};
use laravel::config::Section;
use laravel::container::Inject;
use laravel::http::Request;
use serde_json::json;

use crate::arena::{Faction, Game, NotAdded, tag};
use crate::config::arena::Arena;
use crate::http::handlers::game_socket::origin_of;

/// Adds a Crustacean for the viewer: one a second per IP address, while Crustaceanz is under its
/// cap. Only the client's pages, or callers sending no Origin, may add troops.
pub async fn store(arena: Section<Arena>, game: Inject<Game>, request: Request) -> Response {
    let origin = origin_of(&arena.client_url).to_owned();
    if request.header("origin").is_some_and(|sent| sent != origin) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let game = Arc::<Game>::from(game);
    let (status, body) = match game.reinforce(request.ip()) {
        Ok(troop) => (
            StatusCode::CREATED,
            json!({
                "id": troop.id,
                "tag": tag(Faction::Crustaceanz, troop.adjective, troop.noun),
                "faction": Faction::Crustaceanz,
                "x": troop.x,
                "y": troop.y,
            }),
        ),
        Err(NotAdded::Wait(seconds)) => (
            StatusCode::TOO_MANY_REQUESTS,
            json!({
                "message": "one troop a second, try again shortly",
                // At most a second, so the cast cannot overflow.
                "retryAfterMillis": (seconds * 1000.0).ceil() as u64,
            }),
        ),
        Err(NotAdded::Full) => (
            StatusCode::CONFLICT,
            json!({ "message": format!("Crustaceanz is at its cap of {} troops", game.max_troops()) }),
        ),
    };
    let headers = [
        (ACCESS_CONTROL_ALLOW_ORIGIN, origin),
        (CACHE_CONTROL, "no-store".to_owned()),
    ];

    (status, headers, Json(body)).into_response()
}
