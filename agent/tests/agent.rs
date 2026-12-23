// SPDX-License-Identifier: GPL-3.0-only
//! A page and the agent on a free local port, with real programs. The
//! sandbox tests need bubblewrap.
#![cfg(unix)]

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wimp::program::{AgentKey, Event, File, NONCE_LEN, Program, Request, Welcome, answer};
use wimp_agent::{config::Config, router};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const PAGE: &str = "https://riscos.example.org";
const NONCE: [u8; NONCE_LEN] = [9; NONCE_LEN];
const CONFIG: &str = r#"
pages = https://riscos.example.org

[shell]
run = sandboxed
command = sh -c

[sleep]
run = direct
command = sh -c "echo $$; exec sleep 60"
call = forever

[count]
run = direct
command = wc -c
call = {file}
"#;

fn key() -> AgentKey {
    AgentKey::new([7; 32])
}

async fn agent() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a free port");
    let addr = listener.local_addr().expect("an address");
    let config = Config::parse(CONFIG).expect("a valid configuration");
    tokio::spawn(async move {
        axum::serve(listener, router(config, key()))
            .await
            .expect("the agent runs");
    });
    addr
}

async fn connect(addr: SocketAddr, origin: Option<&str>) -> Result<Socket, Error> {
    let mut request = format!("ws://{addr}").into_client_request()?;
    if let Some(origin) = origin {
        let origin = origin.parse().expect("a header value");
        request.headers_mut().insert("origin", origin);
    }
    Ok(connect_async(request).await?.0)
}

async fn next(socket: &mut Socket) -> Option<Message> {
    tokio::time::timeout(Duration::from_secs(20), socket.next())
        .await
        .expect("a message in time")
        .and_then(Result::ok)
}

async fn bytes(socket: &mut Socket) -> Vec<u8> {
    match next(socket).await {
        Some(Message::Binary(bytes)) => bytes.to_vec(),
        other => panic!("not data: {other:?}"),
    }
}

/// Introduces a page that has `key`; what the agent answers.
async fn introduce(socket: &mut Socket, key: &AgentKey) -> (Option<Message>, [u8; NONCE_LEN]) {
    let nonce = bytes(socket).await.try_into().expect("a nonce");
    let answer = answer(key, &nonce, &NONCE);
    socket
        .send(Message::Binary(answer.into()))
        .await
        .expect("sent");
    (next(socket).await, nonce)
}

/// A page that asked for `program`.
async fn ask(program: Program) -> Socket {
    let mut socket = connect(agent().await, Some(PAGE)).await.expect("let in");
    introduce(&mut socket, &key()).await;
    let request = Request::from(program).encode();
    socket
        .send(Message::Binary(request.into()))
        .await
        .expect("sent");
    socket
}

/// Its standard output, its files, and how it ended.
async fn run(program: Program) -> (String, Vec<File>, Result<(), String>) {
    let mut socket = ask(program).await;
    let (mut out, mut files) = (Vec::new(), Vec::new());
    loop {
        match next(&mut socket).await {
            Some(Message::Binary(bytes)) => match Event::decode(&bytes).expect("an event") {
                Event::Out(more) => out.extend(more),
                Event::Err(_) => {}
                Event::Output(file) => files.push(file),
                Event::Ended(result) => {
                    return (String::from_utf8(out).expect("text"), files, result);
                }
            },
            Some(Message::Close(Some(close))) => {
                return (String::new(), files, Err(close.reason.to_string()));
            }
            other => panic!("neither event nor reason: {other:?}"),
        }
    }
}

fn shell(script: &str) -> Program {
    Program::new("shell").args([script])
}

#[tokio::test]
async fn only_listed_pages_get_through() {
    let addr = agent().await;
    let cases = [
        (Some(PAGE), true),
        (Some("https://evil.example"), false),
        (Some("null"), false),
        (None, false),
    ];
    for (origin, want) in cases {
        let connected = connect(addr, origin).await;
        assert_eq!(connected.is_ok(), want, "{origin:?}");
    }
}

