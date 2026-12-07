use std::net::SocketAddr;
use std::sync::Arc;

use app::arena::{FLAG_HUMAN, Game, LinkTick, Player, decode_link_tick, encode_link_tick};
use app::testing::{CLIENT_URL, LINK_SECRET};
use futures_util::{SinkExt, StreamExt};
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

#[laravel::test]
async fn the_home_page_redirects_to_the_client(app: Application) {
    app.get("/").await.assert_redirect_to(CLIENT_URL);
}

#[laravel::test]
async fn the_step_tick_advances_the_arena(app: Application) {
    app.tick("arena-step").await.unwrap();
    app.tick("arena-meter").await.unwrap();

    assert_eq!(app.resolve::<Game>().await.meter().unwrap().players, 20, "the 20 bots");
}

#[laravel::test]
async fn a_player_joins_and_receives_frames(app: Application) {
    let game = Arc::<Game>::from(app.resolve::<Game>().await);
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    socket
        .send(Message::text(r#"{"type":"join","name":"  Ferris  "}"#))
        .await
        .unwrap();
    let welcome: Value = serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(
        (
            &welcome["type"],
            &welcome["name"],
            &welcome["faction"],
            &welcome["protocol"]
        ),
        (&json!("welcome"), &json!("Ferris"), &json!("crustaceanz"), &json!(1)),
    );
    assert_ne!(
        welcome["id"].as_u64().unwrap() & 0x8000_0000,
        0,
        "Crustaceanz IDs carry the top bit"
    );

    game.step();

    let frame = socket.next().await.unwrap().unwrap();
    assert!(
        matches!(&frame, Message::Binary(data) if data.first() == Some(&1)),
        "got {frame:?}"
    );
}

#[laravel::test]
async fn a_socket_that_does_not_join_first_is_closed(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    socket.send(Message::binary(vec![1, 0, 0, 0, 0, 0, 0])).await.unwrap();

    assert!(matches!(socket.next().await, Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1008));
}

#[laravel::test]
async fn a_socket_that_floods_the_server_is_closed(app: Application) {
    let address = serve(app).await;
    let mut socket = joined(address).await;

    for _ in 0..300 {
        if socket.send(Message::binary(vec![1, 0, 0, 0, 0, 0, 0])).await.is_err() {
            break;
        }
    }

    let closed = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Close(frame))) => return frame,
                Some(Ok(_)) => {}
                _ => return None,
            }
        }
    });
    let frame = closed
        .await
        .expect("the socket stayed open")
        .expect("closed without a reason");
    assert_eq!((u16::from(frame.code), frame.reason.as_str()), (1008, "slow down"));
}

/// A stalled connection delivers its queued input at once, and play then goes on at the client's pace.
#[laravel::test]
async fn a_socket_that_catches_up_after_a_stall_stays_open(app: Application) {
    let address = serve(app).await;
    let mut socket = joined(address).await;

    for _ in 0..200 {
        socket.send(Message::binary(vec![1, 0, 0, 0, 0, 0, 0])).await.unwrap();
    }
    let next = tokio::time::timeout(std::time::Duration::from_millis(1500), socket.next()).await;
    assert!(next.is_err(), "a 200 message burst ended the socket with {next:?}");

    for _ in 0..60 {
        socket.send(Message::binary(vec![1, 0, 0, 0, 0, 0, 0])).await.unwrap();
    }
    let next = tokio::time::timeout(std::time::Duration::from_millis(300), socket.next()).await;
    assert!(
        next.is_err(),
        "60 more messages a second later ended the socket with {next:?}"
    );
}

