// SPDX-License-Identifier: GPL-3.0-only
//! Programs as processes. Three threads look after each: one per output
//! stream, one of which also waits for the end.

use std::fs::{self, DirBuilder};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use super::{Event, File, LARGEST_FILE, Program};

/// Events a program may be ahead of whoever reads them.
const AHEAD: usize = 64;
const CHUNK: usize = 64 << 10;
/// How often to look whether a program that closed its outputs ended.
const LOOK_EVERY: Duration = Duration::from_millis(10);

pub struct Running {
    child: Arc<Mutex<Child>>,
    events: Receiver<Event>,
}

impl Running {
    pub fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

/// A program that has ended already cannot be stopped, nor needs it.
impl Drop for Running {
    fn drop(&mut self) {
        let _ = lock(&self.child).kill();
    }
}

fn lock(child: &Mutex<Child>) -> MutexGuard<'_, Child> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn start(program: Program, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Running> {
    let no_command = || io::Error::new(ErrorKind::InvalidInput, "no command to run");
    let (exe, words) = program.command.split_first().ok_or_else(no_command)?;
    let dir = if program.inputs.is_empty() && program.outputs.is_empty() {
        None
    } else {
        Some(WorkDir::with(&program.inputs)?)
    };
    let mut command = Command::new(exe);
    command
        .args(words)
        .args(&program.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = &dir {
        command.current_dir(&dir.0);
    }
    let mut child = command
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("{exe}: {e}")))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let child = Arc::new(Mutex::new(child));
    let (sender, events) = mpsc::sync_channel(AHEAD);
    let teller = Teller {
        sender,
        wake: Arc::new(wake),
    };
    let (process, outputs) = (Arc::clone(&child), program.outputs);
    thread::spawn(move || {
        let also = teller.clone();
        let errors = thread::spawn(move || also.pass_on(stderr, Event::Err));
        teller.pass_on(stdout, Event::Out);
        let _ = errors.join();
        let result = wait(&process).and_then(|()| teller.hand_over(dir.as_ref(), &outputs));
        drop(dir);
        teller.tell(Event::Ended(result));
    });
    Ok(Running { child, events })
}

/// Sends events and has someone look at them.
#[derive(Clone)]
struct Teller {
    sender: SyncSender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Teller {
    /// False when nobody listens any more.
    fn tell(&self, event: Event) -> bool {
        let heard = self.sender.send(event).is_ok();
        if heard {
            (self.wake)();
        }
        heard
    }

    /// Everything `stream` brings, as it comes.
    fn pass_on(&self, stream: Option<impl Read>, event: fn(Vec<u8>) -> Event) {
        let Some(mut stream) = stream else { return };
        let mut chunk = vec![0; CHUNK];
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => return,
                Ok(n) if self.tell(event(chunk[..n].to_vec())) => {}
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Ok(_) | Err(_) => return,
            }
        }
    }

    fn hand_over(&self, dir: Option<&WorkDir>, outputs: &[String]) -> Result<(), String> {
        let Some(dir) = dir else { return Ok(()) };
        for name in outputs {
            let file = dir.take(name).map_err(|e| format!("{name}: {e}"))?;
            self.tell(Event::Output(file));
        }
        Ok(())
    }
}

/// Waits without holding on to `child`, which someone may want to stop.
fn wait(child: &Mutex<Child>) -> Result<(), String> {
    loop {
        let status: Option<ExitStatus> = lock(child).try_wait().map_err(|e| e.to_string())?;
        match status {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(status.to_string()),
            None => thread::sleep(LOOK_EVERY),
        }
    }
}

/// A directory for one run, only for this user, gone when dropped.
struct WorkDir(PathBuf);

impl WorkDir {
    fn with(inputs: &[File]) -> io::Result<WorkDir> {
        let dir = WorkDir(new_dir()?);
        for file in inputs {
            fs::write(dir.0.join(&file.name), &file.bytes)?;
        }
        Ok(dir)
    }

    /// The file `name` as the program left it. Only a file: a link could
    /// lead to something the program itself was kept from.
    fn take(&self, name: &str) -> io::Result<File> {
        let path = self.0.join(name);
        let found = fs::symlink_metadata(&path)?;
        if !found.is_file() {
            return Err(io::Error::other("not a file"));
        }
        if found.len() > LARGEST_FILE as u64 {
            return Err(io::Error::other("too large"));
        }
        Ok(File {
            name: name.into(),
            bytes: fs::read(&path)?,
        })
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("wimp: {}: {e}", self.0.display());
        }
    }
}

/// In memory where there is a place for that, else among the temporary
/// files. Never one that exists, which someone else may have prepared.
fn new_dir() -> io::Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    loop {
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("wimp-{}-{n}", std::process::id()));
        match private_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", dir.display()))),
        }
    }
}

fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}
