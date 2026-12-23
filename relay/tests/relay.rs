// SPDX-License-Identifier: GPL-3.0-only
//! Host and guests through a relay on a free local port.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wimp::share::{Owner, frame, unframe};
use wimp_relay::{Limits, NO_SESSION, NOT_HOST, router};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn relay(limits: Limits) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a free port");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        axum::serve(listener, router(limits, None))
            .await
            .expect("the relay runs");
    });
    addr
}

async fn connect(addr: SocketAddr, path: &str) -> Socket {
    let (socket, _) = connect_async(format!("ws://{addr}{path}"))
        .await
        .expect("a websocket");
    socket
}

async fn host(addr: SocketAddr, owner: &Owner) -> Socket {
    let mut socket = connect(addr, &format!("/relay/{}/rstext?host", owner.id())).await;
    socket
        .send(Message::Text(owner.proof().into()))
        .await
        .expect("proof sent");
    socket
}

/// The next message that is not a ping or pong.
async fn next(socket: &mut Socket) -> Message {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("a message in time")
            .expect("the socket open")
            .expect("a readable message");
        if !matches!(message, Message::Ping(_) | Message::Pong(_)) {
            return message;
        }
    }
}

fn close_code(message: &Message) -> Option<u16> {
    match message {
        Message::Close(Some(frame)) => Some(frame.code.into()),
        _ => None,
    }
}

#[tokio::test]
async fn frames_go_between_host_and_guests() {
    let addr = relay(Limits::default()).await;
    let owner = Owner::new([1; 64]);
    let mut host = host(addr, &owner).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let guest_path = format!("/relay/{}/rstext", owner.id());
    let mut first = connect(addr, &guest_path).await;
    assert_eq!(next(&mut host).await, Message::Text("joined 1".into()));
    let mut second = connect(addr, &guest_path).await;
    assert_eq!(next(&mut host).await, Message::Text("joined 2".into()));

    second
        .send(Message::Binary(b"from two".to_vec().into()))
        .await
        .expect("sent");
    let got = next(&mut host).await.into_data();
    assert_eq!(unframe(&got), Some((2, b"from two".as_slice())));

    let cases: [(u32, &[u8], bool, bool); 3] = [
        (0, b"to all", true, true),
        (1, b"to one", true, false),
        (2, b"to two", false, true),
    ];
    for (peer, sealed, to_first, to_second) in cases {
        host.send(Message::Binary(frame(peer, sealed).into()))
            .await
            .expect("sent");
        for (guest, wanted) in [(&mut first, to_first), (&mut second, to_second)] {
            if wanted {
                assert_eq!(
                    next(guest).await.into_data().as_ref(),
                    sealed,
                    "peer {peer}"
                );
            }
        }
    }

    first.close(None).await.expect("closed");
    assert_eq!(next(&mut host).await, Message::Text("left 1".into()));

    host.close(None).await.expect("closed");
    assert_eq!(close_code(&next(&mut second).await), Some(NO_SESSION));
}

#[tokio::test]
async fn strangers_are_turned_away() {
    let addr = relay(Limits::default()).await;
    let owner = Owner::new([2; 64]);
    let impostor = Owner::new([3; 64]);
    let mut wrong_proof = connect(addr, &format!("/relay/{}/rstext?host", owner.id())).await;
    wrong_proof
        .send(Message::Text(impostor.proof().into()))
        .await
        .expect("sent");
    let cases = [
        ("wrong proof", wrong_proof, NOT_HOST),
        (
            "no host",
            connect(addr, &format!("/relay/{}/rstext", owner.id())).await,
            NO_SESSION,
        ),
        (
            "bad id",
            connect(addr, "/relay/short/rstext").await,
            NO_SESSION,
        ),
    ];
    for (label, mut socket, code) in cases {
        assert_eq!(close_code(&next(&mut socket).await), Some(code), "{label}");
    }
}

#[tokio::test]
async fn a_new_host_replaces_the_old_one() {
    let addr = relay(Limits::default()).await;
    let owner = Owner::new([4; 64]);
    let mut old = host(addr, &owner).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut guest = connect(addr, &format!("/relay/{}/rstext", owner.id())).await;
    assert_eq!(next(&mut old).await, Message::Text("joined 1".into()));
    let _new = host(addr, &owner).await;
    assert!(matches!(next(&mut old).await, Message::Close(_)));
    assert_eq!(close_code(&next(&mut guest).await), Some(NO_SESSION));
}
