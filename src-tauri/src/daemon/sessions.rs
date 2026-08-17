use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc::SyncSender},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};

use crate::{
    daemon::protocol::{DaemonEvent, SessionMetadata, SessionState},
    security::StreamingRedactor,
};

const MAX_RING_BYTES: usize = 4 * 1024 * 1024;
pub const SUBSCRIBER_QUEUE_CAPACITY: usize = 1024;
const REGISTRY_FILE: &str = "pty-sessions.json";

type Writer = Arc<Mutex<Box<dyn Write + Send>>>;
type Master = Arc<Mutex<Box<dyn MasterPty + Send>>>;
type Killer = Arc<Mutex<Box<dyn ChildKiller + Send + Sync>>>;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("session already exists: {0}")]
    AlreadyExists(String),
    #[error("session not found: {0}")]
    NotFound(String),
    #[error("invalid PTY size")]
    InvalidSize,
    #[error("invalid working directory: {0}")]
    InvalidCwd(String),
    #[error("PTY error: {0}")]
    Pty(#[from] anyhow::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("session lock poisoned")]
    Poisoned,
}

struct Session {
    metadata: SessionMetadata,
    writer: Writer,
    master: Master,
    killer: Killer,
    subscribers: Vec<SyncSender<DaemonEvent>>,
    ring: VecDeque<DaemonEvent>,
    ring_bytes: usize,
}

#[derive(Clone)]
pub struct SessionManager {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    orphaned: Arc<Mutex<HashMap<String, SessionMetadata>>>,
    transcript_dir: PathBuf,
    registry_path: PathBuf,
    registry_lock: Arc<Mutex<()>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionRegistry {
    schema_version: u16,
    daemon_pid: u32,
    sessions: Vec<SessionMetadata>,
}

impl SessionManager {
    pub fn new(data_dir: &Path) -> Result<Self, std::io::Error> {
        let transcript_dir = data_dir.join("transcripts");
        std::fs::create_dir_all(&transcript_dir)?;
        let registry_path = data_dir.join(REGISTRY_FILE);
        let orphaned = load_registry(&registry_path)?
            .sessions
            .into_iter()
            .map(|mut session| {
                if session.state == SessionState::Running {
                    session.state = SessionState::Orphaned;
                }
                (session.terminal_id.clone(), session)
            })
            .collect();
        let manager = Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            orphaned: Arc::new(Mutex::new(orphaned)),
            transcript_dir,
            registry_path,
            registry_lock: Arc::new(Mutex::new(())),
        };
        manager.persist_registry()?;
        Ok(manager)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &self,
        terminal_id: String,
        node_id: String,
        flow_id: String,
        provider_id: String,
        program: String,
        args: Vec<String>,
        cwd: String,
        rows: u16,
        cols: u16,
        env: HashMap<String, String>,
    ) -> Result<SessionMetadata, SessionError> {
        if rows == 0 || cols == 0 {
            return Err(SessionError::InvalidSize);
        }
        let cwd_path = PathBuf::from(&cwd);
        if !cwd_path.is_dir() {
            return Err(SessionError::InvalidCwd(cwd));
        }
        if self
            .sessions
            .lock()
            .map_err(|_| SessionError::Poisoned)?
            .contains_key(&terminal_id)
        {
            return Err(SessionError::AlreadyExists(terminal_id));
        }
        let pair = native_pty_system().openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut command = CommandBuilder::new(&program);
        command.args(args);
        command.cwd(&cwd_path);
        // Estas variáveis existem somente no processo-filho. O ORQ nunca
        // altera o ambiente do sistema nem processos do mesmo CLI iniciados
        // em Terminal, iTerm, VS Code ou outro aplicativo.
        command.env("ORQ_MANAGED_TERMINAL", "1");
        command.env("ORQ_TERMINAL_ID", &terminal_id);
        if provider_id == "claude" {
            command.env("DISABLE_AUTOUPDATER", "1");
            command.env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
        }
        for (key, value) in env {
            command.env(key, value);
        }
        let mut child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let reader = pair.master.try_clone_reader()?;
        let writer = Arc::new(Mutex::new(pair.master.take_writer()?));
        let killer = Arc::new(Mutex::new(child.clone_killer()));
        let master = Arc::new(Mutex::new(pair.master));
        let transcript_path = self.transcript_dir.join(format!("{terminal_id}.log"));
        let transcript = File::create(&transcript_path)?;
        let metadata = SessionMetadata {
            terminal_id: terminal_id.clone(),
            node_id,
            flow_id,
            provider_id,
            pid: child.process_id(),
            process_started_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            program,
            cwd,
            rows,
            cols,
            last_sequence: 0,
            transcript_path: transcript_path.to_string_lossy().into_owned(),
            state: SessionState::Running,
        };
        self.sessions
            .lock()
            .map_err(|_| SessionError::Poisoned)?
            .insert(
                terminal_id.clone(),
                Session {
                    metadata: metadata.clone(),
                    writer,
                    master,
                    killer,
                    subscribers: Vec::new(),
                    ring: VecDeque::new(),
                    ring_bytes: 0,
                },
            );
        self.orphaned
            .lock()
            .map_err(|_| SessionError::Poisoned)?
            .remove(&terminal_id);
        self.persist_registry()?;
        let output_manager = self.clone();
        let output_id = terminal_id.clone();
        thread::spawn(move || stream_output(output_manager, output_id, reader, transcript));
        let exit_manager = self.clone();
        thread::spawn(move || {
            if let Ok(status) = child.wait() {
                exit_manager.mark_exited(
                    &terminal_id,
                    status.exit_code(),
                    status.signal().map(ToOwned::to_owned),
                );
            }
        });
        Ok(metadata)
    }

