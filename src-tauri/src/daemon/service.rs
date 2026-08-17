use std::{
    collections::HashSet,
    path::PathBuf,
    process::{Command as ProcessCommand, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    daemon::{
        DaemonClient,
        protocol::{Command, DaemonEvent, SessionMetadata},
    },
    pty::{SpawnPtyRequest, SpawnedPty},
};

#[derive(Debug, thiserror::Error)]
pub enum DaemonServiceError {
    #[error("daemon error: {0}")]
    Transport(#[from] super::unix::DaemonTransportError),
    #[error("failed to start daemon: {0}")]
    Start(#[from] std::io::Error),
    #[error("daemon did not become ready within the startup timeout")]
    StartupTimeout,
    #[error("invalid daemon response: {0}")]
    InvalidResponse(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyOutputEvent {
    terminal_id: String,
    sequence: u64,
    data_base64: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PtyExitEvent {
    terminal_id: String,
    exit_code: u32,
    signal: Option<String>,
}

#[derive(Clone)]
pub struct DaemonService {
    data_dir: PathBuf,
    attachments: Arc<Mutex<HashSet<String>>>,
}

impl DaemonService {
    pub fn connect_or_start(data_dir: PathBuf) -> Result<Self, DaemonServiceError> {
        let service = Self {
            data_dir,
            attachments: Arc::new(Mutex::new(HashSet::new())),
        };
        if service.ping().is_ok() {
            return Ok(service);
        }
        ProcessCommand::new(std::env::current_exe()?)
            .arg("--pty-daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if service.ping().is_ok() {
                return Ok(service);
            }
            thread::sleep(Duration::from_millis(25));
        }
        Err(DaemonServiceError::StartupTimeout)
    }

    pub fn ping(&self) -> Result<(), DaemonServiceError> {
        DaemonClient::connect(&self.data_dir)?.request(Command::Ping)?;
        Ok(())
    }

    pub fn spawn(
        &self,
        app: AppHandle,
        request: SpawnPtyRequest,
    ) -> Result<SpawnedPty, DaemonServiceError> {
        let mut client = DaemonClient::connect(&self.data_dir)?;
        let value = client.request(Command::Spawn {
            terminal_id: request.terminal_id.clone(),
            node_id: request.node_id,
            flow_id: request.flow_id,
            provider_id: request.provider_id,
            program: request.program.unwrap_or_else(|| "/bin/sh".to_owned()),
            args: request.args,
            cwd: request
                .cwd
                .unwrap_or(crate::workspace::default_workspace()?)
                .to_string_lossy()
                .into_owned(),
            rows: request.rows,
            cols: request.cols,
            env: request.env,
        })?;
        let metadata: SessionMetadata = serde_json::from_value(value)?;
        self.attach(app, metadata.terminal_id.clone(), 0);
        Ok(SpawnedPty {
            terminal_id: metadata.terminal_id,
            pid: metadata.pid,
            transcript_path: metadata.transcript_path,
        })
    }

    pub fn list_sessions(&self) -> Result<Vec<SessionMetadata>, DaemonServiceError> {
        let value = DaemonClient::connect(&self.data_dir)?.request(Command::ListSessions)?;
        Ok(serde_json::from_value(
            value
                .get("sessions")
                .cloned()
                .unwrap_or(serde_json::Value::Null),
        )?)
    }

    pub fn attach(&self, app: AppHandle, terminal_id: String, after_sequence: u64) {
        let should_attach = self
            .attachments
            .lock()
            .map(|mut attachments| attachments.insert(terminal_id.clone()))
            .unwrap_or(false);
        if !should_attach {
            // Já existe uma thread encaminhando eventos ao vivo deste terminal
            // para o webview inteiro (dedupe por terminal_id, abaixo) — mas ela
            // só fez o replay do ring buffer para o *primeiro* attach(), lá
            // atrás. Este caller pode ser um xterm.js recém-(re)criado com a
            // tela em branco (ex.: card remontado, reconexão a uma sessão já
            // rodando); sem repintar aqui, ele fica sem histórico até a
            // próxima saída do PTY — o "texto sumindo" relatado. Não chama
            // `handle_daemon_event`: esses bytes já foram processados pela
            // orquestração na primeira passagem, replayar de novo os
            // duplicaria.
            let data_dir = self.data_dir.clone();
            thread::spawn(move || {
                let Ok(mut client) = DaemonClient::connect(&data_dir) else {
                    return;
                };
                let Ok(events) = client.replay(terminal_id, after_sequence) else {
                    return;
                };
                for event in events {
                    if let DaemonEvent::Output {
                        terminal_id,
                        sequence,
                        data_base64,
                    } = event
                    {
                        let _ = app.emit(
                            "pty://output",
                            PtyOutputEvent {
                                terminal_id,
                                sequence,
                                data_base64,
                            },
                        );
                    }
                }
            });
            return;
        }
        let data_dir = self.data_dir.clone();
        let attachments = self.attachments.clone();
        thread::spawn(move || {
            let Ok(client) = DaemonClient::connect(&data_dir) else {
                if let Ok(mut current) = attachments.lock() {
                    current.remove(&terminal_id);
                }
                return;
            };
            let attached_id = terminal_id.clone();
            let _ = client.subscribe(terminal_id, after_sequence, |event| {
                app.state::<crate::orchestrator::OrchestrationService>()
                    .handle_daemon_event(app.clone(), event.clone());
                match event {
                    DaemonEvent::Output {
                        terminal_id,
                        sequence,
                        data_base64,
                    } => {
                        let _ = app.emit(
                            "pty://output",
                            PtyOutputEvent {
                                terminal_id,
                                sequence,
                                data_base64,
                            },
                        );
                        true
                    }
                    DaemonEvent::Exited {
                        terminal_id,
                        exit_code,
                        signal,
                    } => {
                        app.state::<crate::proxy::ProxyService>().stop(&terminal_id);
                        let _ = app.emit(
                            "pty://exit",
                            PtyExitEvent {
                                terminal_id,
                                exit_code,
                                signal,
                            },
                        );
                        false
                    }
                    _ => true,
                }
            });
            if let Ok(mut current) = attachments.lock() {
                current.remove(&attached_id);
            }
        });
    }

    fn request(&self, command: Command) -> Result<(), DaemonServiceError> {
        DaemonClient::connect(&self.data_dir)?.request(command)?;
        Ok(())
    }

    pub fn write(&self, terminal_id: String, data: Vec<u8>) -> Result<(), DaemonServiceError> {
        self.request(Command::Write {
            terminal_id,
            data_base64: BASE64.encode(data),
        })
    }

    pub fn resize(
        &self,
        terminal_id: String,
        rows: u16,
        cols: u16,
    ) -> Result<(), DaemonServiceError> {
        self.request(Command::Resize {
            terminal_id,
            rows,
            cols,
        })
    }

    pub fn kill(&self, terminal_id: String) -> Result<(), DaemonServiceError> {
        self.request(Command::Kill { terminal_id })
    }

    pub fn dismiss_orphan(&self, terminal_id: String) -> Result<(), DaemonServiceError> {
        self.request(Command::DismissOrphan { terminal_id })
    }

    pub fn shutdown(&self, kill_agents: bool) -> Result<(), DaemonServiceError> {
        self.request(Command::Shutdown { kill_agents })
    }

    pub fn kill_for_node(
        &self,
        node_id: &str,
        terminal_id: Option<&str>,
    ) -> Result<usize, DaemonServiceError> {
        let targets: Vec<_> = self
            .list_sessions()?
            .into_iter()
            .filter(|session| {
                session.node_id == node_id || terminal_id == Some(session.terminal_id.as_str())
            })
            .map(|session| (session.terminal_id, session.state))
            .collect();
        for (target, state) in &targets {
            if *state == super::protocol::SessionState::Orphaned {
                self.dismiss_orphan(target.clone())?;
            } else if *state == super::protocol::SessionState::Running {
                self.kill(target.clone())?;
            }
        }
        Ok(targets.len())
    }
}
