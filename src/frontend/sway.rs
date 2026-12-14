//! Raising windows through sway's IPC: winit cannot focus windows on
//! Wayland. Each window marks itself when it gains focus, so it can be
//! focused by mark later. Protocol: `i3-ipc`, payload length, message type
//! (both u32, native byte order), payload.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

const MAGIC: &[u8; 6] = b"i3-ipc";
const RUN_COMMAND: u32 = 0;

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

    fn command(&self, cmd: &str) -> io::Result<()> {
        let mut stream = UnixStream::connect(&self.socket)?;
        stream.write_all(&frame(RUN_COMMAND, cmd))?;
        let mut header = [0u8; 14];
        stream.read_exact(&mut header)?;
        let len = payload_len(&header)?;
        let mut reply = vec![0u8; len];
        stream.read_exact(&mut reply)?;
        let reply = String::from_utf8_lossy(&reply);
        if reply.contains("\"success\": false") || reply.contains("\"success\":false") {
            return Err(io::Error::other(format!("sway: {cmd}: {reply}")));
        }
        Ok(())
    }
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
                app: "zap".into(),
            },
            server,
        )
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
                format!("[con_mark=\"zap-{}-7\"] focus", std::process::id())
            );
            assert_eq!(result.is_ok(), ok, "{reply}");
            std::fs::remove_file(&sway.socket).expect("cleanup");
        }
    }
}
