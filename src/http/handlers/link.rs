use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use laravel::config::Section;
use laravel::container::Inject;
use laravel::http::Request;
use subtle::ConstantTimeEq;

use crate::arena::Game;
use crate::config::arena::Arena;

/// Largest link message: a full tick of 128 players and 1024 events stays well under it.
const MAX_LINK_MESSAGE: usize = 1 << 20;

/// Runs the arena link for the Gopherz server when it presents the shared secret.
pub async fn show(ws: WebSocketUpgrade, arena: Section<Arena>, game: Inject<Game>, request: Request) -> Response {
    if !is_peer(&arena, &request) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    let game = Arc::<Game>::from(game);
    ws.max_message_size(MAX_LINK_MESSAGE)
        .on_upgrade(move |socket| game.attach(socket))
}

/// Echoes every message back so `link:probe` can time the link without replacing the live session.
pub async fn probe(ws: WebSocketUpgrade, arena: Section<Arena>, request: Request) -> Response {
    if !is_peer(&arena, &request) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    ws.on_upgrade(echo)
}

async fn echo(mut socket: WebSocket) {
    while let Some(Ok(message)) = socket.recv().await {
        // Axum queues the Close reply; keep receiving so it is flushed before the stream ends.
        if matches!(message, Message::Close(_)) {
            continue;
        }
        if socket.send(message).await.is_err() {
            return;
        }
    }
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
