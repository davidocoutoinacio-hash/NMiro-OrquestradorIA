use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::{
        fs::OpenOptionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::json;
use uuid::Uuid;

use super::protocol::{
    Command, DaemonErrorPayload, DaemonEvent, Frame, PROTOCOL_VERSION, ProtocolError, read_frame,
    write_frame,
};
use super::sessions::{SUBSCRIBER_QUEUE_CAPACITY, SessionManager};

const SOCKET_FILE: &str = "ptyd.sock";
const TOKEN_FILE: &str = "ptyd.token";

#[derive(Debug, thiserror::Error)]
pub enum DaemonTransportError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),
    #[error("daemon authentication failed")]
    Authentication,
    #[error("daemon protocol mismatch: expected {expected}, received {received}")]
    VersionMismatch { expected: u16, received: u16 },
    #[error("unexpected daemon frame")]
    UnexpectedFrame,
    #[error("daemon error {code}: {message}")]
    Remote { code: String, message: String },
}

struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SOCKET_FILE)
}
fn token_path(data_dir: &Path) -> PathBuf {
    data_dir.join(TOKEN_FILE)
}

fn read_or_create_token(data_dir: &Path) -> Result<String, std::io::Error> {
    let path = token_path(data_dir);
    match fs::read_to_string(&path) {
        Ok(token) if !token.trim().is_empty() => Ok(token.trim().to_owned()),
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "empty daemon token",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            file.write_all(token.as_bytes())?;
            file.sync_all()?;
            Ok(token)
        }
        Err(error) => Err(error),
    }
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.as_bytes()
        .iter()
        .zip(right.as_bytes())
        .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

