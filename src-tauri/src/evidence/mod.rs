//! Montador do pacote de evidências (etapa 5.3): consolida o diff truncado
//! por arquivo entre os snapshots-sombra do passo, a cauda do transcript e
//! os dados da própria etapa do plano. É a entrada que o supervisor
//! headless (5.5) vai receber; a saída de comandos de verificação (5.4)
//! ainda não existe e fica como um campo pronto, sempre vazio por ora.
//!
//! Truncamento é tratado como requisito, não otimização (`docs/PLANO.md`,
//! Fase 5): cada componente tem um limite explícito para que o pacote nunca
//! estoure a janela de contexto do supervisor silenciosamente.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::Duration,
};

use serde::Serialize;

use crate::{
    store::{Store, StoreError},
    vcs::{DiffEvidence, VcsError, VcsService},
    verification::{self, VerificationCommand, VerificationError},
};

/// Limites de truncamento do pacote. Os valores padrão são um ponto de
/// partida deliberado (ver ADR correspondente em `docs/DECISIONS.md`), não
/// medição definitiva — `docs/DECISIONS.md` mantém a pendência de ajustá-los
/// com pacotes reais assim que a 5.5 estiver ligada a um supervisor real.
#[derive(Debug, Clone, Copy)]
pub struct EvidenceLimits {
    pub max_files: usize,
    pub max_patch_lines_per_file: usize,
    pub max_transcript_bytes: usize,
    pub verification_timeout: Duration,
    pub max_verification_output_bytes: usize,
}

