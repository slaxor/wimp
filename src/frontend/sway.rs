// SPDX-License-Identifier: GPL-3.0-only
//! Raising windows through sway's IPC: winit cannot focus windows on
//! Wayland. Each window marks itself when it gains focus, so it can be
//! focused by mark later, and found in sway's tree: Wayland tells no
//! program where its windows are. Protocol: `i3-ipc`, payload length, message type
//! (both u32, native byte order), payload.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

const MAGIC: &[u8; 6] = b"i3-ipc";
const RUN_COMMAND: u32 = 0;
const GET_TREE: u32 = 4;

/// Connection details of the running sway.
pub(super) struct Sway {
    socket: PathBuf,
    app: String,
}

impl Sway {
    /// The sway this process runs under, if any; `app` names the marks.
    pub(super) fn from_env(app: &str) -> Option<Sway> {
        std::env::var_os("WAYLAND_DISPLAY")?;
        std::env::var_os("SWAYSOCK").map(|s| Sway {
            socket: PathBuf::from(s),
            app: app.into(),
        })
    }

    /// Marks the focused window as this application's window `n`.
    pub(super) fn mark_focused(&self, n: u64) -> io::Result<()> {
        self.command(&format!("mark --add {}", self.mark(n)))
    }

    /// Focuses this application's window `n`, marked before.
    pub(super) fn focus(&self, n: u64) -> io::Result<()> {
        self.command(&format!("[con_mark=\"{}\"] focus", self.mark(n)))
    }

    fn mark(&self, n: u64) -> String {
        format!("{}-{}-{n}", self.app, std::process::id())
    }

    /// Where the content of this application's window `n`, marked
    /// before, is on the screen, in logical pixels.
    pub(super) fn origin(&self, n: u64) -> io::Result<(i32, i32)> {
        let tree = self.message(GET_TREE, "")?;
        content_origin(&tree, &self.mark(n))
            .ok_or_else(|| io::Error::other(format!("sway: no window marked {}", self.mark(n))))
    }

    fn command(&self, cmd: &str) -> io::Result<()> {
        let reply = self.message(RUN_COMMAND, cmd)?;
        if reply.contains("\"success\": false") || reply.contains("\"success\":false") {
            return Err(io::Error::other(format!("sway: {cmd}: {reply}")));
        }
        Ok(())
    }

    fn message(&self, kind: u32, payload: &str) -> io::Result<String> {
        let mut stream = UnixStream::connect(&self.socket)?;
        stream.write_all(&frame(kind, payload))?;
        let mut header = [0u8; 14];
        stream.read_exact(&mut header)?;
        let len = payload_len(&header)?;
        let mut reply = vec![0u8; len];
        stream.read_exact(&mut reply)?;
        Ok(String::from_utf8_lossy(&reply).into_owned())
    }
}

/// The content origin of the node marked `mark` in sway's tree (JSON):
/// its `rect` plus its `window_rect`, which sway writes after the marks.
/// Enough JSON for sway's tree, which needs no parser for this.
fn content_origin(tree: &str, mark: &str) -> Option<(i32, i32)> {
    let after = &tree[tree.find(&format!("\"{mark}\""))?..];
    let (rect_x, rect_y) = point(after, "\"rect\"")?;
    let (inner_x, inner_y) = point(after, "\"window_rect\"")?;
    Some((rect_x + inner_x, rect_y + inner_y))
}

/// `x` and `y` of the first object named `name` in `json`.
fn point(json: &str, name: &str) -> Option<(i32, i32)> {
    let object = &json[json.find(name)?..];
    let object = &object[..object.find('}')?];
    Some((number(object, "\"x\"")?, number(object, "\"y\"")?))
}

fn number(object: &str, key: &str) -> Option<i32> {
    let rest = object[object.find(key)? + key.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| c != '-' && !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn frame(kind: u32, payload: &str) -> Vec<u8> {
    let len = u32::try_from(payload.len()).expect("sway command fits u32");
    [
        MAGIC.as_slice(),
        &len.to_ne_bytes(),
        &kind.to_ne_bytes(),
        payload.as_bytes(),
    ]
    .concat()
}

fn payload_len(header: &[u8; 14]) -> io::Result<usize> {
    if &header[..6] != MAGIC {
        return Err(io::Error::other("sway: reply without i3-ipc magic"));
    }
    let len = u32::from_ne_bytes([header[6], header[7], header[8], header[9]]);
    usize::try_from(len).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::thread;

    use super::*;

    fn fake_sway(reply: &'static str) -> (Sway, thread::JoinHandle<String>) {
        let dir = std::env::temp_dir().join(format!(
            "wimp-sway-test-{}-{}",
            std::process::id(),
            reply.len()
        ));
        if dir.exists() {
            std::fs::remove_file(&dir).expect("remove stale socket");
        }
        let listener = UnixListener::bind(&dir).expect("bind fake sway");
        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().expect("client connects");
            let mut header = [0u8; 14];
            conn.read_exact(&mut header).expect("header");
            let mut payload = vec![0u8; payload_len(&header).expect("valid header")];
            conn.read_exact(&mut payload).expect("payload");
            conn.write_all(&frame(RUN_COMMAND, reply)).expect("reply");
            String::from_utf8(payload).expect("utf8 command")
        });
        (
            Sway {
                socket: dir,
                app: "rstext".into(),
            },
            server,
        )
    }

    #[test]
    fn finds_marked_windows_content() {
        let tree = r#"{"nodes": [
            {"id": 4, "marks": ["other-1"], "rect": {"x": 0, "y": 0, "width": 9, "height": 9},
             "window_rect": {"x": 0, "y": 0, "width": 9, "height": 9}},
            {"id": 5, "marks": ["rstext-7-2"], "focused": false,
             "rect": { "x": 640, "y": -20, "width": 640, "height": 480 },
             "deco_rect": {"x": 0, "y": 0, "width": 0, "height": 0},
             "window_rect": { "x": 2, "y": 24, "width": 636, "height": 454 }}
        ]}"#;
        let cases = [
            ("rstext-7-2", Some((642, 4))),
            ("other-1", Some((0, 0))),
            ("rstext-7-9", None),
        ];
        for (mark, want) in cases {
            assert_eq!(content_origin(tree, mark), want, "{mark}");
        }
    }

    #[test]
    fn frames_round_trip() {
        let f = frame(RUN_COMMAND, "focus");
        let header: [u8; 14] = f[..14].try_into().expect("14 byte header");
        assert_eq!(
            (payload_len(&header).expect("valid"), &f[14..]),
            (5, b"focus".as_slice())
        );
        assert!(payload_len(b"i3-icp\0\0\0\0\0\0\0\0").is_err());
    }

    #[test]
    fn sends_commands_and_reads_success() {
        let cases = [
            (r#"[{"success": true}]"#, true),
            (
                r#"[{"success": false, "error": "No matching node"}]"#,
                false,
            ),
        ];
        for (reply, ok) in cases {
            let (sway, server) = fake_sway(reply);
            let result = sway.focus(7);
            let sent = server.join().expect("server thread");
            assert_eq!(
                sent,
                format!("[con_mark=\"rstext-{}-7\"] focus", std::process::id())
            );
            assert_eq!(result.is_ok(), ok, "{reply}");
            std::fs::remove_file(&sway.socket).expect("cleanup");
        }
    }
}
