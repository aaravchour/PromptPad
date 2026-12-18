//! Single-instance launcher over a per-user local socket (no TCP).
//!
//! Frames are a 4-byte big-endian length followed by compact JSON. A client
//! sends `{cmd, path, id}`; the server answers `{id, status, message}` where
//! status is `ok`, `accepted` (wait started), `cancelled` or `error`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

pub const MAX_FRAME: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Activate,
    New,
    Open(PathBuf),
    Wait(PathBuf),
}

impl Command {
    fn name(&self) -> &'static str {
        match self {
            Command::Activate => "activate",
            Command::New => "new",
            Command::Open(_) => "open",
            Command::Wait(_) => "wait",
        }
    }
}

/// What the window answers to a request.
pub enum Response {
    Ok,
    Error(String),
    /// The document is waiting; `true` arrives on Save and return, `false` on cancel.
    Waiting {
        token: u64,
        done: Receiver<bool>,
    },
}

/// A request handed from the socket thread to the window.
pub struct Request {
    pub command: Command,
    pub respond: Sender<Response>,
}

/// Events the socket thread raises for the window.
pub enum Event {
    Request(Request),
    /// The process waiting on `token` disconnected; cancel its wait.
    CallerGone(u64),
}

#[derive(Serialize, Deserialize)]
struct WireRequest {
    cmd: String,
    path: String,
    id: String,
}

#[derive(Serialize, Deserialize)]
struct WireReply {
    id: String,
    status: String,
    #[serde(default)]
    message: String,
}

pub fn frame<T: Serialize>(value: &T) -> Vec<u8> {
    let payload = serde_json::to_vec(value).unwrap_or_default();
    let mut out = (payload.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&payload);
    out
}

/// Takes one complete frame from the front of `buffer`. `Err` means the stream is invalid.
pub fn take_frame(buffer: &mut Vec<u8>) -> Result<Option<Vec<u8>>, ()> {
    if buffer.len() < 4 {
        return Ok(None);
    }
    let length = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(());
    }
    if buffer.len() < 4 + length {
        return Ok(None);
    }
    let payload = buffer[4..4 + length].to_vec();
    buffer.drain(..4 + length);
    Ok(Some(payload))
}

pub fn endpoint_name(profile: &Path) -> String {
    #[cfg(unix)]
    let user = unsafe { libc_getuid() }.to_string();
    #[cfg(not(unix))]
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let hash = hex::encode(Sha256::digest(profile.to_string_lossy().as_bytes()));
    format!("promptpad-{user}-{}", &hash[..16])
}

#[cfg(unix)]
unsafe extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

pub fn socket_path(endpoint: &str) -> PathBuf {
    std::env::temp_dir().join(endpoint)
}

pub enum Forward {
    /// No running instance answered.
    NotRunning,
    /// The running instance handled it; the value is the process exit code.
    Done(i32, Option<String>),
}