    pub fn list(&self) -> Result<Vec<SessionMetadata>, SessionError> {
        let mut items: Vec<_> = self
            .sessions
            .lock()
            .map_err(|_| SessionError::Poisoned)?
            .values()
            .map(|session| session.metadata.clone())
            .collect();
        items.extend(
            self.orphaned
                .lock()
                .map_err(|_| SessionError::Poisoned)?
                .values()
                .cloned(),
        );
        items.sort_by_key(|session| session.process_started_at);
        Ok(items)
    }

    pub fn subscribe(
        &self,
        terminal_id: &str,
        after_sequence: u64,
        sender: SyncSender<DaemonEvent>,
    ) -> Result<(), SessionError> {
        let mut sessions = self.sessions.lock().map_err(|_| SessionError::Poisoned)?;
        let session = sessions
            .get_mut(terminal_id)
            .ok_or_else(|| SessionError::NotFound(terminal_id.to_owned()))?;
        for event in session.ring.iter() {
            if matches!(event, DaemonEvent::Output { sequence, .. } if *sequence > after_sequence) {
                let _ = sender.try_send(event.clone());
            }
        }
        session.subscribers.push(sender);
        Ok(())
    }

    /// Mesma leitura do ring buffer usada por `subscribe`, mas sem registrar
    /// um assinante — uma consulta pontual para repintar um xterm.js que
    /// perdeu seu conteúdo (ex.: instância recriada), sem abrir uma segunda
    /// via de encaminhamento ao vivo para os mesmos eventos futuros.
    pub fn replay(
        &self,
        terminal_id: &str,
        after_sequence: u64,
    ) -> Result<Vec<DaemonEvent>, SessionError> {
        let sessions = self.sessions.lock().map_err(|_| SessionError::Poisoned)?;
        let session = sessions
            .get(terminal_id)
            .ok_or_else(|| SessionError::NotFound(terminal_id.to_owned()))?;
        Ok(session
            .ring
            .iter()
            .filter(|event| {
                matches!(event, DaemonEvent::Output { sequence, .. } if *sequence > after_sequence)
            })
            .cloned()
            .collect())
    }