pub fn run_server(data_dir: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(data_dir)?;
    let token = read_or_create_token(data_dir)?;
    let socket = socket_path(data_dir);
    if socket.exists() {
        if UnixStream::connect(&socket).is_ok() {
            anyhow::bail!("PTY daemon is already running at {}", socket.display());
        }
        fs::remove_file(&socket)?;
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let _guard = SocketGuard(socket);
    let stopping = Arc::new(AtomicBool::new(false));
    let sessions = SessionManager::new(data_dir)?;

    while !stopping.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                let token = token.clone();
                let stopping = stopping.clone();
                let sessions = sessions.clone();
                thread::spawn(move || {
                    if let Err(error) = handle_client(stream, &token, stopping, sessions) {
                        eprintln!("PTY daemon client disconnected: {error}");
                    }
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn handle_client(
    mut stream: UnixStream,
    expected_token: &str,
    stopping: Arc<AtomicBool>,
    sessions: SessionManager,
) -> Result<(), DaemonTransportError> {
    match read_frame(&mut stream)? {
        Frame::Hello {
            protocol_version,
            token,
        } => {
            if !constant_time_eq(&token, expected_token) {
                return Err(DaemonTransportError::Authentication);
            }
            if protocol_version != PROTOCOL_VERSION {
                return Err(DaemonTransportError::VersionMismatch {
                    expected: PROTOCOL_VERSION,
                    received: protocol_version,
                });
            }
            write_frame(
                &mut stream,
                &Frame::HelloAck {
                    protocol_version: PROTOCOL_VERSION,
                },
            )?;
        }
        _ => return Err(DaemonTransportError::UnexpectedFrame),
    }

    loop {
        let frame = match read_frame(&mut stream) {
            Ok(frame) => frame,
            Err(ProtocolError::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let Frame::Request {
            request_id,
            command,
        } = frame
        else {
            return Err(DaemonTransportError::UnexpectedFrame);
        };
        if let Command::Attach {
            terminal_id,
            after_sequence,
        } = command
        {
            let (sender, receiver) = std::sync::mpsc::sync_channel(SUBSCRIBER_QUEUE_CAPACITY);
            match sessions.subscribe(&terminal_id, after_sequence, sender) {
                Ok(()) => {
                    write_frame(
                        &mut stream,
                        &success(request_id, json!({ "attached": true })),
                    )?;
                    while let Ok(event) = receiver.recv() {
                        write_frame(&mut stream, &Frame::Event { event })?;
                    }
                    return Ok(());
                }
                Err(error) => {
                    write_frame(
                        &mut stream,
                        &failure(request_id, "session_error", &error.to_string()),
                    )?;
                    continue;
                }
            }
        }
        let response = match command {
            Command::Ping => success(request_id, json!({ "protocolVersion": PROTOCOL_VERSION })),
            Command::ListSessions => match sessions.list() {
                Ok(items) => success(request_id, json!({ "sessions": items })),
                Err(error) => failure(request_id, "session_error", &error.to_string()),
            },
            Command::Replay {
                terminal_id,
                after_sequence,
            } => match sessions.replay(&terminal_id, after_sequence) {
                Ok(events) => success(request_id, json!({ "events": events })),
                Err(error) => failure(request_id, "session_error", &error.to_string()),
            },
            Command::Spawn {
                terminal_id,
                node_id,
                flow_id,
                provider_id,
                program,
                args,
                cwd,
                rows,
                cols,
                env,
            } => match sessions.spawn(
                terminal_id,
                node_id,
                flow_id,
                provider_id,
                program,
                args,
                cwd,
                rows,
                cols,
                env,
            ) {
                Ok(session) => success(
                    request_id,
                    serde_json::to_value(session).unwrap_or_default(),
                ),
                Err(error) => failure(request_id, "spawn_failed", &error.to_string()),
            },
            Command::Write {
                terminal_id,
                data_base64,
            } => {
                match BASE64
                    .decode(data_base64)
                    .map_err(|error| error.to_string())
                    .and_then(|data| {
                        sessions
                            .write(&terminal_id, &data)
                            .map_err(|error| error.to_string())
                    }) {
                    Ok(()) => success(request_id, json!({})),
                    Err(error) => failure(request_id, "write_failed", &error),
                }
            }
            Command::Resize {
                terminal_id,
                rows,
                cols,
            } => match sessions.resize(&terminal_id, rows, cols) {
                Ok(()) => success(request_id, json!({})),
                Err(error) => failure(request_id, "resize_failed", &error.to_string()),
            },
            Command::Kill { terminal_id } => match sessions.kill(&terminal_id) {
                Ok(()) => success(request_id, json!({})),
                Err(error) => failure(request_id, "kill_failed", &error.to_string()),
            },
            Command::DismissOrphan { terminal_id } => match sessions.dismiss_orphan(&terminal_id) {
                Ok(()) => success(request_id, json!({ "dismissed": true })),
                Err(error) => failure(request_id, "dismiss_orphan_failed", &error.to_string()),
            },
            Command::Shutdown { kill_agents } => {
                if kill_agents {
                    sessions.kill_all();
                }
                stopping.store(true, Ordering::Release);
                success(request_id, json!({ "stopping": true }))
            }
            Command::Attach { .. } => unreachable!(),
        };
        write_frame(&mut stream, &response)?;
    }
}

fn success(request_id: String, payload: serde_json::Value) -> Frame {
    Frame::Response {
        request_id,
        ok: true,
        payload: Some(payload),
        error: None,
    }
}

fn failure(request_id: String, code: &str, message: &str) -> Frame {
    Frame::Response {
        request_id,
        ok: false,
        payload: None,
        error: Some(DaemonErrorPayload {
            code: code.to_owned(),
            message: message.to_owned(),
        }),
    }
}

pub struct DaemonClient {
    stream: UnixStream,
}

impl DaemonClient {
    pub fn connect(data_dir: &Path) -> Result<Self, DaemonTransportError> {
        let token = fs::read_to_string(token_path(data_dir))?;
        let mut stream = UnixStream::connect(socket_path(data_dir))?;
        write_frame(
            &mut stream,
            &Frame::Hello {
                protocol_version: PROTOCOL_VERSION,
                token: token.trim().to_owned(),
            },
        )?;
        match read_frame(&mut stream)? {
            Frame::HelloAck { protocol_version } if protocol_version == PROTOCOL_VERSION => {
                Ok(Self { stream })
            }
            Frame::HelloAck { protocol_version } => Err(DaemonTransportError::VersionMismatch {
                expected: PROTOCOL_VERSION,
                received: protocol_version,
            }),
            _ => Err(DaemonTransportError::UnexpectedFrame),
        }
    }

    pub fn request(&mut self, command: Command) -> Result<serde_json::Value, DaemonTransportError> {
        let request_id = Uuid::new_v4().to_string();
        write_frame(
            &mut self.stream,
            &Frame::Request {
                request_id: request_id.clone(),
                command,
            },
        )?;
        match read_frame(&mut self.stream)? {
            Frame::Response {
                request_id: received,
                ok: true,
                payload,
                ..
            } if received == request_id => Ok(payload.unwrap_or(serde_json::Value::Null)),
            Frame::Response {
                request_id: received,
                ok: false,
                error: Some(error),
                ..
            } if received == request_id => Err(DaemonTransportError::Remote {
                code: error.code,
                message: error.message,
            }),
            _ => Err(DaemonTransportError::UnexpectedFrame),
        }
    }

    pub fn replay(
        &mut self,
        terminal_id: String,
        after_sequence: u64,
    ) -> Result<Vec<DaemonEvent>, DaemonTransportError> {
        let payload = self.request(Command::Replay {
            terminal_id,
            after_sequence,
        })?;
        let events = payload.get("events").cloned().unwrap_or_default();
        serde_json::from_value(events)
            .map_err(|error| DaemonTransportError::Protocol(ProtocolError::InvalidJson(error)))
    }

    pub fn subscribe(
        mut self,
        terminal_id: String,
        after_sequence: u64,
        mut on_event: impl FnMut(DaemonEvent) -> bool,
    ) -> Result<(), DaemonTransportError> {
        self.request(Command::Attach {
            terminal_id,
            after_sequence,
        })?;
        loop {
            match read_frame(&mut self.stream)? {
                Frame::Event { event } => {
                    if !on_event(event) {
                        return Ok(());
                    }
                }
                _ => return Err(DaemonTransportError::UnexpectedFrame),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn wait_for_daemon(data_dir: &Path) {
        for _ in 0..100 {
            if let Ok(mut client) = DaemonClient::connect(data_dir) {
                if client.request(Command::Ping).is_ok() {
                    return;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("daemon did not accept an authenticated ping");
    }

    #[test]
    fn daemon_authenticates_pings_and_shuts_down() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let server_path = path.clone();
        let server = thread::spawn(move || run_server(&server_path).unwrap());
        wait_for_daemon(&path);
        let mut client = DaemonClient::connect(&path).unwrap();
        let pong = client.request(Command::Ping).unwrap();
        assert_eq!(pong["protocolVersion"], PROTOCOL_VERSION);
        client
            .request(Command::Shutdown { kill_agents: true })
            .unwrap();
        server.join().unwrap();
        assert!(!socket_path(&path).exists());
    }

    #[test]
    fn daemon_rejects_a_wrong_token() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let server_path = path.clone();
        let server = thread::spawn(move || run_server(&server_path).unwrap());
        wait_for_daemon(&path);
        let mut stream = UnixStream::connect(socket_path(&path)).unwrap();
        write_frame(
            &mut stream,
            &Frame::Hello {
                protocol_version: PROTOCOL_VERSION,
                token: "wrong".into(),
            },
        )
        .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        assert!(read_frame(&mut stream).is_err());
        let mut client = DaemonClient::connect(&path).unwrap();
        client
            .request(Command::Shutdown { kill_agents: true })
            .unwrap();
        server.join().unwrap();
    }

    #[test]
    fn daemon_owns_a_pty_and_streams_replay_and_live_output() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let server_path = path.clone();
        let server = thread::spawn(move || run_server(&server_path).unwrap());
        wait_for_daemon(&path);

        let terminal_id = Uuid::new_v4().to_string();
        let mut client = DaemonClient::connect(&path).unwrap();
        let metadata = client
            .request(Command::Spawn {
                terminal_id: terminal_id.clone(),
                node_id: "node-test".into(),
                flow_id: "flow-test".into(),
                provider_id: "shell".into(),
                program: "/bin/sh".into(),
                args: vec![
                    "-c".into(),
                    "printf 'ready\\n'; IFS= read -r line; printf 'got:%s\\n' \"$line\"".into(),
                ],
                cwd: path.to_string_lossy().into_owned(),
                rows: 24,
                cols: 80,
                env: HashMap::new(),
            })
            .unwrap();
        assert_eq!(metadata["terminalId"], terminal_id);

        let subscriber = DaemonClient::connect(&path).unwrap();
        let subscribed_id = terminal_id.clone();
        let (event_sender, event_receiver) = std::sync::mpsc::channel();
        let subscription = thread::spawn(move || {
            subscriber
                .subscribe(subscribed_id, 0, |event| {
                    let keep_listening = !matches!(event, DaemonEvent::Exited { .. });
                    event_sender.send(event).unwrap();
                    keep_listening
                })
                .unwrap();
        });

        let first = event_receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(first, DaemonEvent::Output { sequence: 1, .. }));
        client
            .request(Command::Write {
                terminal_id: terminal_id.clone(),
                data_base64: BASE64.encode(b"hello\n"),
            })
            .unwrap();

        let mut output = String::new();
        loop {
            match event_receiver.recv_timeout(Duration::from_secs(2)).unwrap() {
                DaemonEvent::Output { data_base64, .. } => {
                    output.push_str(&String::from_utf8_lossy(
                        &BASE64.decode(data_base64).unwrap(),
                    ));
                }
                DaemonEvent::Exited { exit_code, .. } => {
                    assert_eq!(exit_code, 0);
                    break;
                }
                _ => {}
            }
        }
        assert!(output.contains("got:hello"), "output was {output:?}");
        subscription.join().unwrap();
        client
            .request(Command::Shutdown { kill_agents: true })
            .unwrap();
        server.join().unwrap();
    }

    #[test]
    fn daemon_replay_returns_buffered_output_without_registering_a_subscriber() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        let server_path = path.clone();
        let server = thread::spawn(move || run_server(&server_path).unwrap());
        wait_for_daemon(&path);

        let terminal_id = Uuid::new_v4().to_string();
        let mut client = DaemonClient::connect(&path).unwrap();
        client
            .request(Command::Spawn {
                terminal_id: terminal_id.clone(),
                node_id: "node-test".into(),
                flow_id: "flow-test".into(),
                provider_id: "shell".into(),
                program: "/bin/sh".into(),
                args: vec!["-c".into(), "printf 'hello-replay\\n'; sleep 5".into()],
                cwd: path.to_string_lossy().into_owned(),
                rows: 24,
                cols: 80,
                env: HashMap::new(),
            })
            .unwrap();

        // Nenhum `subscribe`/`Attach` foi feito para este terminal — a leitura
        // abaixo prova que o ring buffer é visível via `Replay` mesmo sem uma
        // assinatura ao vivo registrada, o caminho que repinta um xterm.js
        // recém-(re)criado.
        let mut events = Vec::new();
        for _ in 0..100 {
            events = client.replay(terminal_id.clone(), 0).unwrap();
            if !events.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!events.is_empty(), "expected buffered output within 2s");
        let output: String = events
            .iter()
            .map(|event| match event {
                DaemonEvent::Output { data_base64, .. } => {
                    String::from_utf8_lossy(&BASE64.decode(data_base64).unwrap()).into_owned()
                }
                _ => String::new(),
            })
            .collect();
        assert!(output.contains("hello-replay"), "output was {output:?}");

        let last_sequence = match events.last().unwrap() {
            DaemonEvent::Output { sequence, .. } => *sequence,
            _ => unreachable!(),
        };
        assert!(
            client
                .replay(terminal_id.clone(), last_sequence)
                .unwrap()
                .is_empty(),
            "replay after the last known sequence should be empty until new output arrives"
        );

        client
            .request(Command::Kill {
                terminal_id: terminal_id.clone(),
            })
            .unwrap();
        client
            .request(Command::Shutdown { kill_agents: true })
            .unwrap();
        server.join().unwrap();
    }
}
