// SPDX-License-Identifier: GPL-3.0-only
//! A page and the agent on a free local port, with real programs. The
//! sandbox tests need bubblewrap.
#![cfg(unix)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use wimp::program::{AgentKey, Event, File, Hello, NONCE_LEN, Program, Request, welcome};
use wimp_agent::{Agent, allowed::Allowed, config::Config, router};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const PAGE: &str = "https://riscos.example.org";
const NONCE: [u8; NONCE_LEN] = [9; NONCE_LEN];
const CONFIG: &str = r#"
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

/// What the user answers when asked.
const YES: &str = "exit 0";
const NO: &str = "exit 3";

/// An agent whose user has a shell script answer.
struct Desk {
    addr: SocketAddr,
    file: PathBuf,
}

impl Desk {
    async fn answering(script: &str) -> Desk {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("wimp-agent-{}-{n}", std::process::id());
        let file = std::env::temp_dir().join(name);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let addr = listener.local_addr().expect("an address");
        let agent = Agent {
            rules: Box::new(|| Config::parse(CONFIG).map_err(|p| p.join("\n"))),
            key: key(),
            allowed: Allowed::at(file.clone()),
            ask: ["sh", "-c", script, "ask"].map(Into::into).into(),
        };
        tokio::spawn(async move {
            axum::serve(listener, router(agent)).await.expect("it runs");
        });
        Desk { addr, file }
    }