#[tokio::test]
async fn only_pages_with_the_key_get_in() {
    let addr = agent().await;
    let mut socket = connect(addr, Some(PAGE)).await.expect("let in");
    let (answered, nonce) = introduce(&mut socket, &key()).await;
    let Some(Message::Binary(welcome)) = answered else {
        panic!("not welcome: {answered:?}");
    };
    let welcome = Welcome::decode(&welcome, &key(), &nonce, &NONCE).expect("the agent has the key");
    assert_eq!(welcome.programs, ["count", "shell", "sleep"]);

    let mut socket = connect(addr, Some(PAGE)).await.expect("let in");
    let (answered, _) = introduce(&mut socket, &AgentKey::new([8; 32])).await;
    let Some(Message::Close(Some(close))) = answered else {
        panic!("a wrong key got {answered:?}");
    };
    assert!(close.reason.contains("does not have wimp-agent's key"));
}

#[tokio::test]
async fn programs_get_and_give_files() {
    let program = shell("tr a-z A-Z < in.txt > out.txt")
        .input("in.txt", "ceg")
        .output("out.txt");
    let (_, files, result) = run(program).await;
    assert_eq!(result, Ok(()));
    assert_eq!(
        (files[0].name.as_str(), files[0].bytes.as_slice()),
        ("out.txt", b"CEG".as_slice())
    );

    let (out, _, result) = run(Program::new("count").args(["a"]).input("a", "12345")).await;
    assert_eq!((out.as_str(), result), ("5 a\n", Ok(())));
}

#[tokio::test]
async fn what_is_not_allowed_is_said() {
    let cases = [
        (Program::new("rm").args(["-r", "/"]), "not set up to run rm"),
        (
            Program::new("count").args(["/etc/passwd"]),
            "no call line for count",
        ),
    ];
    for (program, want) in cases {
        let (_, _, result) = run(program).await;
        let why = result.expect_err("refused");
        assert!(why.contains(want), "{why}");
    }
}

/// What each script prints tells what it can reach.
#[tokio::test]
async fn the_sandbox_shows_only_the_work() {
    let secret = std::env::temp_dir().join(format!("wimp-agent-secret-{}", std::process::id()));
    std::fs::write(&secret, "secret").expect("written");
    let read_secret = format!("cat {} || echo nothing", secret.display());
    let cases = [
        ("files elsewhere", read_secret.as_str(), "nothing\n"),
        (
            "the home directory",
            "ls /home /root || echo nothing",
            "nothing\n",
        ),
        ("accounts", "cat /etc/passwd || echo nothing", "nothing\n"),
        (
            "the environment",
            "env | cut -d= -f1 | sort | tr '\\n' ' '",
            "HOME PATH PWD ",
        ),
        (
            "interfaces",
            "tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' '",
            "lo\n",
        ),
        ("its own directory", "pwd; ls", "/work\nscore.ly\n"),
        (
            "the system",
            "touch /usr/x || echo read-only",
            "read-only\n",
        ),
    ];
    for (name, script, want) in cases {
        let (out, _, _) = run(shell(script).input("score.ly", "")).await;
        assert_eq!(out, want, "{name}");
    }
    std::fs::remove_file(&secret).expect("cleanup");
}

/// A program in the sandbox cannot read a file outside, but could leave
/// a link for the agent to follow.
#[tokio::test]
async fn links_out_of_the_sandbox_are_not_followed() {
    let program = shell("ln -s /etc/passwd score.pdf").output("score.pdf");
    let (_, files, result) = run(program).await;
    assert_eq!(
        (files, result),
        (Vec::new(), Err("score.pdf: not a file".into()))
    );
}

#[tokio::test]
async fn hanging_up_stops_the_program() {
    let mut socket = ask(Program::new("sleep").args(["forever"])).await;
    let Some(Event::Out(pid)) = Event::decode(&bytes(&mut socket).await) else {
        panic!("no process id");
    };
    let pid = String::from_utf8(pid).expect("a number");
    let process = Path::new("/proc").join(pid.trim());
    assert!(process.exists());
    drop(socket);
    for _ in 0..1000 {
        if !process.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("still running");
}