    pub fn write(&self, terminal_id: &str, data: &[u8]) -> Result<(), SessionError> {
        let writer = {
            let sessions = self.sessions.lock().map_err(|_| SessionError::Poisoned)?;
            sessions
                .get(terminal_id)
                .ok_or_else(|| SessionError::NotFound(terminal_id.to_owned()))?
                .writer
                .clone()
        };
        let mut writer = writer.lock().map_err(|_| SessionError::Poisoned)?;
        writer.write_all(data)?;
        writer.flush()?;
        Ok(())
    }

    pub fn resize(&self, terminal_id: &str, rows: u16, cols: u16) -> Result<(), SessionError> {
        if rows == 0 || cols == 0 {
            return Err(SessionError::InvalidSize);
        }
        let master = {
            let mut sessions = self.sessions.lock().map_err(|_| SessionError::Poisoned)?;
            let session = sessions
                .get_mut(terminal_id)
                .ok_or_else(|| SessionError::NotFound(terminal_id.to_owned()))?;
            session.metadata.rows = rows;
            session.metadata.cols = cols;
            session.master.clone()
        };
        master
            .lock()
            .map_err(|_| SessionError::Poisoned)?
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })?;
        self.persist_registry()?;
        Ok(())
    }

    pub fn kill(&self, terminal_id: &str) -> Result<(), SessionError> {
        let killer = {
            let sessions = self.sessions.lock().map_err(|_| SessionError::Poisoned)?;
            sessions
                .get(terminal_id)
                .ok_or_else(|| SessionError::NotFound(terminal_id.to_owned()))?
                .killer
                .clone()
        };
        killer.lock().map_err(|_| SessionError::Poisoned)?.kill()?;
        Ok(())
    }

    pub fn dismiss_orphan(&self, terminal_id: &str) -> Result<(), SessionError> {
        let removed = self
            .orphaned
            .lock()
            .map_err(|_| SessionError::Poisoned)?
            .remove(terminal_id);
        if removed.is_none() {
            return Err(SessionError::NotFound(terminal_id.to_owned()));
        }
        // Nao envia sinal ao PID registrado: sessoes orfas nao possuem um
        // descritor confiavel e podem apontar para um PID reciclado.
        self.persist_registry()?;
        Ok(())
    }

    pub fn kill_all(&self) {
        let killers: Vec<_> = self
            .sessions
            .lock()
            .map(|sessions| {
                sessions
                    .values()
                    .map(|session| session.killer.clone())
                    .collect()
            })
            .unwrap_or_default();
        for killer in killers {
            if let Ok(mut killer) = killer.lock() {
                let _ = killer.kill();
            }
        }
    }

    fn publish_output(&self, terminal_id: &str, data: &[u8]) {
        if let Ok(mut sessions) = self.sessions.lock() {
            if let Some(session) = sessions.get_mut(terminal_id) {
                session.metadata.last_sequence += 1;
                let event = DaemonEvent::Output {
                    terminal_id: terminal_id.to_owned(),
                    sequence: session.metadata.last_sequence,
                    data_base64: BASE64.encode(data),
                };
                session.ring_bytes += data.len();
                session.ring.push_back(event.clone());
                while session.ring_bytes > MAX_RING_BYTES {
                    if let Some(DaemonEvent::Output { data_base64, .. }) = session.ring.pop_front()
                    {
                        session.ring_bytes =
                            session.ring_bytes.saturating_sub(data_base64.len() * 3 / 4);
                    } else {
                        break;
                    }
                }
                session
                    .subscribers
                    .retain(|subscriber| subscriber.try_send(event.clone()).is_ok());
            }
        }
    }

    fn mark_exited(&self, terminal_id: &str, exit_code: u32, signal: Option<String>) {
        if let Ok(mut sessions) = self.sessions.lock() {
            if let Some(session) = sessions.get_mut(terminal_id) {
                session.metadata.state = SessionState::Exited;
                let event = DaemonEvent::Exited {
                    terminal_id: terminal_id.to_owned(),
                    exit_code,
                    signal,
                };
                session
                    .subscribers
                    .retain(|subscriber| subscriber.try_send(event.clone()).is_ok());
            }
        }
        let _ = self.persist_registry();
    }

    fn persist_registry(&self) -> Result<(), std::io::Error> {
        let _guard = self
            .registry_lock
            .lock()
            .map_err(|_| std::io::Error::other("registry lock poisoned"))?;
        let mut sessions: Vec<_> = self
            .sessions
            .lock()
            .map_err(|_| std::io::Error::other("session lock poisoned"))?
            .values()
            .map(|session| session.metadata.clone())
            .collect();
        sessions.extend(
            self.orphaned
                .lock()
                .map_err(|_| std::io::Error::other("orphan lock poisoned"))?
                .values()
                .cloned(),
        );
        let registry = SessionRegistry {
            schema_version: 1,
            daemon_pid: std::process::id(),
            sessions,
        };
        let bytes = serde_json::to_vec_pretty(&registry)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        let temporary = self.registry_path.with_extension("json.tmp");
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temporary)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(temporary, &self.registry_path)?;
        Ok(())
    }
}

