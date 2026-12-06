use std::net::SocketAddr;

use app::testing::{CLIENT_URL, LINK_SECRET};
use futures_util::{SinkExt, StreamExt};
use laravel::testing::prelude::*;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};

#[laravel::test]
async fn the_home_page_redirects_to_the_client(app: Application) {
    app.get("/").await.assert_redirect_to(CLIENT_URL);
}

#[tokio::test]
async fn the_game_socket_echoes_messages() {
    let address = serve().await;
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{address}/ws"))
        .await
        .unwrap();

    socket.send(Message::binary(vec![1, 2, 3])).await.unwrap();

    assert_eq!(socket.next().await.unwrap().unwrap(), Message::binary(vec![1, 2, 3]));
}

#[tokio::test]
async fn the_link_refuses_a_wrong_secret() {
    let address = serve().await;

    let error = tokio_tungstenite::connect_async(link_request(address, "wrong"))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http(response) if response.status() == 401));
}

#[tokio::test]
async fn the_link_accepts_the_shared_secret() {
    let address = serve().await;
    let (mut socket, _) = tokio_tungstenite::connect_async(link_request(address, LINK_SECRET))
        .await
        .unwrap();

    socket.send(Message::text("ping")).await.unwrap();

    assert_eq!(socket.next().await.unwrap().unwrap(), Message::text("ping"));
}

async fn serve() -> SocketAddr {
    let app = app::testing::create();
    app.boot().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.into_router().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await });
    address
}

fn link_request(address: SocketAddr, secret: &str) -> tokio_tungstenite::tungstenite::handshake::client::Request {
    let mut request = format!("ws://{address}/link").into_client_request().unwrap();
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {secret}").parse().unwrap());
    request
}