    fn allowed(&self) -> Allowed {
        Allowed::at(self.file.clone())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.allowed().clear().expect("cleanup");
    }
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

/// Introduces the page with `key`, or without; what the agent answers,
/// or why it hangs up. None if it says neither.
async fn introduce(
    socket: &mut Socket,
    program: &str,
    key: Option<&AgentKey>,
) -> Option<Result<Vec<u8>, String>> {
    let agent: [u8; NONCE_LEN] = bytes(socket).await.try_into().expect("a nonce");
    let hello = match key {
        Some(key) => Hello::known(program, key, &agent, &NONCE),
        None => Hello::stranger(program),
    };
    let hello = Message::Binary(hello.encode().into());
    socket.send(hello).await.expect("sent");
    match next(socket).await? {
        Message::Binary(answer) => {
            if let Some(key) = key {
                assert_eq!(
                    answer,
                    welcome(key, &agent, &NONCE),
                    "the agent has the key"
                );
            }
            Some(Ok(answer.to_vec()))
        }
        Message::Close(close) => Some(Err(close?.reason.to_string())),
        _ => None,
    }
}

/// The page asks to run `program`, with or without a key.
async fn meet(desk: &Desk, program: &str, key: Option<&AgentKey>) -> Result<Vec<u8>, String> {
    let mut socket = connect(desk.addr, Some(PAGE)).await.expect("let in");
    introduce(&mut socket, program, key)
        .await
        .expect("an answer")
}

/// A page that asked for `program` and was allowed to.
async fn ask(desk: &Desk, program: Program) -> Result<Socket, String> {
    let request = Request::from(program);
    let mut socket = connect(desk.addr, Some(PAGE)).await.expect("let in");
    introduce(&mut socket, &request.name, None)
        .await
        .expect("an answer")?;
    let request = Message::Binary(request.encode().into());
    socket.send(request).await.expect("sent");
    Ok(socket)
}

/// Its standard output, its files, and how it ended.
async fn run(program: Program) -> (String, Vec<File>, Result<(), String>) {
    let desk = Desk::answering(YES).await;
    let mut socket = match ask(&desk, program).await {
        Ok(socket) => socket,
        Err(why) => return (String::new(), Vec::new(), Err(why)),
    };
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
async fn pages_that_could_be_anyones_get_nowhere() {
    let desk = Desk::answering(YES).await;
    let cases = [
        (Some(PAGE), true),
        (Some("http://riscos.example.org"), false),
        (Some("null"), false),
        (None, false),
    ];
    for (origin, want) in cases {
        let connected = connect(desk.addr, origin).await;
        assert_eq!(connected.is_ok(), want, "{origin:?}");
    }
}

#[tokio::test]
async fn the_user_is_asked_once_per_page_and_program() {
    let desk = Desk::answering(YES).await;
    let given = meet(&desk, "shell", None).await.expect("allowed");
    let page_key = AgentKey::new(given.try_into().expect("a key"));
    assert!(page_key == key().of_page(PAGE, "shell"));
    let list = desk.allowed().list().expect("readable");
    assert_eq!(list, [(PAGE.to_owned(), "shell".to_owned())]);

    let cases = [
        ("the same again", "shell", true),
        ("another program with that key", "count", false),
    ];
    for (name, program, want) in cases {
        let met = meet(&desk, program, Some(&page_key)).await;
        assert_eq!(met.is_ok(), want, "{name}: {met:?}");
    }
}

#[tokio::test]
async fn who_is_not_allowed_gets_no_key() {
    let cases = [
        (NO, "shell", "you did not allow it"),
        ("exit 101", "shell", "could not open its window"),
        (YES, "rm", "no rule for rm"),
    ];
    for (script, program, want) in cases {
        let desk = Desk::answering(script).await;
        let why = meet(&desk, program, None).await.expect_err("refused");
        assert!(why.contains(want), "{why}");
        assert_eq!(desk.allowed().list().expect("readable"), []);
    }
}

#[tokio::test]
async fn what_was_taken_back_is_asked_again() {
    let desk = Desk::answering(NO).await;
    let page_key = key().of_page(PAGE, "shell");
    desk.allowed().add(PAGE, "shell").expect("written");
    let met = meet(&desk, "shell", Some(&page_key)).await;
    assert!(met.is_ok(), "{met:?}");
    desk.allowed().clear().expect("removed");
    let met = meet(&desk, "shell", Some(&page_key)).await;
    assert_eq!(met, Err("you did not allow it".into()));
}

#[tokio::test]
async fn a_page_cannot_ask_for_ever() {
    let desk = Desk::answering(NO).await;
    for _ in 0..3 {
        let met = meet(&desk, "shell", None).await;
        assert_eq!(met, Err("you did not allow it".into()));
    }
    let why = meet(&desk, "shell", None).await.expect_err("enough");
    assert!(why.contains("turned this page down"), "{why}");
}

/// The question is the last argument, `$1` to the script.
#[tokio::test]
async fn the_window_gets_the_question() {
    let desk =
        Desk::answering("case $1 in *riscos.example.org*shell*) exit 0;; esac; exit 3").await;
    let met = meet(&desk, "shell", None).await;
    assert!(met.is_ok(), "{met:?}");
}

#[tokio::test]
async fn leaving_closes_the_question() {
    let pid_file = std::env::temp_dir().join(format!("wimp-agent-pid-{}", std::process::id()));
    let script = format!("echo $$ > {}; exec sleep 60", pid_file.display());
    let desk = Desk::answering(&script).await;
    let mut socket = connect(desk.addr, Some(PAGE)).await.expect("let in");
    bytes(&mut socket).await;
    let hello = Hello::stranger("shell").encode();
    socket
        .send(Message::Binary(hello.into()))
        .await
        .expect("sent");
    let pid = soon(|| {
        let pid = std::fs::read_to_string(&pid_file).ok()?;
        pid.ends_with('\n').then(|| pid.trim().to_owned())
    })
    .await;
    drop(socket);
    ends(&pid).await;
    std::fs::remove_file(&pid_file).expect("cleanup");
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
        (Program::new("rm").args(["-r", "/"]), "no rule for rm"),
        (
            Program::new("count").args(["/etc/passwd"]),
            "no rule for count",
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
            "tr '\\0' '\\n' < /proc/$$/environ | cut -d= -f1 | sort | tr '\\n' ' '",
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
    let desk = Desk::answering(YES).await;
    let sleep = Program::new("sleep").args(["forever"]);
    let mut socket = ask(&desk, sleep).await.expect("allowed");
    let Some(Event::Out(pid)) = Event::decode(&bytes(&mut socket).await) else {
        panic!("no process id");
    };
    drop(socket);
    ends(String::from_utf8(pid).expect("a number").trim()).await;
}

/// Waits for the process to end.
async fn ends(pid: &str) {
    let process = Path::new("/proc").join(pid);
    soon(|| (!process.exists()).then_some(())).await;
}

/// What `look` finds within ten seconds.
async fn soon<T>(look: impl Fn() -> Option<T>) -> T {
    for _ in 0..1000 {
        if let Some(found) = look() {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not in ten seconds");
}
