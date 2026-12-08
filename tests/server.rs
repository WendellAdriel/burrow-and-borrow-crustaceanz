use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use app::arena::{Clock, Game, Limits, LinkTick, Refused, Troop, decode_link_tick, encode_link_tick};
use app::testing::{CLIENT_URL, LINK_SECRET};
use futures_util::{SinkExt, StreamExt};
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

const VIEW: &str = r#"{"type":"view","x":3200,"y":1800,"w":1600,"h":900}"#;

#[laravel::test]
async fn the_home_page_redirects_to_the_client(app: Application) {
    app.get("/").await.assert_redirect_to(CLIENT_URL);
}

#[laravel::test]
async fn the_step_tick_advances_the_war(app: Application) {
    app.tick("arena-step").await.unwrap();
    app.tick("arena-meter").await.unwrap();

    assert_eq!(
        app.resolve::<Game>().await.meter().unwrap().troops,
        20,
        "the 20 base troops"
    );
}

#[laravel::test]
async fn a_viewer_sees_the_troops_in_its_view_and_the_whole_battle_on_the_minimap(app: Application) {
    let game = Arc::<Game>::from(app.resolve::<Game>().await);
    let address = serve(app).await;
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    let welcome: Value = serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(
        welcome,
        // The arena follows the running hour, so the welcome names the battle's.
        json!({ "type": "welcome", "protocol": 3, "server": "crustaceanz", "arena": game.stats().arena })
    );

    let spawn_zone = r#"{"type":"view","x":7620,"y":2000,"w":300,"h":1000}"#;
    assert_eq!(
        troops_in_frame(&game, &mut socket, spawn_zone).await,
        20,
        "all 20 in the spawn zone"
    );
    let far_away = r#"{"type":"view","x":1000,"y":500,"w":1000,"h":600}"#;
    assert_eq!(
        troops_in_frame(&game, &mut socket, far_away).await,
        0,
        "none far from the spawn zone"
    );

    game.measure().unwrap();
    let (mut minimap, mut battle) = (None, false);
    while minimap.is_none() || !battle {
        match socket.next().await.unwrap().unwrap() {
            Message::Binary(data) if data[0] == 2 => minimap = Some(data),
            Message::Text(text) => battle |= text.contains(r#""type":"battle""#),
            _ => {}
        }
    }
    let minimap = minimap.unwrap();
    assert_eq!(
        u16::from_le_bytes([minimap[1], minimap[2]]),
        20,
        "the 20 Crustaceanz on the minimap"
    );
}

/// Sends the view, steps until a frame follows it, and counts that frame's troops.
async fn troops_in_frame(game: &Arc<Game>, socket: &mut Socket, view: &str) -> u16 {
    socket.send(Message::text(view)).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    game.step();
    game.step();

    loop {
        if let Message::Binary(data) = socket.next().await.unwrap().unwrap()
            && data[0] == 1
        {
            return u16::from_le_bytes([data[14], data[15]]);
        }
    }
}

#[laravel::test]
async fn a_socket_that_floods_the_server_is_closed(app: Application) {
    let address = serve(app).await;
    let mut socket = watching(address).await;

    for _ in 0..300 {
        if socket.send(Message::text(VIEW)).await.is_err() {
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

/// A stalled connection delivers its queued views at once, and then goes on at the client's pace.
#[laravel::test]
async fn a_socket_that_catches_up_after_a_stall_stays_open(app: Application) {
    let address = serve(app).await;
    let mut socket = watching(address).await;

    for _ in 0..200 {
        socket.send(Message::text(VIEW)).await.unwrap();
    }
    let next = tokio::time::timeout(std::time::Duration::from_millis(1500), socket.next()).await;
    assert!(next.is_err(), "a 200 message burst ended the socket with {next:?}");

    for _ in 0..60 {
        socket.send(Message::text(VIEW)).await.unwrap();
    }
    let next = tokio::time::timeout(std::time::Duration::from_millis(300), socket.next()).await;
    assert!(
        next.is_err(),
        "60 more messages a second later ended the socket with {next:?}"
    );
}

#[laravel::test]
async fn one_address_may_watch_twenty_times(app: Application) {
    let address = serve(app).await;
    let mut sockets = Vec::new();
    for _ in 0..20 {
        sockets.push(watching(address).await);
    }

    let (mut extra, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
        .await
        .unwrap();

    assert!(matches!(
        extra.next().await,
        Some(Ok(Message::Close(Some(frame)))) if u16::from(frame.code) == 1013 && frame.reason.contains("Too many battles")
    ));
}

#[laravel::test]
async fn the_viewer_socket_refuses_other_sites(app: Application) {
    let address = serve(app).await;

    let error = tokio_tungstenite::connect_async(request(address, "/ws", Some("https://evil.test"), None))
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Http(response) if response.status() == 403));
}

#[laravel::test]
async fn the_viewer_socket_answers_a_close(app: Application) {
    let address = serve(app).await;
    let mut socket = watching(address).await;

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
        Message::text(r#"{"type":"hello","protocol":3,"faction":"crustaceanz"}"#)
    );
    socket
        .send(Message::text(
            r#"{"type":"hello","protocol":3,"faction":"crustaceanz"}"#,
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
        .send(Message::text(r#"{"type":"hello","protocol":3,"faction":"gopherz"}"#))
        .await
        .unwrap();
    let gopher = Troop {
        id: 7,
        x: 100.0,
        y: 100.0,
        angle: 0.0,
        hp: 100,
        flags: 0,
        adjective: 0,
        noun: 0,
        class: 0,
    };
    let mut buf = Vec::new();
    encode_link_tick(
        &mut buf,
        &LinkTick {
            tick: 1,
            troops: vec![gopher],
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

    assert!(!tick.troops.is_empty() && tick.troops.iter().all(|troop| troop.id & 0x8000_0000 != 0));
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
async fn stats_let_the_client_read_the_battle(app: Application) {
    let response = app.get("/stats").await;

    response
        .assert_ok()
        .assert_header("access-control-allow-origin", CLIENT_URL);
    let stats: Value = response.json();
    assert_eq!(stats["linkUp"], json!(false));
    assert_eq!(stats["factions"]["gopherz"]["kills"], json!(0));
    assert!(stats["runtime"].get("gopherz").is_none() && stats.get("linkRttMillis").is_none());
}

async fn serve(app: Application) -> SocketAddr {
    app.boot().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = app.into_router().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await });
    address
}

/// Opens a viewer socket, reading the welcome.
async fn watching(address: SocketAddr) -> Socket {
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/ws", None, None))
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
async fn link(address: SocketAddr) -> Socket {
    let (mut socket, _) = tokio_tungstenite::connect_async(request(address, "/link", None, Some(LINK_SECRET)))
        .await
        .unwrap();
    socket.next().await.unwrap().unwrap();
    socket
        .send(Message::text(r#"{"type":"hello","protocol":3,"faction":"gopherz"}"#))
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

#[test]
fn viewers_are_capped_per_address_and_in_total() {
    let limits = Limits {
        base_troops: 0,
        max_troops: 5,
        max_per_address: 2,
        max_viewers: 3,
    };
    let game = Arc::new(Game::new(limits, Clock::system()).unwrap());
    let (home, office, cafe): (IpAddr, IpAddr, IpAddr) = (
        "10.0.0.1".parse().unwrap(),
        "10.0.0.2".parse().unwrap(),
        "10.0.0.3".parse().unwrap(),
    );

    let first = game.admit(home).unwrap();
    let _second = game.admit(home).unwrap();
    assert_eq!(game.admit(home).unwrap_err(), Refused::Address);
    let _third = game.admit(office).unwrap();
    assert_eq!(game.admit(cafe).unwrap_err(), Refused::Viewers);

    drop(first);
    assert!(game.admit(cafe).is_ok(), "a closed socket frees its place");
}

#[laravel::test]
async fn a_viewer_adds_a_crustacean_once_a_second(app: Application) {
    let response = app
        .post("/troops")
        .header("origin", CLIENT_URL)
        .with_ip([203, 0, 113, 7])
        .await;
    response
        .assert_created()
        .assert_header("access-control-allow-origin", CLIENT_URL);
    let troop: Value = response.json();
    assert_eq!(troop["faction"], json!("crustaceanz"));
    assert_ne!(
        troop["id"].as_u64().unwrap() & 0x8000_0000,
        0,
        "Crustaceanz IDs carry the top bit"
    );

    app.post("/troops")
        .header("origin", CLIENT_URL)
        .with_ip([203, 0, 113, 7])
        .await
        .assert_status(429)
        .assert_header("access-control-allow-origin", CLIENT_URL);
}

#[laravel::test]
async fn a_viewer_chooses_the_class_of_their_crustacean(app: Application) {
    let add = |path: &'static str| app.post(path).header("origin", CLIENT_URL).with_ip([203, 0, 113, 9]);

    let response = add("/troops?class=sniper").await;
    response.assert_created();
    assert_eq!(response.json()["class"], json!("sniper"));
    let response = add("/troops?class=sniper").await;
    response.assert_status(429);
    assert_eq!(response.json()["message"], json!("wait before adding another sniper"));
    let response = add("/troops").await;
    response.assert_created();
    assert_eq!(response.json()["class"], json!("grunt"));
    let response = add("/troops?class=wizard").await;
    response
        .assert_status(422)
        .assert_header("access-control-allow-origin", CLIENT_URL);
    assert_eq!(
        response.json()["message"],
        json!("unknown class, use grunt, heavy, scout, sniper or medic")
    );
}

#[laravel::test]
async fn a_side_takes_at_most_twenty_heavies() {
    let app = app::testing::configure()
        .with_envs([("WAR_MAX_TROOPS", "100")])
        .create();

    for i in 1..=20 {
        app.post("/troops?class=heavy")
            .header("origin", CLIENT_URL)
            .with_ip([203, 0, 113, i])
            .await
            .assert_created();
    }
    let response = app
        .post("/troops?class=heavy")
        .header("origin", CLIENT_URL)
        .with_ip([203, 0, 113, 99])
        .await;
    response
        .assert_status(409)
        .assert_header("access-control-allow-origin", CLIENT_URL);
    assert_eq!(
        response.json()["message"],
        json!("Crustaceanz already has its 20 heavies")
    );
    let response = app
        .post("/troops?class=")
        .header("origin", CLIENT_URL)
        .with_ip([203, 0, 113, 99])
        .await;
    response.assert_created();
    assert_eq!(response.json()["class"], json!("grunt"));
}

#[laravel::test]
async fn crustaceanz_refuses_troops_past_its_cap() {
    let app = app::testing::configure().with_envs([("WAR_MAX_TROOPS", "1")]).create();

    app.post("/troops").with_ip([203, 0, 113, 7]).await.assert_created();
    let response = app.post("/troops").with_ip([203, 0, 113, 8]).await;
    response.assert_status(409);
    let body: Value = response.json();
    assert_eq!(body["message"], json!("Crustaceanz is at its cap of 1 troops"));
}

#[laravel::test]
async fn other_sites_cannot_add_troops(app: Application) {
    app.post("/troops")
        .header("origin", "https://evil.test")
        .await
        .assert_status(403);
}