#[cfg(unix)]
pub fn forward_if_running(endpoint: &str, command: &Command) -> Forward {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let Ok(mut socket) = UnixStream::connect(socket_path(endpoint)) else { return Forward::NotRunning };
    let path = match command {
        Command::Open(p) | Command::Wait(p) => p.to_string_lossy().into_owned(),
        _ => String::new(),
    };
    if path.len() > 16_384 {
        return Forward::Done(2, Some("Request is too long.".into()));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let request = WireRequest { cmd: command.name().into(), path, id: id.clone() };
    if socket.write_all(&frame(&request)).is_err() {
        return Forward::NotRunning;
    }
    let waiting = matches!(command, Command::Wait(_));
    let _ = socket.set_read_timeout(if waiting { None } else { Some(Duration::from_secs(5)) });
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match socket.read(&mut chunk) {
            Ok(0) | Err(_) => return Forward::Done(2, Some("The editor did not complete the request.".into())),
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
        loop {
            match take_frame(&mut buffer) {
                Err(()) => return Forward::Done(2, Some("Invalid editor response length.".into())),
                Ok(None) => break,
                Ok(Some(payload)) => {
                    let Ok(reply) = serde_json::from_slice::<WireReply>(&payload) else {
                        return Forward::Done(2, Some("Invalid editor response.".into()));
                    };
                    if reply.id != id {
                        return Forward::Done(2, Some("Invalid editor response.".into()));
                    }
                    match reply.status.as_str() {
                        "accepted" if waiting => continue,
                        "ok" => return Forward::Done(0, None),
                        _ => {
                            let message = if reply.message.is_empty() {
                                "The request was cancelled.".into()
                            } else {
                                reply.message
                            };
                            return Forward::Done(2, Some(message));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(not(unix))]
pub fn forward_if_running(_endpoint: &str, _command: &Command) -> Forward {
    Forward::NotRunning
}

pub struct Server {
    #[cfg(unix)]
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Starts listening. Events go to `events`; `wake` asks the UI to repaint.
#[cfg(unix)]
pub fn start(endpoint: &str, events: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Server, String> {
    use std::os::unix::net::{UnixListener, UnixStream};
    let path = socket_path(endpoint);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(_) => {
            if UnixStream::connect(&path).is_ok() {
                return Err("Another PromptPad instance is already running.".into());
            }
            let _ = std::fs::remove_file(&path);
            UnixListener::bind(&path).map_err(|e| e.to_string())?
        }
    };
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    std::thread::Builder::new()
        .name("promptpad-ipc".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let events = events.clone();
                let wake = wake.clone();
                std::thread::spawn(move || handle(stream, events, wake));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Server { path })
}

#[cfg(not(unix))]
pub fn start(_endpoint: &str, _events: Sender<Event>, _wake: Arc<dyn Fn() + Send + Sync>) -> Result<Server, String> {
    Ok(Server {})
}

#[cfg(unix)]
fn handle(mut socket: std::os::unix::net::UnixStream, events: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) {
    use std::io::{Read, Write};
    use std::time::Duration;

    let reply = |socket: &mut std::os::unix::net::UnixStream, id: &str, status: &str, message: &str| {
        let _ = socket.write_all(&frame(&WireReply { id: id.into(), status: status.into(), message: message.into() }));
    };
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let payload = loop {
        match take_frame(&mut buffer) {
            Err(()) => return,
            Ok(Some(p)) => break p,
            Ok(None) => {}
        }
        match socket.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
        if buffer.len() > MAX_FRAME + 4 {
            return;
        }
    };
    let Ok(request) = serde_json::from_slice::<WireRequest>(&payload) else {
        reply(&mut socket, "", "error", "Invalid request.");
        return;
    };
    let id = request.id.clone();
    let path = PathBuf::from(&request.path);
    let command = match request.cmd.as_str() {
        "activate" => Some(Command::Activate),
        "new" => Some(Command::New),
        "open" if !request.path.is_empty() => Some(Command::Open(path)),
        "wait" if !request.path.is_empty() => Some(Command::Wait(path)),
        _ => None,
    };
    let (Some(command), false, false) = (command, id.is_empty() || id.len() > 100, request.path.len() > 16_384) else {
        reply(&mut socket, &id, "error", "Invalid request.");
        return;
    };
    let (respond, response) = std::sync::mpsc::channel();
    if events.send(Event::Request(Request { command, respond })).is_err() {
        return;
    }
    wake();
    match response.recv() {
        Ok(Response::Ok) => reply(&mut socket, &id, "ok", ""),
        Ok(Response::Error(message)) => reply(&mut socket, &id, "error", &message),
        Ok(Response::Waiting { token, done }) => {
            reply(&mut socket, &id, "accepted", "");
            let _ = socket.set_nonblocking(true);
            loop {
                match done.recv_timeout(Duration::from_millis(250)) {
                    Ok(success) => {
                        let _ = socket.set_nonblocking(false);
                        reply(&mut socket, &id, if success { "ok" } else { "cancelled" }, "");
                        return;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                        let _ = socket.set_nonblocking(false);
                        reply(&mut socket, &id, "cancelled", "");
                        return;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        let mut probe = [0u8; 1];
                        match socket.read(&mut probe) {
                            Ok(0) => {
                                let _ = events.send(Event::CallerGone(token));
                                wake();
                                return;
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                            Ok(_) => {}
                            Err(_) => {
                                let _ = events.send(Event::CallerGone(token));
                                wake();
                                return;
                            }
                        }
                    }
                }
            }
        }
        Err(_) => reply(&mut socket, &id, "error", "The editor closed."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_reject_oversize() {
        let mut buffer = frame(&WireReply { id: "1".into(), status: "ok".into(), message: String::new() });
        buffer.extend_from_slice(&[0, 0]);
        let payload = take_frame(&mut buffer).unwrap().unwrap();
        let reply: WireReply = serde_json::from_slice(&payload).unwrap();
        assert_eq!(reply.status, "ok");
        assert_eq!(buffer, vec![0, 0]);
        let mut bad = vec![0, 2, 0, 0];
        assert!(take_frame(&mut bad).is_err());
        let mut empty = vec![0, 0, 0, 0];
        assert!(take_frame(&mut empty).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn open_and_wait_round_trip() {
        let profile = std::env::temp_dir().join(format!("promptpad-ipc-{}", uuid::Uuid::new_v4().simple()));
        let endpoint = endpoint_name(&profile);
        let (tx, rx) = std::sync::mpsc::channel();
        let server = start(&endpoint, tx, Arc::new(|| {})).unwrap();
        assert!(start(&endpoint, std::sync::mpsc::channel().0, Arc::new(|| {})).is_err());

        let window = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let Ok(Event::Request(request)) = rx.recv() else { panic!("expected request") };
                seen.push(request.command.clone());
                match request.command {
                    Command::Wait(_) => {
                        let (done_tx, done_rx) = std::sync::mpsc::channel();
                        request.respond.send(Response::Waiting { token: 7, done: done_rx }).unwrap();
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        done_tx.send(true).unwrap();
                    }
                    _ => request.respond.send(Response::Ok).unwrap(),
                }
            }
            seen
        });
        assert!(matches!(forward_if_running(&endpoint, &Command::Open("/tmp/a.md".into())), Forward::Done(0, None)));
        assert!(matches!(forward_if_running(&endpoint, &Command::Wait("/tmp/b.md".into())), Forward::Done(0, None)));
        let seen = window.join().unwrap();
        assert_eq!(seen, vec![Command::Open("/tmp/a.md".into()), Command::Wait("/tmp/b.md".into())]);
        drop(server);
        assert!(matches!(forward_if_running(&endpoint, &Command::Activate), Forward::NotRunning));
    }
}
