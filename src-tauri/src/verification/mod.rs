//! Runner de comandos determinísticos (etapa 5.4): executa `test`/`lint`/
//! `build` — ou qualquer outro comando configurado — dentro do workspace de
//! um passo, um de cada vez, e captura exit code + cauda truncada de
//! stdout/stderr como `evidence::CommandOutcome`. É a fonte real do campo
//! `verification` do pacote de evidências (5.3), que ficava vazio até aqui.
//!
//! "Determinístico" aqui contrasta com o agente de IA no PTY: comandos são
//! fixos e roteirizados, nunca outra chamada a um modelo, e o runner nunca
//! trava indefinidamente — cada comando tem um limite de tempo explícito.

use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use crate::evidence::CommandOutcome;
use crate::security::redact;

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationCommand {
    pub label: String,
    pub command: String,
}

#[derive(Debug, Clone, Copy)]
pub struct VerificationLimits {
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl Default for VerificationLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(120),
            max_output_bytes: 4_000,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VerificationError {
    #[error("workspace inválido para verificação: {0}")]
    InvalidWorkspace(String),
    #[error("tarefa de verificação foi cancelada: {0}")]
    Join(String),
}

/// Executa os comandos em ordem, sempre um de cada vez — nunca em paralelo,
/// para que a saída de um comando nunca se misture com a de outro e para
/// que efeitos colaterais esperados (build antes de test, por exemplo)
/// aconteçam na ordem configurada. Nunca propaga pânico ou aborta a lista
/// por causa de um comando individual: falha ao iniciar ou timeout viram um
/// `CommandOutcome` com o problema descrito em `stderr_tail`, e o runner
/// sempre segue para o próximo comando.
pub async fn run_verification_commands(
    workspace: &Path,
    commands: &[VerificationCommand],
    limits: VerificationLimits,
) -> Result<Vec<CommandOutcome>, VerificationError> {
    if commands.is_empty() {
        return Ok(Vec::new());
    }
    if !workspace.is_dir() {
        return Err(VerificationError::InvalidWorkspace(format!(
            "{} não é um diretório",
            workspace.display()
        )));
    }
    let workspace = workspace.to_path_buf();
    let commands = commands.to_vec();
    tokio::task::spawn_blocking(move || {
        commands
            .iter()
            .map(|command| run_one(&workspace, command, limits))
            .collect()
    })
    .await
    .map_err(|error| VerificationError::Join(error.to_string()))
}

fn run_one(
    workspace: &Path,
    command: &VerificationCommand,
    limits: VerificationLimits,
) -> CommandOutcome {
    let mut child = match spawn(workspace, &command.command) {
        Ok(child) => child,
        Err(error) => {
            return CommandOutcome {
                label: command.label.clone(),
                command: command.command.clone(),
                exit_code: None,
                stdout_tail: String::new(),
                stderr_tail: format!("falha ao iniciar comando: {error}"),
                truncated: false,
            };
        }
    };
    // Drena stdout/stderr em threads dedicadas enquanto o processo roda: um
    // pipe cheio bloquearia o filho se ninguém estivesse lendo do outro
    // lado, o que travaria o `try_wait()` abaixo mesmo dentro do timeout.
    let stdout_handle = child
        .stdout
        .take()
        .map(|reader| std::thread::spawn(move || read_all(reader)));
    let stderr_handle = child
        .stderr
        .take()
        .map(|reader| std::thread::spawn(move || read_all(reader)));

    let deadline = Instant::now() + limits.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(_) => break None,
        }
    };
    let timed_out = status.is_none();
    if timed_out {
        let _ = child.kill();
        let _ = child.wait();
    }

    let stdout_bytes = stdout_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let (stdout_tail, stdout_truncated) = truncate_tail(
        &String::from_utf8_lossy(&stdout_bytes),
        limits.max_output_bytes,
    );
    let (mut stderr_tail, stderr_truncated) = truncate_tail(
        &String::from_utf8_lossy(&stderr_bytes),
        limits.max_output_bytes,
    );
    if timed_out {
        if !stderr_tail.is_empty() {
            stderr_tail.push('\n');
        }
        stderr_tail.push_str(&format!(
            "… comando cancelado após exceder o tempo limite de {:.0?} …",
            limits.timeout
        ));
    }

    CommandOutcome {
        label: command.label.clone(),
        command: command.command.clone(),
        exit_code: status.and_then(|status| status.code()),
        // Mesma política do transcript do PTY (`daemon::sessions::stream_output`):
        // esta saída vira parte do pacote de evidências (prompt do supervisor) e
        // da UI de Histórico, então um comando que ecoe uma variável de ambiente
        // com segredo não pode vazar por aqui.
        stdout_tail: redact(&stdout_tail),
        stderr_tail: redact(&stderr_tail),
        truncated: stdout_truncated || stderr_truncated || timed_out,
    }
}

fn spawn(workspace: &Path, command: &str) -> std::io::Result<std::process::Child> {
    let mut process = Command::new(shell_program());
    process
        .arg(shell_flag())
        .arg(command)
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process.spawn()
}

#[cfg(unix)]
fn shell_program() -> &'static str {
    "sh"
}

#[cfg(unix)]
fn shell_flag() -> &'static str {
    "-c"
}

