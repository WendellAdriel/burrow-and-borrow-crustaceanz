use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

use laravel::config::Section;
use laravel::container::Inject;
use laravel::http::Request;

use crate::arena::Game;
use crate::config::arena::Arena;

/// Largest message a player may send, as protocol/PROTOCOL.md sets it.
const MAX_MESSAGE_SIZE: usize = 512;

/// Upgrades the request to a WebSocket and plays the visitor's game on it. Each IP address may hold
/// only a few sockets at once.
pub async fn show(ws: WebSocketUpgrade, arena: Section<Arena>, game: Inject<Game>, request: Request) -> Response {
    if !is_allowed_origin(&arena.client_url, &request) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let ip = request.ip();
    let game = Arc::<Game>::from(game);
    ws.max_message_size(MAX_MESSAGE_SIZE)
        .on_upgrade(move |mut socket| async move {
            // Browsers hide a refused handshake's reason, so a refused visitor is accepted and then told why.
            let Some(_seat) = game.admit(ip) else {
                tracing::warn!(%ip, "socket refused: the address holds too many games");
                let reason = "Too many games are open from your network. Close one and try again.";
                let frame = CloseFrame {
                    code: close_code::AGAIN,
                    reason: reason.into(),
                };
                let _ = socket.send(Message::Close(Some(frame))).await;
                return;
            };

            tracing::info!(%ip, "game socket opened");
            game.serve(socket).await;
        })
}

/// Serves the link until Phase 4 replaces it.
pub(crate) async fn echo(mut socket: WebSocket) {
    while let Some(Ok(message)) = socket.recv().await {
        // Axum queues the Close reply; keep receiving so it is flushed before the stream ends...
        if matches!(message, Message::Close(_)) {
            continue;
        }
        if socket.send(message).await.is_err() {
            return;
        }
    }
}

/// Browsers on the client's site or this server's own host may connect; other sites may not.
fn is_allowed_origin(client_url: &str, request: &Request) -> bool {
    let Some(origin) = request.header("origin") else {
        return true;
    };

    origin == origin_of(client_url) || request.header("host").is_some_and(|host| host_of(origin) == host)
}

fn origin_of(url: &str) -> &str {
    let host_start = url.find("://").map_or(0, |index| index + 3);
    url[host_start..].find('/').map_or(url, |end| &url[..host_start + end])
}

fn host_of(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, host)| host)
}
