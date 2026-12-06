use axum::extract::ws::WebSocketUpgrade;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use laravel::config::Section;
use laravel::http::Request;
use subtle::ConstantTimeEq;

use crate::config::arena::Arena;
use crate::http::handlers::game_socket::echo;

pub async fn show(ws: WebSocketUpgrade, arena: Section<Arena>, request: Request) -> Response {
    if !is_peer(&arena, &request) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    ws.on_upgrade(echo)
}

fn is_peer(arena: &Arena, request: &Request) -> bool {
    let Some(secret) = arena.link_secret.as_deref() else {
        return false;
    };
    let Some(token) = request.bearer_token() else {
        return false;
    };

    token.as_bytes().ct_eq(secret.as_bytes()).into()
}
