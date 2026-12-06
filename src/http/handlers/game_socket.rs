use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use laravel::config::Section;
use laravel::http::Request;

use crate::config::arena::Arena;

/// Largest message a player may send; game input is a few bytes.
const MAX_MESSAGE_SIZE: usize = 4 << 10;

pub async fn show(ws: WebSocketUpgrade, arena: Section<Arena>, request: Request) -> Response {
    if !is_allowed_origin(&arena.client_url, &request) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let ip = request.ip();
    ws.max_message_size(MAX_MESSAGE_SIZE)
        .on_upgrade(move |socket| async move {
            tracing::info!(%ip, "game socket opened");
            echo(socket).await;
        })
}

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
