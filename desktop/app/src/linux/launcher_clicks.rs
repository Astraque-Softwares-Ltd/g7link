// SPDX-License-Identifier: GPL-3.0-or-later
//! When the mouse is clicked, on Wayland: no app is told about clicks in others
//! there, but G7 Linux's helper sees them, for as long as this app asks. It says
//! only that there was one, not where, and nothing of the keyboard.
//!
//! Its socket takes and gives JSON-RPC messages, each behind its length in four
//! bytes.

use std::{
    env, io,
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

use serde::Deserialize;

/// How long the launcher may take to answer.
const ANSWERS: Duration = Duration::from_millis(500);
/// None of its answers here is longer.
const LONGEST: u32 = 64 * 1024;

const ASK: &str = r#"{"jsonrpc":"2.0","id":1,"method":"Ipc/watchClicks","params":{}}"#;
const CLICKED: &str = "Ipc/clicked";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Message {
    id: Option<i64>,
    method: Option<String>,
    result: Option<Seen>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Seen {
    seen: bool,
}

fn socket() -> Option<PathBuf> {
    let folder = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    folder.is_absolute().then(|| folder.join("g7linux/g7linux.sock"))
}

fn read(stream: &mut UnixStream) -> io::Result<Message> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length);
    if length > LONGEST {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too long an answer"));
    }
    let mut message = vec![0; length as usize];
    stream.read_exact(&mut message)?;
    Ok(serde_json::from_slice(&message)?)
}

/// Asks the launcher. `None` if it isn't there, doesn't know how or can't see
/// them.
fn ask(socket: &Path) -> Option<UnixStream> {
    let ask = || {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(ANSWERS))?;
        stream.set_write_timeout(Some(ANSWERS))?;
        let length = (ASK.len() as u32).to_ne_bytes();
        stream.write_all(&[&length, ASK.as_bytes()].concat())?;
        loop {
            let message = read(&mut stream)?;
            if message.id == Some(1) {
                stream.set_read_timeout(None)?;
                return io::Result::Ok(message.result.is_some_and(|result| result.seen).then_some(stream));
            }
        }
    };
    ask().inspect_err(|error| tracing::debug!(%error, "the launcher doesn't tell about clicks")).ok()?
}

/// Whether the launcher is there and can tell.
pub(crate) fn possible() -> bool {
    socket().is_some_and(|socket| ask(&socket).is_some())
}

/// What it's doing.
#[derive(Debug)]
enum State {
    Asks,
    Listens(UnixStream),
    Over,
}

/// Clicks are told while this lives.
#[derive(Debug)]
pub(crate) struct Watch {
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<()>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watch {
    /// Doesn't wait for the launcher. `can` is called once if it can tell, before
    /// the first click, and `lost` if it's gone before this is.
    pub(crate) fn begin(
        can: impl FnOnce() + Send + 'static,
        clicked: impl Fn() + Send + 'static,
        lost: impl FnOnce() + Send + 'static,
    ) -> Option<Self> {
        Self::on(socket()?, can, clicked, lost)
    }

    fn on(
        socket: PathBuf,
        can: impl FnOnce() + Send + 'static,
        clicked: impl Fn() + Send + 'static,
        lost: impl FnOnce() + Send + 'static,
    ) -> Option<Self> {
        let state = Arc::new(Mutex::new(State::Asks));
        let shared = Arc::clone(&state);
        let listen = move || {
            let Some(mut stream) = ask(&socket) else { return };
            let Ok(kept) = stream.try_clone() else { return };
            {
                let mut state = lock(&shared);
                if matches!(*state, State::Over) {
                    return;
                }
                *state = State::Listens(kept);
            }
            can();
            // Until it's over, or the launcher is gone.
            while let Ok(message) = read(&mut stream) {
                if message.method.as_deref() == Some(CLICKED) {
                    clicked();
                }
            }
            if !matches!(*lock(&shared), State::Over) {
                lost();
            }
        };
        let thread = std::thread::Builder::new().name("recorder-clicks".into()).spawn(listen).ok()?;
        Some(Self { state, thread: Some(thread) })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let State::Listens(stream) = std::mem::replace(&mut *lock(&self.state), State::Over) {
            let _ = stream.shutdown(Shutdown::Both);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixListener, sync::mpsc};

    use super::*;

    fn write(stream: &mut UnixStream, message: &str) {
        stream.write_all(&(message.len() as u32).to_ne_bytes()).expect("written");
        stream.write_all(message.as_bytes()).expect("written");
    }

    /// A launcher that answers with this.
    fn launcher(answers: &'static [&'static str]) -> (tempfile::TempDir, PathBuf, JoinHandle<bool>) {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("g7linux.sock");
        let listener = UnixListener::bind(&path).expect("a socket");
        let serve = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            let mut asked = vec![0; 4 + ASK.len()];
            stream.read_exact(&mut asked).expect("asked");
            assert_eq!(&asked[4..], ASK.as_bytes());
            for answer in answers {
                write(&mut stream, answer);
            }
            // It hears when nobody listens any more.
            stream.read(&mut [0; 8]).is_ok_and(|count| count == 0)
        });
        (folder, path, serve)
    }

    #[test]
    fn clicks_are_told_until_nobody_listens() {
        let (_folder, path, serve) = launcher(&[
            r#"{"jsonrpc":"2.0","method":"Ipc/focusTab","params":{"req":{"tabId":3}}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"seen":true}}"#,
            r#"{"jsonrpc":"2.0","method":"Ipc/clicked","params":{}}"#,
            r#"{"jsonrpc":"2.0","method":"Ipc/clicked","params":{}}"#,
        ]);
        let (tell, told) = mpsc::channel();
        let can = tell.clone();
        let watch = Watch::on(
            path,
            move || can.send("can").expect("told"),
            move || {
                tell.send("click").expect("told");
            },
            || unreachable!("it was there all the time"),
        );
        for expected in ["can", "click", "click"] {
            assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(expected));
        }
        drop(watch);
        assert!(serve.join().expect("served"));
        assert!(told.try_recv().is_err());
    }

    #[test]
    fn a_launcher_that_quits_is_noticed() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("g7linux.sock");
        let listener = UnixListener::bind(&path).expect("a socket");
        let (tell, told) = mpsc::channel();
        let lost = tell.clone();
        let watch = Watch::on(
            path,
            || (),
            move || {
                tell.send("click").expect("told");
            },
            move || lost.send("lost").expect("told"),
        );
        let (mut stream, _) = listener.accept().expect("a connection");
        stream.read_exact(&mut vec![0; 4 + ASK.len()]).expect("asked");
        write(&mut stream, r#"{"jsonrpc":"2.0","id":1,"result":{"seen":true}}"#);
        write(&mut stream, r#"{"jsonrpc":"2.0","method":"Ipc/clicked","params":{}}"#);
        drop(stream);
        for expected in ["click", "lost"] {
            assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(expected));
        }
        drop(watch);
    }

    #[test]
    fn a_launcher_that_cannot_tell_is_left_alone() {
        for answer in [
            r#"{"jsonrpc":"2.0","id":1,"result":{"seen":false}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":"unknown method"}"#,
            "[",
        ] {
            let (_folder, path, serve) = launcher(Vec::leak(vec![answer]));
            assert!(ask(&path).is_none(), "{answer}");
            assert!(serve.join().expect("served"));
        }
        let nothing = || unreachable!("there's no launcher");
        drop(Watch::on("/nowhere/g7linux.sock".into(), nothing, nothing, nothing).expect("begun"));
    }
}
