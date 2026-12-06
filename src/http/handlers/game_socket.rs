use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use laravel::http::Request;

pub async fn show(ws: WebSocketUpgrade, request: Request) -> Response {
    let ip = request.ip();
    ws.on_upgrade(move |socket| async move {
        tracing::info!(%ip, "game socket opened");
        echo(socket).await;
    })
}

pub(crate) async fn echo(mut socket: WebSocket) {
    while let Some(Ok(message)) = socket.recv().await {
        if matches!(message, Message::Close(_)) {
            return;
        }
        if socket.send(message).await.is_err() {
            return;
        }
    }
}