#[laravel::test]
async fn one_address_past_its_share_is_told_why(app: Application) {
    let address = serve(app).await;
    let mut sockets = Vec::new();
    for _ in 0..20 {
        sockets.push(joined(address).await);
    }

    let (mut extra, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    assert!(matches!(
        extra.next().await,
        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1013 && frame.reason.contains("Too many games")
    ));
}

#[laravel::test]
async fn a_ping_is_answered_with_a_pong_right_after_the_next_frame(app: Application) {
    let game = Arc::<Game>::from(app.resolve::<Game>().await);
    let address = serve(app).await;
    let mut socket = joined(address).await;
    socket.send(Message::text(r#"{"type":"ping"}"#)).await.unwrap();

    // The ping and the step race, so the world steps until the pong comes.
    let mut before = None;
    let mut pong = false;
    'stepping: for _ in 0..40 {
        game.step();
        while let Ok(Some(Ok(message))) =
            tokio::time::timeout(std::time::Duration::from_millis(50), socket.next()).await
        {
            if message.to_text().is_ok_and(|text| text == r#"{"type":"pong"}"#) {
                pong = true;
                break 'stepping;
            }
            before = Some(message);
        }
    }

    assert!(pong, "no pong");
    assert!(
        matches!(before, Some(Message::Binary(_))),
        "the pong followed {before:?}, want a frame"
    );
}

#[laravel::test]
async fn a_join_with_no_name_is_closed_with_a_reason(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    socket
        .send(Message::text(r#"{"type":"join","name":"  "}"#))
        .await
        .unwrap();

    assert!(matches!(
        socket.next().await,
        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1008 && frame.reason.as_str() == "pick a name to play"
    ));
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
async fn the_link_greets_the_peer_and_refuses_another_faction(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/link", None, Some(LINK_SECRET)))
        .await
        .unwrap();

    assert_eq!(
        socket.next().await.unwrap().unwrap(),
        Message::text(r#"{"type":"hello","protocol":1,"faction":"crustaceanz"}"#)
    );
    socket
        .send(Message::text(
            r#"{"type":"hello","protocol":1,"faction":"crustaceanz"}"#,
        ))
        .await
        .unwrap();

    assert!(matches!(socket.next().await, Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1008));
}

#[laravel::test]
async fn the_link_carries_ticks_both_ways(app: Application) {
    let game = Arc::<Game>::from(app.resolve::<Game>().await);
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/link", None, Some(LINK_SECRET)))
        .await
        .unwrap();
    socket.next().await.unwrap().unwrap();
    socket
        .send(Message::text(r#"{"type":"hello","protocol":1,"faction":"gopherz"}"#))
        .await
        .unwrap();
    let gopher = Player {
        id: 7,
        x: 100.0,
        y: 100.0,
        angle: 0.0,
        hp: 100,
        flags: FLAG_HUMAN,
        name: "Ada".to_owned(),
    };
    let mut buf = Vec::new();
    encode_link_tick(
        &mut buf,
        &LinkTick {
            tick: 1,
            players: vec![gopher],
            events: Vec::new(),
        },
    );
    socket.send(Message::binary(buf)).await.unwrap();

    let tick = loop {
        game.step();
        if let Some(Ok(Message::Binary(data))) = socket.next().await {
            break decode_link_tick(&data).unwrap();
        }
    };
    game.measure().unwrap();

    assert!(!tick.players.is_empty() && tick.players.iter().all(|player| player.id & 0x8000_0000 != 0));
    assert!(game.stats().link_up);
}

#[laravel::test]
async fn a_new_link_session_ends_the_old_one(app: Application) {
    let game = Arc::<Game>::from(app.resolve::<Game>().await);
    let address = serve(app).await;
    let mut old = link(address).await;

    let _new = link(address).await;

    let ended = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            match old.next().await {
                Some(Ok(Message::Binary(_) | Message::Ping(_))) => game.step(),
                _ => return,
            }
        }
    });
    assert!(ended.await.is_ok(), "the old session is still open");
    game.measure().unwrap();
    assert!(game.stats().link_up, "ending the old session dropped the new one");
}

#[laravel::test]
async fn the_link_probe_echoes_with_the_shared_secret(app: Application) {
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/link/probe", None, Some(LINK_SECRET)))
        .await
        .unwrap();

    socket.send(Message::binary(vec![1, 2, 3])).await.unwrap();

    assert_eq!(socket.next().await.unwrap().unwrap(), Message::binary(vec![1, 2, 3]));
}

#[laravel::test]
async fn the_link_probe_refuses_a_wrong_secret(app: Application) {
    let address = serve(app).await;

    let error = tokio_tungstenite::connect_async(request(address, "/link/probe", None, Some("wrong")))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http(response) if response.status() == 401));
}

#[laravel::test]
async fn stats_let_the_client_read_both_factions(app: Application) {
    let response = app.get("/stats").await;

    response
        .assert_ok()
        .assert_header("access-control-allow-origin", CLIENT_URL);
    let stats: Value = response.json();
    assert_eq!(stats["linkUp"], json!(false));
    assert_eq!(stats["factions"]["gopherz"]["score"], json!(0));
    assert!(stats.get("linkRttMillis").is_none());
}

async fn serve(app: Application) -> SocketAddr {
    app.boot().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.into_router().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await });
    address
}

/// Opens a game socket and joins, reading the welcome.
async fn joined(address: SocketAddr) -> WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>> {
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();
    socket
        .send(Message::text(r#"{"type":"join","name":"Ferris"}"#))
        .await
        .unwrap();
    let welcome = socket.next().await.unwrap().unwrap();
    assert!(
        welcome.to_text().is_ok_and(|text| text.contains(r#""type":"welcome""#)),
        "got {welcome:?}"
    );
    socket
}

/// Opens a link session as the Gopherz server would.
async fn link(address: SocketAddr) -> WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>> {
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/link", None, Some(LINK_SECRET)))
        .await
        .unwrap();
    socket.next().await.unwrap().unwrap();
    socket
        .send(Message::text(r#"{"type":"hello","protocol":1,"faction":"gopherz"}"#))
        .await
        .unwrap();
    socket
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
