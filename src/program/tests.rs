use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::*;

const PATIENCE: Duration = Duration::from_secs(20);

fn shell(script: &str) -> Program {
    Program::new("test").command(["sh", "-c", script, "test"])
}

/// Everything the program does until it ends.
fn run(program: Program) -> Vec<Event> {
    let running = program.start_with(|| {}).expect("it starts");
    let start = Instant::now();
    let mut events = Vec::new();
    while !matches!(events.last(), Some(Event::Ended(_))) {
        assert!(start.elapsed() < PATIENCE, "still running: {events:?}");
        events.extend(running.events());
        std::thread::sleep(Duration::from_millis(2));
    }
    events
}

fn out(events: &[Event]) -> String {
    let bytes = events.iter().filter_map(|e| match e {
        Event::Out(bytes) => Some(bytes.as_slice()),
        _ => None,
    });
    String::from_utf8(bytes.collect::<Vec<_>>().concat()).expect("text")
}

#[test]
fn the_agent_address_is_in_the_content_security_policy() {
    let policy = include_str!("../../image/nginx.conf.template");
    assert!(policy.contains(&format!("connect-src 'self' ws://{AGENT} ")));
}

#[test]
fn file_names_stay_in_the_directory() {
    let cases = [
        ("score.ly", true),
        ("Für Elise (2).ly", true),
        ("", false),
        ("..", false),
        (".bashrc", false),
        ("-o", false),
        ("a/b", false),
        ("/etc/passwd", false),
        ("C:\\x", false),
        ("a\nb", false),
    ];
    for (name, want) in cases {
        assert_eq!(is_file_name(name), want, "{name:?}");
        let started = shell("true").input(name, "").start_with(|| {});
        assert_eq!(started.is_ok(), want, "{name:?}");
    }
}

#[test]
fn how_programs_end() {
    let end = |program| run(program).pop().expect("a last event");
    let failed = |why: &str| Event::Ended(Err(why.into()));
    let cases = [
        ("well", shell("exit 0"), Event::Ended(Ok(()))),
        ("badly", shell("exit 3"), failed("exit status: 3")),
        (
            "without the file asked for",
            shell("true").output("a.pdf"),
            failed("a.pdf: No such file or directory (os error 2)"),
        ),
        (
            "with a link to a file elsewhere",
            shell("ln -s /etc/passwd a.pdf").output("a.pdf"),
            failed("a.pdf: not a file"),
        ),
    ];
    for (name, program, want) in cases {
        assert_eq!(end(program), want, "{name}");
    }
}

#[test]
fn output_errors_and_files_come_back() {
    let program = shell("cat in.txt \"$1\"; echo careful >&2; echo done > out.txt; pwd")
        .args(["more.txt"])
        .input("in.txt", "one ")
        .input("more.txt", "two ")
        .output("out.txt");
    let events = run(program);
    let output = out(&events);
    let dir = output.strip_prefix("one two ").expect("both inputs").trim();
    assert!(!std::path::Path::new(dir).exists(), "{dir} is gone");
    assert!(events.contains(&Event::Err(b"careful\n".to_vec())));
    assert!(events.contains(&Event::Output(File {
        name: "out.txt".into(),
        bytes: b"done\n".to_vec(),
    })));
}

#[test]
fn a_missing_program_is_named() {
    let started = Program::new("no-such-program").start_with(|| {});
    let e = started.err().expect("nothing to start").to_string();
    assert!(e.starts_with("no-such-program: "), "{e}");
}

#[test]
fn a_talkative_program_waits_for_its_reader() {
    let events = run(shell("head -c 20000000 /dev/zero"));
    assert_eq!(out(&events).len(), 20_000_000);
}

#[test]
fn events_come_while_it_runs_and_dropping_stops_it() {
    static WOKEN: AtomicUsize = AtomicUsize::new(0);
    let running = shell("echo $$; exec sleep 60")
        .start_with(|| {
            WOKEN.fetch_add(1, Ordering::SeqCst);
        })
        .expect("it starts");
    let start = Instant::now();
    while WOKEN.load(Ordering::SeqCst) == 0 {
        assert!(start.elapsed() < PATIENCE, "not woken");
        std::thread::sleep(Duration::from_millis(2));
    }
    let process = std::path::Path::new("/proc").join(out(&running.events()).trim());
    assert!(process.exists());
    drop(running);
    while process.exists() {
        assert!(start.elapsed() < PATIENCE, "still running");
        std::thread::sleep(Duration::from_millis(2));
    }
}
