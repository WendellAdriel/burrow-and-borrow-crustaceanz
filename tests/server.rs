use std::net::SocketAddr;

use app::testing::{CLIENT_URL, LINK_SECRET};
use futures_util::{SinkExt, StreamExt};
use laravel::testing::prelude::*;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::{Error, Message};

#[laravel::test]
async fn the_home_page_redirects_to_the_client(app: Application) {
    app.get("/").await.assert_redirect_to(CLIENT_URL);
}

#[laravel::test]
async fn the_game_socket_echoes_messages_from_the_client(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", Some(CLIENT_URL), None))
        .await
        .unwrap();

    socket.send(Message::binary(vec![1, 2, 3])).await.unwrap();

    assert_eq!(socket.next().await.unwrap().unwrap(), Message::binary(vec![1, 2, 3]));
}

#[laravel::test]
async fn the_game_socket_refuses_other_sites(app: Application) {
    let address = serve(app).await;

    let error = tokio_tungstenite::connect_async(request(address, "/ws", Some("https://evil.test"), None))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http(response) if response.status() == 403));
}

#[laravel::test]
async fn the_game_socket_answers_a_close(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    socket.send(Message::Close(None)).await.unwrap();

    assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
}

#[laravel::test]
async fn the_link_refuses_a_missing_secret(app: Application) {
    let address = serve(app).await;

    let error = tokio_tungstenite::connect_async(request(address, "/link", None, None))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http(response) if response.status() == 401));
}

#[laravel::test]
async fn the_link_refuses_a_wrong_secret(app: Application) {
    let address = serve(app).await;

    let error = tokio_tungstenite::connect_async(request(address, "/link", None, Some("wrong")))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http(response) if response.status() == 401));
}

#[laravel::test]
async fn the_link_accepts_the_shared_secret(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/link", None, Some(LINK_SECRET)))
        .await
        .unwrap();

    socket.send(Message::text("ping")).await.unwrap();

    assert_eq!(socket.next().await.unwrap().unwrap(), Message::text("ping"));
}

async fn serve(app: Application) -> SocketAddr {
    app.boot().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.into_router().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await });
    address
}

fn request(address: SocketAddr, path: &str, origin: Option<&str>, secret: Option<&str>) -> Request {
    let mut request = format!("ws://{address}{path}").into_client_request().unwrap();
    if let Some(origin) = origin {
        request.headers_mut().insert("origin", origin.parse().unwrap());
    }
    if let Some(secret) = secret {
        request
            .headers_mut()
            .insert("authorization", format!("Bearer {secret}").parse().unwrap());
    }
    request
}