impl Default for EvidenceLimits {
    fn default() -> Self {
        Self {
            max_files: 20,
            max_patch_lines_per_file: 60,
            max_transcript_bytes: 8_000,
            verification_timeout: Duration::from_secs(120),
            max_verification_output_bytes: 4_000,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EvidenceError {
    #[error("passo {0} não encontrado")]
    StepNotFound(String),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Vcs(#[from] VcsError),
    #[error(transparent)]
    Verification(#[from] VerificationError),
    #[error("falha ao ler transcript: {0}")]
    Transcript(std::io::Error),
    #[error("tarefa de leitura de transcript foi cancelada: {0}")]
    Join(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptEvidence {
    pub path: Option<String>,
    pub tail: String,
    pub truncated: bool,
}

/// Resultado de um comando de verificação (`test`/`lint`/`build`). O runner
/// determinístico pertence à etapa 5.4; a forma já fica definida aqui para
/// não recriar o contrato quando ele existir.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOutcome {
    pub label: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub stdout_tail: String,
    pub stderr_tail: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidencePackage {
    pub run_id: String,
    pub step_id: String,
    pub step_index: u32,
    pub node_id: String,
    pub node_label: String,
    pub prompt_sent: String,
    pub step_status: String,
    pub duration_ms: u64,
    pub inferred_completion: bool,
    pub diff: DiffEvidence,
    /// Explica por que `diff` veio vazio quando não foi possível calculá-lo
    /// (snapshot ausente, workspace desconhecido). `None` quando o diff é
    /// real, mesmo que vazio (passo sem alterações observadas).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_note: Option<String>,
    pub transcript: TranscriptEvidence,
    /// Resultado dos comandos de verificação pedidos pelo chamador (etapa
    /// 5.4), na mesma ordem em que rodaram. Vazio quando o chamador não
    /// pediu nenhum, ou quando o `cwd` do nó é desconhecido; nunca inferido
    /// a partir de texto do transcript.
    pub verification: Vec<CommandOutcome>,
}

/// Monta o pacote de evidências de um passo já concluído. Resolve o
/// workspace a partir do `cwd` persistido no nó (não exige que o chamador
/// já o conheça) e nunca falha por falta de diff/transcript: degrada para
/// um pacote parcial com `diff_note` explicando a ausência, porque o
/// pacote também é usado para explicar por que um passo pausou.
/// `verification_commands` roda de fato (etapa 5.4) só quando o `cwd` do nó
/// é conhecido; uma lista vazia é o caso comum enquanto nada os configura.
pub async fn build_evidence_package(
    store: &Store,
    vcs: &VcsService,
    step_id: &str,
    limits: EvidenceLimits,
    verification_commands: &[VerificationCommand],
) -> Result<EvidencePackage, EvidenceError> {
    let step = store.get_step(step_id).await.map_err(|error| match error {
        StoreError::Database(sqlx::Error::RowNotFound) => {
            EvidenceError::StepNotFound(step_id.to_owned())
        }
        other => EvidenceError::Store(other),
    })?;
    let node_label = store
        .get_node_label(&step.node_id)
        .await?
        .unwrap_or_else(|| step.node_id.clone());
    let cwd = store.get_node_cwd(&step.node_id).await?;

    let (diff, diff_note) = match (&cwd, &step.snapshot_before, &step.snapshot_after) {
        (Some(cwd), Some(before), Some(after)) => {
            match vcs
                .diff_evidence(
                    Path::new(cwd),
                    before,
                    after,
                    limits.max_files,
                    limits.max_patch_lines_per_file,
                )
                .await
            {
                Ok(diff) => (diff, None),
                Err(error) => (
                    empty_diff(),
                    Some(format!("falha ao calcular diff: {error}")),
                ),
            }
        }
        (None, _, _) => (
            empty_diff(),
            Some("cwd do nó não encontrado; diff não pôde ser calculado".to_owned()),
        ),
        _ => (
            empty_diff(),
            Some(
                "snapshot ausente (antes e/ou depois); diff não pôde ser calculado para este passo"
                    .to_owned(),
            ),
        ),
    };

    let transcript_path = step.transcript_path.clone();
    let max_transcript_bytes = limits.max_transcript_bytes;
    let transcript = tokio::task::spawn_blocking(move || {
        read_transcript_tail(transcript_path, max_transcript_bytes)
    })
    .await
    .map_err(|error| EvidenceError::Join(error.to_string()))?
    .map_err(EvidenceError::Transcript)?;

    let verification = if verification_commands.is_empty() {
        Vec::new()
    } else if let Some(cwd) = &cwd {
        verification::run_verification_commands(
            Path::new(cwd),
            verification_commands,
            verification::VerificationLimits {
                timeout: limits.verification_timeout,
                max_output_bytes: limits.max_verification_output_bytes,
            },
        )
        .await?
    } else {
        Vec::new()
    };

    Ok(EvidencePackage {
        run_id: step.run_id,
        step_id: step.id,
        step_index: step.index,
        node_id: step.node_id,
        node_label,
        prompt_sent: step.prompt_sent,
        step_status: step.status,
        duration_ms: step.duration_ms,
        inferred_completion: step.inferred_completion,
        diff,
        diff_note,
        transcript,
        verification,
    })
}

fn empty_diff() -> DiffEvidence {
    DiffEvidence {
        files: Vec::new(),
        omitted_files: 0,
    }
}

/// Lê a cauda do transcript sem carregar o arquivo inteiro em memória: busca
/// a partir do fim e ajusta para o próximo limite de linha, para não abrir o
/// pacote com uma linha cortada ao meio. O conteúdo em disco já passou pela
/// redação incremental de segredos no momento da escrita
/// (`daemon::sessions::stream_output`); esta leitura não redige de novo.
pub(crate) fn read_transcript_tail(
    path: Option<String>,
    max_bytes: usize,
) -> Result<TranscriptEvidence, std::io::Error> {
    let Some(path) = path else {
        return Ok(TranscriptEvidence {
            path: None,
            tail: String::new(),
            truncated: false,
        });
    };
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(TranscriptEvidence {
                path: Some(path),
                tail: String::new(),
                truncated: false,
            });
        }
        Err(error) => return Err(error),
    };
    let file_len = file.metadata()?.len();
    let max_bytes_u64 = max_bytes as u64;
    let truncated = file_len > max_bytes_u64;
    let start = file_len.saturating_sub(max_bytes_u64);
    file.seek(SeekFrom::Start(start))?;
    let mut buffer = Vec::with_capacity((file_len - start) as usize);
    file.read_to_end(&mut buffer)?;
    let mut tail = String::from_utf8_lossy(&buffer).into_owned();
    if truncated && let Some(first_newline) = tail.find('\n') {
        tail = tail[first_newline + 1..].to_owned();
    }
    Ok(TranscriptEvidence {
        path: Some(path),
        tail,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::CanvasNodeLayout, orchestrator::RunBudget};
    use std::io::Write;

    async fn store() -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("test.db")).await.unwrap();
        (store, dir)
    }

    fn node(id: &str, cwd: &str) -> CanvasNodeLayout {
        CanvasNodeLayout {
            id: id.to_owned(),
            kind: "agent".into(),
            label: "Agente de evidência".into(),
            cwd: cwd.to_owned(),
            writable_globs: vec!["**/*".into()],
            provider_id: "shell".into(),
            content: String::new(),
            trigger: None,
            completion: None,
            collapsed: false,
            expanded_width: 520.0,
            expanded_height: 312.0,
            collapsed_position_x: None,
            collapsed_position_y: None,
            expansion_mode: None,
            jail_enabled: false,
            position_x: 0.0,
            position_y: 0.0,
            width: 520.0,
            height: 312.0,
        }
    }

    fn vcs() -> (VcsService, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        (VcsService::new(root.path().join("shadow")), root)
    }

    fn budget() -> RunBudget {
        RunBudget {
            max_steps: 10,
            max_wall_clock_ms: 60_000,
            max_corrections: 3,
        }
    }

    #[tokio::test]
    async fn assembles_diff_transcript_and_step_context() {
        let (store, _store_dir) = store().await;
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("a.txt"), "one\n").unwrap();

        store.create_flow("flow-1", "Fluxo").await.unwrap();
        let mut layout = store.load_canvas_layout("flow-1").await.unwrap().unwrap();
        layout
            .nodes
            .push(node("agent-1", workspace.path().to_str().unwrap()));
        store.save_canvas_layout(&layout).await.unwrap();

        let run = store.create_run("flow-1", budget()).await.unwrap();
        let transcript_dir = tempfile::tempdir().unwrap();
        let transcript_path = transcript_dir.path().join("terminal.log");
        std::fs::write(&transcript_path, "linha 1\nlinha 2\n").unwrap();
        let step = store
            .create_step(
                &run.id,
                "agent-1",
                1,
                "faça algo",
                Some(transcript_path.to_str().unwrap()),
            )
            .await
            .unwrap();

        let (vcs, _root) = vcs();
        let trailers = crate::vcs::StepTrailers {
            run_id: run.id.clone(),
            step_index: 1,
            node_id: "agent-1".into(),
            node_label: "Agente de evidência".into(),
            verdict: None,
        };
        let before = vcs
            .snapshot_before(workspace.path(), trailers.clone())
            .await
            .unwrap();
        store
            .set_step_snapshot_before(&step.id, &before.sha)
            .await
            .unwrap();
        std::fs::write(workspace.path().join("a.txt"), "one\ntwo\n").unwrap();
        let after = vcs
            .snapshot_after(workspace.path(), trailers)
            .await
            .unwrap();
        store
            .set_step_snapshot_after(&step.id, &after.sha)
            .await
            .unwrap();
        store
            .complete_step(&step.id, true, 55, false)
            .await
            .unwrap();

        let package =
            build_evidence_package(&store, &vcs, &step.id, EvidenceLimits::default(), &[])
                .await
                .unwrap();
        assert_eq!(package.run_id, run.id);
        assert_eq!(package.node_label, "Agente de evidência");
        assert_eq!(package.prompt_sent, "faça algo");
        assert_eq!(package.step_status, "passed");
        assert!(package.diff_note.is_none());
        assert_eq!(package.diff.files.len(), 1);
        assert!(package.diff.files[0].patch.contains("+two"));
        assert_eq!(package.transcript.tail, "linha 1\nlinha 2\n");
        assert!(!package.transcript.truncated);
        assert!(package.verification.is_empty());
    }

    #[tokio::test]
    async fn runs_verification_commands_in_the_node_workspace() {
        let (store, _store_dir) = store().await;
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("a.txt"), "one\n").unwrap();

        store.create_flow("flow-verify", "Fluxo").await.unwrap();
        let mut layout = store
            .load_canvas_layout("flow-verify")
            .await
            .unwrap()
            .unwrap();
        layout
            .nodes
            .push(node("agent-verify", workspace.path().to_str().unwrap()));
        store.save_canvas_layout(&layout).await.unwrap();
        let run = store.create_run("flow-verify", budget()).await.unwrap();
        let step = store
            .create_step(&run.id, "agent-verify", 1, "faça algo", None)
            .await
            .unwrap();
        store.complete_step(&step.id, true, 5, false).await.unwrap();

        let (vcs, _root) = vcs();
        let commands = [
            crate::verification::VerificationCommand {
                label: "lint".into(),
                command: "echo tudo-certo".into(),
            },
            crate::verification::VerificationCommand {
                label: "test".into(),
                command: "ls a.txt".into(),
            },
        ];
        let package =
            build_evidence_package(&store, &vcs, &step.id, EvidenceLimits::default(), &commands)
                .await
                .unwrap();
        assert_eq!(package.verification.len(), 2);
        assert_eq!(package.verification[0].exit_code, Some(0));
        assert!(package.verification[0].stdout_tail.contains("tudo-certo"));
        assert!(package.verification[1].stdout_tail.contains("a.txt"));
    }

    #[tokio::test]
    async fn missing_snapshots_degrade_to_a_noted_empty_diff() {
        let (store, _store_dir) = store().await;
        store.create_flow("flow-2", "Fluxo").await.unwrap();
        let mut layout = store.load_canvas_layout("flow-2").await.unwrap().unwrap();
        layout.nodes.push(node("agent-2", "/tmp"));
        store.save_canvas_layout(&layout).await.unwrap();
        let run = store.create_run("flow-2", budget()).await.unwrap();
        let step = store
            .create_step(&run.id, "agent-2", 1, "faça algo", None)
            .await
            .unwrap();
        store
            .complete_step(&step.id, false, 10, false)
            .await
            .unwrap();

        let (vcs, _root) = vcs();
        let package =
            build_evidence_package(&store, &vcs, &step.id, EvidenceLimits::default(), &[])
                .await
                .unwrap();
        assert!(package.diff.files.is_empty());
        assert!(package.diff_note.is_some());
        assert_eq!(package.transcript.path, None);
        assert_eq!(package.transcript.tail, "");
    }

    #[test]
    fn transcript_tail_keeps_only_full_lines_after_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.log");
        let mut file = File::create(&path).unwrap();
        for line in 0..500 {
            writeln!(file, "linha número {line} com algum conteúdo de recheio").unwrap();
        }
        drop(file);

        let evidence = read_transcript_tail(Some(path.to_str().unwrap().to_owned()), 500).unwrap();
        assert!(evidence.truncated);
        assert!(!evidence.tail.starts_with("línia"));
        for line in evidence.tail.lines() {
            assert!(line.is_empty() || line.starts_with("linha número"));
        }
    }

    #[test]
    fn missing_transcript_file_returns_empty_tail_without_error() {
        let evidence =
            read_transcript_tail(Some("/nonexistent/path/transcript.log".to_owned()), 1_000)
                .unwrap();
        assert_eq!(evidence.tail, "");
        assert!(!evidence.truncated);
    }
}
