use axum::extract::ws::{CloseFrame, Message, WebSocketUpgrade, close_code};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

use laravel::config::Section;
use laravel::container::Inject;
use laravel::http::Request;

use crate::arena::{Game, Refused};
use crate::config::arena::Arena;

/// Largest message a viewer may send, as protocol/PROTOCOL.md sets it.
const MAX_MESSAGE_SIZE: usize = 512;

/// Upgrades the request to a WebSocket and streams the battle on it. Each IP address may hold only a
/// few sockets at once.
pub async fn show(ws: WebSocketUpgrade, arena: Section<Arena>, game: Inject<Game>, request: Request) -> Response {
    if !is_allowed_origin(&arena.client_url, &request) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let ip = request.ip();
    let game = Arc::<Game>::from(game);
    ws.max_message_size(MAX_MESSAGE_SIZE)
        .on_upgrade(move |mut socket| async move {
            // Browsers hide a refused handshake's reason, so a refused visitor is accepted and then told why.
            let _seat = match game.admit(ip) {
                Ok(seat) => seat,
                Err(refused) => {
                    tracing::warn!(%ip, %refused, "socket refused");
                    let reason = match refused {
                        Refused::Address => "Too many battles are open from your network. Close one and try again.",
                        Refused::Viewers => "The battle has all the viewers it can take. Try again soon.",
                    };
                    let frame = CloseFrame {
                        code: close_code::AGAIN,
                        reason: reason.into(),
                    };
                    let _ = socket.send(Message::Close(Some(frame))).await;
                    return;
                }
            };

            tracing::info!(%ip, "viewer socket opened");
            game.serve(socket).await;
        })
}

/// Browsers on the client's site or this server's own host may connect; other sites may not.
fn is_allowed_origin(client_url: &str, request: &Request) -> bool {
    let Some(origin) = request.header("origin") else {
        return true;
    };

    origin == origin_of(client_url) || request.header("host").is_some_and(|host| host_of(origin) == host)
}

pub(crate) fn origin_of(url: &str) -> &str {
    let host_start = url.find("://").map_or(0, |index| index + 3);
    url[host_start..].find('/').map_or(url, |end| &url[..host_start + end])
}

fn host_of(origin: &str) -> &str {
    origin.split_once("://").map_or(origin, |(_, host)| host)
}
