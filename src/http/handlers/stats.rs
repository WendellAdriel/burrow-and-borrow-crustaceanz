use axum::Json;
use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL};
use axum::response::{IntoResponse, Response};
use laravel::config::Section;
use laravel::container::Inject;

use crate::arena::Game;
use crate::config::arena::Arena;
use crate::http::handlers::game_socket::origin_of;

/// Returns the battle so far on both sides, so the client's watch page can show it.
pub async fn show(arena: Section<Arena>, game: Inject<Game>) -> Response {
    let headers = [
        (ACCESS_CONTROL_ALLOW_ORIGIN, origin_of(&arena.client_url).to_owned()),
        (CACHE_CONTROL, "no-store".to_owned()),
    ];

    (headers, Json(game.stats())).into_response()
}