#[cfg(windows)]
fn shell_program() -> &'static str {
    "cmd"
}

#[cfg(windows)]
fn shell_flag() -> &'static str {
    "/C"
}

fn read_all(mut reader: impl Read) -> Vec<u8> {
    let mut buffer = Vec::new();
    let _ = reader.read_to_end(&mut buffer);
    buffer
}

/// Mantém só os últimos `max_bytes` de saída, ajustado para não abrir com
/// uma linha cortada ao meio (mesma política de `evidence::read_transcript_tail`).
fn truncate_tail(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let cut = text.len() - max_bytes;
    let boundary = (cut..=text.len())
        .find(|&index| text.is_char_boundary(index))
        .unwrap_or(text.len());
    let mut tail = text[boundary..].to_owned();
    if let Some(first_newline) = tail.find('\n') {
        tail = tail[first_newline + 1..].to_owned();
    }
    (format!("… saída truncada …\n{tail}"), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn command(label: &str, command: &str) -> VerificationCommand {
        VerificationCommand {
            label: label.to_owned(),
            command: command.to_owned(),
        }
    }

    #[tokio::test]
    async fn runs_commands_in_order_and_captures_exit_code_and_streams() {
        let workspace = workspace();
        let outcomes = run_verification_commands(
            workspace.path(),
            &[
                command("lint", "echo out-1 && echo err-1 1>&2 && exit 0"),
                command("test", "echo out-2 && exit 7"),
            ],
            VerificationLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcomes.len(), 2);
        assert_eq!(outcomes[0].exit_code, Some(0));
        assert!(outcomes[0].stdout_tail.contains("out-1"));
        assert!(outcomes[0].stderr_tail.contains("err-1"));
        assert_eq!(outcomes[1].exit_code, Some(7));
        assert!(outcomes[1].stdout_tail.contains("out-2"));
    }

    #[tokio::test]
    async fn redacts_secrets_a_command_echoes_to_stdout_or_stderr() {
        let workspace = workspace();
        let outcomes = run_verification_commands(
            workspace.path(),
            &[command(
                "leaky",
                "echo API_KEY=super-secret-value && echo Authorization: Bearer abcdefghijklmnopqrstuvwxyz 1>&2",
            )],
            VerificationLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcomes.len(), 1);
        assert!(!outcomes[0].stdout_tail.contains("super-secret-value"));
        assert!(outcomes[0].stdout_tail.contains("API_KEY=[REDACTED]"));
        assert!(
            !outcomes[0]
                .stderr_tail
                .contains("abcdefghijklmnopqrstuvwxyz")
        );
    }

    #[tokio::test]
    async fn runs_inside_the_given_workspace() {
        let workspace = workspace();
        std::fs::write(workspace.path().join("marker.txt"), "here\n").unwrap();
        let outcomes = run_verification_commands(
            workspace.path(),
            &[command("check", "ls")],
            VerificationLimits::default(),
        )
        .await
        .unwrap();
        assert!(outcomes[0].stdout_tail.contains("marker.txt"));
    }

    #[tokio::test]
    async fn kills_a_command_that_exceeds_the_timeout() {
        let workspace = workspace();
        let limits = VerificationLimits {
            timeout: Duration::from_millis(150),
            max_output_bytes: 4_000,
        };
        let outcomes =
            run_verification_commands(workspace.path(), &[command("hang", "sleep 5")], limits)
                .await
                .unwrap();
        assert_eq!(outcomes[0].exit_code, None);
        assert!(outcomes[0].truncated);
        assert!(outcomes[0].stderr_tail.contains("tempo limite"));
    }

    #[tokio::test]
    async fn a_failing_spawn_does_not_stop_the_remaining_commands() {
        let workspace = workspace();
        let outcomes = run_verification_commands(
            workspace.path(),
            &[
                command("missing", "/definitely/not/a/real/binary --flag"),
                command("ok", "echo still-runs"),
            ],
            VerificationLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcomes.len(), 2);
        assert!(outcomes[1].stdout_tail.contains("still-runs"));
    }

    #[tokio::test]
    async fn truncates_large_output_keeping_only_the_tail() {
        let workspace = workspace();
        let limits = VerificationLimits {
            timeout: Duration::from_secs(10),
            max_output_bytes: 200,
        };
        let outcomes = run_verification_commands(
            workspace.path(),
            &[command(
                "noisy",
                "for i in $(seq 1 500); do echo \"line $i\"; done",
            )],
            limits,
        )
        .await
        .unwrap();
        let outcome = &outcomes[0];
        assert!(outcome.truncated);
        assert!(outcome.stdout_tail.contains("line 500"));
        assert!(!outcome.stdout_tail.contains("line 1\n"));
    }

    #[tokio::test]
    async fn rejects_a_nonexistent_workspace() {
        let error = run_verification_commands(
            Path::new("/definitely/not/a/real/workspace"),
            &[command("noop", "true")],
            VerificationLimits::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, VerificationError::InvalidWorkspace(_)));
    }

    #[tokio::test]
    async fn an_empty_command_list_returns_immediately() {
        let workspace = workspace();
        let outcomes =
            run_verification_commands(workspace.path(), &[], VerificationLimits::default())
                .await
                .unwrap();
        assert!(outcomes.is_empty());
    }
}