fn load_registry(path: &Path) -> Result<SessionRegistry, std::io::Error> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(SessionRegistry::default())
        }
        Err(error) => Err(error),
    }
}

fn stream_output(
    manager: SessionManager,
    terminal_id: String,
    mut reader: Box<dyn Read + Send>,
    mut transcript: File,
) {
    let mut buffer = [0_u8; 8192];
    let mut redactor = StreamingRedactor::default();
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                let safe = redactor.push(&buffer[..count]);
                let _ = transcript.write_all(safe.as_bytes());
                manager.publish_output(&terminal_id, &buffer[..count]);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = transcript.write_all(redactor.finish().as_bytes());
    let _ = transcript.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashMap, process::Command as ProcessCommand};

    #[test]
    fn previous_running_sessions_are_persisted_as_orphaned() {
        let directory = tempfile::tempdir().unwrap();
        let registry_path = directory.path().join(REGISTRY_FILE);
        let metadata = SessionMetadata {
            terminal_id: "terminal-before-crash".into(),
            node_id: "node-1".into(),
            flow_id: "default".into(),
            provider_id: "codex".into(),
            pid: Some(4242),
            process_started_at: 123,
            program: "codex".into(),
            cwd: directory.path().to_string_lossy().into_owned(),
            rows: 24,
            cols: 80,
            last_sequence: 7,
            transcript_path: "transcripts/terminal-before-crash.log".into(),
            state: SessionState::Running,
        };
        std::fs::write(
            &registry_path,
            serde_json::to_vec(&SessionRegistry {
                schema_version: 1,
                daemon_pid: 999,
                sessions: vec![metadata],
            })
            .unwrap(),
        )
        .unwrap();

        let manager = SessionManager::new(directory.path()).unwrap();
        let sessions = manager.list().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].state, SessionState::Orphaned);

        let persisted: SessionRegistry =
            serde_json::from_slice(&std::fs::read(&registry_path).unwrap()).unwrap();
        assert_eq!(persisted.sessions[0].state, SessionState::Orphaned);
        assert_ne!(persisted.daemon_pid, 999);

        manager.dismiss_orphan("terminal-before-crash").unwrap();
        assert!(manager.list().unwrap().is_empty());
        let persisted: SessionRegistry =
            serde_json::from_slice(&std::fs::read(&registry_path).unwrap()).unwrap();
        assert!(persisted.sessions.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn kill_all_never_signals_an_external_process() {
        let directory = tempfile::tempdir().unwrap();
        let manager = SessionManager::new(directory.path()).unwrap();
        let mut external = ProcessCommand::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .unwrap();

        manager
            .spawn(
                "owned-terminal".into(),
                "node-1".into(),
                "flow-1".into(),
                "shell".into(),
                "/bin/sh".into(),
                vec!["-c".into(), "read line".into()],
                directory.path().to_string_lossy().into_owned(),
                24,
                80,
                HashMap::new(),
            )
            .unwrap();

        manager.kill_all();
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert!(external.try_wait().unwrap().is_none());

        let _ = external.kill();
        let _ = external.wait();
    }
}
