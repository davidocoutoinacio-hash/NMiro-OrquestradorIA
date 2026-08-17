//! Repositório-sombra: snapshots Git isolados do repositório real do usuário.
//!
//! Cada workspace observado (o `cwd` de um agente) recebe um `GIT_DIR` bare
//! próprio, endereçado por uma identidade estável derivada do caminho
//! canônico do workspace. Nenhuma operação aqui toca `HEAD`, índice, stash,
//! branches ou refs do repositório do usuário: todo comando git recebe
//! `--git-dir`/`--work-tree` explícitos e nunca herda `GIT_DIR`/`GIT_WORK_TREE`
//! do ambiente.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex as StdMutex},
};

use serde::Serialize;
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

/// Namespace fixo usado para derivar UUIDv5 estáveis a partir do caminho
/// canônico do workspace. O valor em si é arbitrário; o que importa é que
/// nunca mude entre versões, sob pena de "perder" repositórios-sombra já
/// criados em disco.
const WORKSPACE_NAMESPACE: Uuid = Uuid::from_bytes(*b"orq-workspace-ns");

/// Caminhos sempre excluídos do snapshot, independentemente do `.gitignore`
/// do workspace observado. `.git` é o próprio controle de versão do usuário;
/// incluí-lo replicaria objetos/refs alheios dentro do repositório-sombra.
const INTERNAL_EXCLUDES: &[&str] = &[".git"];

#[derive(Debug, thiserror::Error)]
pub enum VcsError {
    #[error("workspace inválido para snapshot: {0}")]
    InvalidWorkspace(String),
    #[error("falha de E/S no repositório-sombra: {0}")]
    Io(#[from] std::io::Error),
    #[error("comando git falhou ({command}): {stderr}")]
    GitFailed { command: String, stderr: String },
    #[error("tarefa de snapshot foi cancelada: {0}")]
    Join(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotPhase {
    Before,
    After,
}

impl SnapshotPhase {
    fn label(self) -> &'static str {
        match self {
            SnapshotPhase::Before => "before",
            SnapshotPhase::After => "after",
        }
    }
}

/// Trailers estruturados persistidos no corpo do commit de snapshot. Formam
/// a base de correlação com `runs`/`steps` no SQLite (`runId + stepId +
/// nodeId`, aqui como `orq-run`/`orq-step`/`orq-node`).
#[derive(Debug, Clone)]
pub struct StepTrailers {
    pub run_id: String,
    pub step_index: u32,
    pub node_id: String,
    pub node_label: String,
    pub verdict: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotOutcome {
    pub sha: String,
    pub workspace_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffEntry {
    pub status: DiffStatus,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_path: Option<String>,
}

/// Diff de um arquivo, já truncado, pronto para entrar no pacote de
/// evidências da etapa 5.3. `patch` é o `git diff --unified=3` daquele
/// arquivo entre os dois SHAs; `added_lines`/`removed_lines` vêm de
/// `--numstat` e não são afetados pelo truncamento do patch em si.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEvidence {
    pub status: DiffStatus,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_path: Option<String>,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub patch: String,
    pub patch_truncated: bool,
}

/// Diff completo entre dois SHAs, já sujeito aos limites de truncamento do
/// chamador. `omitted_files` conta arquivos alterados além de `max_files`
/// cujo patch nunca chegou a ser buscado (evita N chamadas git para diffs
/// enormes).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffEvidence {
    pub files: Vec<FileEvidence>,
    pub omitted_files: usize,
}

/// Patch de um único arquivo para o diff viewer humano (6.3). Ao contrário
/// de `FileEvidence` (5.3), que trunca deliberadamente para caber no
/// contexto do supervisor, aqui o teto de linhas é apenas uma proteção
/// contra um patch patologicamente grande, não uma tentativa de resumir.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePatch {
    pub path: String,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub patch: String,
    pub truncated: bool,
}

/// Resultado de um revert de workspace (6.6). `safety_sha` é o snapshot do
/// estado imediatamente anterior ao revert — reverter para ele desfaz o
/// revert, então nenhum revert é uma via de mão única.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevertOutcome {
    pub safety_sha: String,
    pub reverted_to_sha: String,
}

/// Serviço de repositório-sombra. `root` é o diretório que guarda um
/// subdiretório bare por workspace (`root/<workspaceId>`). Chamadas para o
/// mesmo workspace são serializadas por um mutex assíncrono dedicado, para
/// que dois passos concorrentes no mesmo `cwd` nunca disputem o índice do
/// mesmo `GIT_DIR` sombra.
#[derive(Debug)]
pub struct VcsService {
    root: PathBuf,
    locks: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

impl VcsService {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            locks: StdMutex::new(HashMap::new()),
        }
    }

    pub async fn snapshot_before(
        &self,
        workspace: &Path,
        trailers: StepTrailers,
    ) -> Result<SnapshotOutcome, VcsError> {
        self.snapshot(workspace, SnapshotPhase::Before, trailers)
            .await
    }

    pub async fn snapshot_after(
        &self,
        workspace: &Path,
        trailers: StepTrailers,
    ) -> Result<SnapshotOutcome, VcsError> {
        self.snapshot(workspace, SnapshotPhase::After, trailers)
            .await
    }

    pub async fn snapshot(
        &self,
        workspace: &Path,
        phase: SnapshotPhase,
        trailers: StepTrailers,
    ) -> Result<SnapshotOutcome, VcsError> {
        let canonical = canonicalize_workspace(workspace)?;
        let workspace_id = workspace_identity(&canonical);
        let shadow_dir = self.root.join(&workspace_id);
        let lock = self.lock_for(&workspace_id);
        let _guard = lock.lock().await;

        let sha = tokio::task::spawn_blocking(move || -> Result<String, VcsError> {
            ensure_shadow_repo(&shadow_dir)?;
            git_add_all(&shadow_dir, &canonical)?;
            let message = build_commit_message(phase, &trailers);
            git_commit(&shadow_dir, &canonical, &message)?;
            git_rev_parse(&shadow_dir, &canonical, "HEAD")
        })
        .await
        .map_err(|error| VcsError::Join(error.to_string()))??;

        Ok(SnapshotOutcome { sha, workspace_id })
    }

    /// Diff estruturado entre dois SHAs do mesmo repositório-sombra. Base
    /// preparada para o montador de evidências da etapa 5.3; ainda não
    /// exposta a nenhuma UI.
    pub async fn diff(
        &self,
        workspace: &Path,
        from_sha: &str,
        to_sha: &str,
    ) -> Result<Vec<DiffEntry>, VcsError> {
        let canonical = canonicalize_workspace(workspace)?;
        let workspace_id = workspace_identity(&canonical);
        let shadow_dir = self.root.join(&workspace_id);
        let lock = self.lock_for(&workspace_id);
        let _guard = lock.lock().await;

        let from_sha = from_sha.to_owned();
        let to_sha = to_sha.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Vec<DiffEntry>, VcsError> {
            let output = run_git(
                &shadow_dir,
                &canonical,
                &["diff", "--name-status", &from_sha, &to_sha],
            )?;
            Ok(parse_name_status(&output))
        })
        .await
        .map_err(|error| VcsError::Join(error.to_string()))?
    }

    /// Diff truncado por arquivo entre dois SHAs, para o pacote de
    /// evidências da etapa 5.3. Busca o patch individual apenas dos
    /// primeiros `max_files` arquivos (ordem de `--name-status`); os demais
    /// só entram na contagem de `omitted_files`. Cada patch é truncado em
    /// `max_patch_lines_per_file` linhas.
    pub async fn diff_evidence(
        &self,
        workspace: &Path,
        from_sha: &str,
        to_sha: &str,
        max_files: usize,
        max_patch_lines_per_file: usize,
    ) -> Result<DiffEvidence, VcsError> {
        let canonical = canonicalize_workspace(workspace)?;
        let workspace_id = workspace_identity(&canonical);
        let shadow_dir = self.root.join(&workspace_id);
        let lock = self.lock_for(&workspace_id);
        let _guard = lock.lock().await;

        let from_sha = from_sha.to_owned();
        let to_sha = to_sha.to_owned();
        tokio::task::spawn_blocking(move || -> Result<DiffEvidence, VcsError> {
            let name_status = run_git(
                &shadow_dir,
                &canonical,
                &["diff", "--name-status", &from_sha, &to_sha],
            )?;
            let entries = parse_name_status(&name_status);
            let numstat_output = run_git(
                &shadow_dir,
                &canonical,
                &["diff", "--numstat", &from_sha, &to_sha],
            )?;
            let stats = parse_numstat(&numstat_output);

            let omitted_files = entries.len().saturating_sub(max_files);
            let mut files = Vec::with_capacity(entries.len().min(max_files));
            for entry in entries.into_iter().take(max_files) {
                let (added_lines, removed_lines) = stats
                    .get(&entry.path)
                    .or_else(|| entry.previous_path.as_ref().and_then(|p| stats.get(p)))
                    .copied()
                    .unwrap_or((0, 0));
                let raw_patch = run_git(
                    &shadow_dir,
                    &canonical,
                    &["diff", "--unified=3", &from_sha, &to_sha, "--", &entry.path],
                )?;
                let (patch, patch_truncated) = truncate_patch(&raw_patch, max_patch_lines_per_file);
                files.push(FileEvidence {
                    status: entry.status,
                    path: entry.path,
                    previous_path: entry.previous_path,
                    added_lines,
                    removed_lines,
                    patch,
                    patch_truncated,
                });
            }
            Ok(DiffEvidence {
                files,
                omitted_files,
            })
        })
        .await
        .map_err(|error| VcsError::Join(error.to_string()))?
    }

    /// Patch de um único arquivo entre dois SHAs, para o diff viewer humano
    /// (6.3). `max_lines` é um teto de segurança, não um resumo — passar um
    /// valor bem maior que `diff_evidence` é o ponto: quem olha a tela quer
    /// ver o arquivo inteiro, não uma amostra para um supervisor headless.
    pub async fn file_patch(
        &self,
        workspace: &Path,
        from_sha: &str,
        to_sha: &str,
        path: &str,
        max_lines: usize,
    ) -> Result<FilePatch, VcsError> {
        let canonical = canonicalize_workspace(workspace)?;
        let workspace_id = workspace_identity(&canonical);
        let shadow_dir = self.root.join(&workspace_id);
        let lock = self.lock_for(&workspace_id);
        let _guard = lock.lock().await;

        let from_sha = from_sha.to_owned();
        let to_sha = to_sha.to_owned();
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || -> Result<FilePatch, VcsError> {
            let numstat_output = run_git(
                &shadow_dir,
                &canonical,
                &["diff", "--numstat", &from_sha, &to_sha, "--", &path],
            )?;
            let (added_lines, removed_lines) = parse_numstat(&numstat_output)
                .get(&path)
                .copied()
                .unwrap_or((0, 0));
            let raw_patch = run_git(
                &shadow_dir,
                &canonical,
                &["diff", "--unified=3", &from_sha, &to_sha, "--", &path],
            )?;
            let (patch, truncated) = truncate_patch(&raw_patch, max_lines);
            Ok(FilePatch {
                path,
                added_lines,
                removed_lines,
                patch,
                truncated,
            })
        })
        .await
        .map_err(|error| VcsError::Join(error.to_string()))?
    }

    /// Reverte o work-tree observado para o estado exato de um snapshot-
    /// sombra (6.6). Sempre cria primeiro um snapshot de segurança do
    /// estado atual (`--allow-empty`, mesmo padrão dos snapshots de passo)
    /// — reverter para `safety_sha` desfaz este revert, então nenhum
    /// revert é uma via de mão única. Depois, `reset --hard` no
    /// repositório-sombra faz o work-tree bater exatamente com o SHA alvo,
    /// inclusive removendo arquivos criados desde então — o que um
    /// `checkout -- .` sozinho não faria. `.git` do workspace nunca é
    /// tocado: não é rastreado pelo repositório-sombra (`INTERNAL_
    /// EXCLUDES`), então `reset --hard` não tem nada ali para gerenciar; o
    /// HEAD/índice resetados são os do repositório-sombra (`--git-dir`),
    /// nunca os do repositório real do usuário.
    pub async fn revert_to_snapshot(
        &self,
        workspace: &Path,
        target_sha: &str,
    ) -> Result<RevertOutcome, VcsError> {
        let canonical = canonicalize_workspace(workspace)?;
        let workspace_id = workspace_identity(&canonical);
        let shadow_dir = self.root.join(&workspace_id);
        let lock = self.lock_for(&workspace_id);
        let _guard = lock.lock().await;

        let target_sha = target_sha.to_owned();
        tokio::task::spawn_blocking(move || -> Result<RevertOutcome, VcsError> {
            git_add_all(&shadow_dir, &canonical)?;
            git_commit(
                &shadow_dir,
                &canonical,
                &build_revert_safety_message(&target_sha),
            )?;
            let safety_sha = git_rev_parse(&shadow_dir, &canonical, "HEAD")?;
            run_git(&shadow_dir, &canonical, &["reset", "--hard", &target_sha])?;
            Ok(RevertOutcome {
                safety_sha,
                reverted_to_sha: target_sha,
            })
        })
        .await
        .map_err(|error| VcsError::Join(error.to_string()))?
    }

    fn lock_for(&self, workspace_id: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        locks
            .entry(workspace_id.to_owned())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }
}

fn canonicalize_workspace(workspace: &Path) -> Result<PathBuf, VcsError> {
    let canonical = fs::canonicalize(workspace).map_err(VcsError::Io)?;
    if !canonical.is_dir() {
        return Err(VcsError::InvalidWorkspace(format!(
            "{} não é um diretório",
            canonical.display()
        )));
    }
    Ok(canonical)
}

fn workspace_identity(canonical: &Path) -> String {
    let name = canonical.to_string_lossy();
    Uuid::new_v5(&WORKSPACE_NAMESPACE, name.as_bytes())
        .simple()
        .to_string()
}

fn ensure_shadow_repo(shadow_dir: &Path) -> Result<(), VcsError> {
    if shadow_dir.join("HEAD").is_file() {
        return Ok(());
    }
    fs::create_dir_all(shadow_dir)?;
    let output = Command::new("git")
        .args(["init", "--bare", "-b", "main"])
        .arg(shadow_dir)
        .output()
        .map_err(VcsError::Io)?;
    if !output.status.success() {
        return Err(VcsError::GitFailed {
            command: format!("git init --bare -b main {}", shadow_dir.display()),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(())
}

fn git_add_all(shadow_dir: &Path, workspace: &Path) -> Result<(), VcsError> {
    let mut args = vec!["add", "-A", "--", "."];
    let excludes: Vec<String> = INTERNAL_EXCLUDES
        .iter()
        .map(|pattern| format!(":(exclude){pattern}"))
        .collect();
    args.extend(excludes.iter().map(String::as_str));
    run_git(shadow_dir, workspace, &args)?;
    Ok(())
}

fn git_commit(shadow_dir: &Path, workspace: &Path, message: &str) -> Result<(), VcsError> {
    run_git(
        shadow_dir,
        workspace,
        &[
            "-c",
            "user.name=Orq",
            "-c",
            "user.email=orq@local",
            "commit",
            "--allow-empty",
            "-m",
            message,
        ],
    )?;
    Ok(())
}

fn git_rev_parse(shadow_dir: &Path, workspace: &Path, rev: &str) -> Result<String, VcsError> {
    run_git(shadow_dir, workspace, &["rev-parse", rev])
}

fn run_git(git_dir: &Path, work_tree: &Path, args: &[&str]) -> Result<String, VcsError> {
    let mut command = Command::new("git");
    command
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .arg("--git-dir")
        .arg(git_dir)
        .arg("--work-tree")
        .arg(work_tree)
        .args(args)
        .current_dir(work_tree);
    let output = command.output().map_err(VcsError::Io)?;
    if !output.status.success() {
        return Err(VcsError::GitFailed {
            command: format!(
                "git --git-dir {} --work-tree {} {}",
                git_dir.display(),
                work_tree.display(),
                args.join(" ")
            ),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn build_commit_message(phase: SnapshotPhase, trailers: &StepTrailers) -> String {
    let mut message = format!(
        "orq snapshot: {} step {} ({})\n\n",
        phase.label(),
        trailers.step_index,
        trailers.node_id
    );
    message.push_str(&format!("orq-run: {}\n", trailers.run_id));
    message.push_str(&format!("orq-step: {}\n", trailers.step_index));
    message.push_str(&format!(
        "orq-node: {} ({})\n",
        trailers.node_id, trailers.node_label
    ));
    if let Some(verdict) = &trailers.verdict {
        message.push_str(&format!("orq-verdict: {verdict}\n"));
    }
    message
}

/// Trailer `orq-revert-of` correlaciona o snapshot de segurança ao SHA que
/// estava prestes a sobrescrever o work-tree — a base para desfazer um
/// revert revertendo de novo para este SHA de segurança.
fn build_revert_safety_message(target_sha: &str) -> String {
    format!("orq snapshot: safety before revert\n\norq-revert-of: {target_sha}\n")
}

fn parse_name_status(output: &str) -> Vec<DiffEntry> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.split('\t');
            let code = fields.next().unwrap_or_default();
            let first_path = fields.next().unwrap_or_default().to_owned();
            let second_path = fields.next().map(str::to_owned);
            match code.chars().next().unwrap_or('?') {
                'A' => DiffEntry {
                    status: DiffStatus::Added,
                    path: first_path,
                    previous_path: None,
                },
                'M' => DiffEntry {
                    status: DiffStatus::Modified,
                    path: first_path,
                    previous_path: None,
                },
                'D' => DiffEntry {
                    status: DiffStatus::Deleted,
                    path: first_path,
                    previous_path: None,
                },
                'R' | 'C' => DiffEntry {
                    status: DiffStatus::Renamed,
                    path: second_path.clone().unwrap_or_else(|| first_path.clone()),
                    previous_path: Some(first_path),
                },
                _ => DiffEntry {
                    status: DiffStatus::Other,
                    path: first_path,
                    previous_path: None,
                },
            }
        })
        .collect()
}

/// Melhor esforço: mapeia caminho -> (linhas adicionadas, removidas) a
/// partir de `git diff --numstat`. Renomeações aparecem no formato
/// `old => new` (às vezes abreviado com chaves); extrai o caminho final
/// para casar com `DiffEntry::path`. Arquivos binários reportam `-` em
/// ambas as colunas e ficam com `(0, 0)`.
fn parse_numstat(output: &str) -> HashMap<String, (usize, usize)> {
    let mut stats = HashMap::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split('\t');
        let added = fields.next().unwrap_or_default().parse().unwrap_or(0);
        let removed = fields.next().unwrap_or_default().parse().unwrap_or(0);
        let raw_path = fields.next().unwrap_or_default();
        let path = raw_path
            .rsplit("=> ")
            .next()
            .unwrap_or(raw_path)
            .trim_end_matches('}')
            .trim()
            .to_owned();
        stats.insert(path, (added, removed));
    }
    stats
}

/// Trunca um patch unificado em, no máximo, `max_lines` linhas, anexando um
/// marcador explícito quando corta conteúdo. O pacote de evidências nunca
/// deve estourar a janela de contexto do supervisor silenciosamente.
fn truncate_patch(patch: &str, max_lines: usize) -> (String, bool) {
    let mut lines = patch.lines();
    let head: Vec<&str> = lines.by_ref().take(max_lines).collect();
    let truncated = lines.next().is_some();
    let mut result = head.join("\n");
    if truncated {
        if !result.is_empty() {
            result.push('\n');
        }
        result.push_str(&format!("… diff truncado após {max_lines} linhas …"));
    }
    (result, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::SystemTime};

    fn trailers(step_index: u32, node_id: &str) -> StepTrailers {
        StepTrailers {
            run_id: "run-1".to_owned(),
            step_index,
            node_id: node_id.to_owned(),
            node_label: "Agente de teste".to_owned(),
            verdict: None,
        }
    }

    fn service() -> (VcsService, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        (VcsService::new(root.path().join("shadow")), root)
    }

    #[tokio::test]
    async fn keeps_the_users_repository_untouched() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("tracked.txt"), "original\n").unwrap();
        let run = |args: &[&str]| {
            Command::new("git")
                .current_dir(workspace.path())
                .args(args)
                .output()
                .unwrap()
        };
        assert!(run(&["init", "-b", "main"]).status.success());
        assert!(run(&["add", "-A"]).status.success());
        assert!(
            run(&[
                "-c",
                "user.name=User",
                "-c",
                "user.email=user@local",
                "commit",
                "-m",
                "initial",
            ])
            .status
            .success()
        );
        let head_before = String::from_utf8(run(&["rev-parse", "HEAD"]).stdout).unwrap();
        let index_before = fs::metadata(workspace.path().join(".git/index"))
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);

        let (service, _root) = service();
        fs::write(workspace.path().join("untracked.txt"), "new\n").unwrap();
        service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .expect("snapshot should succeed");

        let head_after = String::from_utf8(run(&["rev-parse", "HEAD"]).stdout).unwrap();
        let index_after = fs::metadata(workspace.path().join(".git/index"))
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        assert_eq!(head_before, head_after);
        assert_eq!(index_before, index_after);
    }

    #[tokio::test]
    async fn works_without_a_user_repository() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("file.txt"), "content\n").unwrap();
        assert!(!workspace.path().join(".git").exists());

        let (service, _root) = service();
        let outcome = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .expect("snapshot should succeed without a user git repo");
        assert!(!outcome.sha.is_empty());
        assert!(!workspace.path().join(".git").exists());
    }

    #[tokio::test]
    async fn includes_new_modified_and_removed_files_across_snapshots() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("kept.txt"), "kept\n").unwrap();
        fs::write(workspace.path().join("removed.txt"), "gone soon\n").unwrap();

        let (service, _root) = service();
        let before = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        fs::write(workspace.path().join("kept.txt"), "kept, modified\n").unwrap();
        fs::write(workspace.path().join("new.txt"), "brand new\n").unwrap();
        fs::remove_file(workspace.path().join("removed.txt")).unwrap();

        let after = service
            .snapshot_after(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        assert_ne!(before.sha, after.sha);
        let diff = service
            .diff(workspace.path(), &before.sha, &after.sha)
            .await
            .unwrap();
        let find = |path: &str| diff.iter().find(|entry| entry.path == path);
        assert_eq!(find("new.txt").map(|e| e.status), Some(DiffStatus::Added));
        assert_eq!(
            find("kept.txt").map(|e| e.status),
            Some(DiffStatus::Modified)
        );
        assert_eq!(
            find("removed.txt").map(|e| e.status),
            Some(DiffStatus::Deleted)
        );
    }

    #[tokio::test]
    async fn diff_evidence_includes_patch_text_and_line_counts() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("kept.txt"), "line one\n").unwrap();
        let (service, _root) = service();
        let before = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        fs::write(workspace.path().join("kept.txt"), "line one\nline two\n").unwrap();
        let after = service
            .snapshot_after(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        let evidence = service
            .diff_evidence(workspace.path(), &before.sha, &after.sha, 20, 60)
            .await
            .unwrap();
        assert_eq!(evidence.omitted_files, 0);
        assert_eq!(evidence.files.len(), 1);
        let file = &evidence.files[0];
        assert_eq!(file.path, "kept.txt");
        assert_eq!(file.status, DiffStatus::Modified);
        assert_eq!(file.added_lines, 1);
        assert_eq!(file.removed_lines, 0);
        assert!(!file.patch_truncated);
        assert!(file.patch.contains("+line two"));
    }

    #[tokio::test]
    async fn diff_evidence_omits_files_beyond_the_limit() {
        let workspace = tempfile::tempdir().unwrap();
        let (service, _root) = service();
        let before = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        for index in 0..5 {
            fs::write(
                workspace.path().join(format!("file-{index}.txt")),
                format!("content {index}\n"),
            )
            .unwrap();
        }
        let after = service
            .snapshot_after(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        let evidence = service
            .diff_evidence(workspace.path(), &before.sha, &after.sha, 2, 60)
            .await
            .unwrap();
        assert_eq!(evidence.files.len(), 2);
        assert_eq!(evidence.omitted_files, 3);
    }

    #[tokio::test]
    async fn diff_evidence_truncates_a_large_file_patch() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("big.txt"), "seed\n").unwrap();
        let (service, _root) = service();
        let before = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        let big_content: String = (0..200).map(|line| format!("line {line}\n")).collect();
        fs::write(workspace.path().join("big.txt"), big_content).unwrap();
        let after = service
            .snapshot_after(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        let evidence = service
            .diff_evidence(workspace.path(), &before.sha, &after.sha, 20, 10)
            .await
            .unwrap();
        let file = &evidence.files[0];
        assert!(file.patch_truncated);
        assert_eq!(file.patch.lines().count(), 11);
        assert!(file.patch.ends_with("diff truncado após 10 linhas …"));
        assert_eq!(file.added_lines, 200);
    }

    #[tokio::test]
    async fn file_patch_returns_the_full_untruncated_patch_for_one_file() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("a.txt"), "one\n").unwrap();
        fs::write(workspace.path().join("b.txt"), "untouched\n").unwrap();
        let (service, _root) = service();
        let before = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        fs::write(workspace.path().join("a.txt"), "one\ntwo\n").unwrap();
        let after = service
            .snapshot_after(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        let patch = service
            .file_patch(workspace.path(), &before.sha, &after.sha, "a.txt", 10_000)
            .await
            .unwrap();
        assert_eq!(patch.path, "a.txt");
        assert!(!patch.truncated);
        assert_eq!(patch.added_lines, 1);
        assert_eq!(patch.removed_lines, 0);
        assert!(patch.patch.contains("+two"));
        assert!(!patch.patch.contains("untouched"));
    }

    #[tokio::test]
    async fn file_patch_respects_the_line_cap() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("big.txt"), "line\n".repeat(50)).unwrap();
        let (service, _root) = service();
        let before = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        fs::write(
            workspace.path().join("big.txt"),
            (0..250).map(|n| format!("line {n}\n")).collect::<String>(),
        )
        .unwrap();
        let after = service
            .snapshot_after(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        let patch = service
            .file_patch(workspace.path(), &before.sha, &after.sha, "big.txt", 10)
            .await
            .unwrap();
        assert!(patch.truncated);
        assert_eq!(patch.patch.lines().count(), 11);
        assert!(patch.patch.ends_with("… diff truncado após 10 linhas …"));
    }

    #[tokio::test]
    async fn revert_restores_file_contents_and_removes_files_added_since() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("kept.txt"), "original\n").unwrap();
        let (service, _root) = service();
        let target = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        // Muda o arquivo existente e cria um novo depois do snapshot alvo.
        fs::write(workspace.path().join("kept.txt"), "changed\n").unwrap();
        fs::write(workspace.path().join("new.txt"), "should vanish\n").unwrap();

        let outcome = service
            .revert_to_snapshot(workspace.path(), &target.sha)
            .await
            .unwrap();
        assert_eq!(outcome.reverted_to_sha, target.sha);
        assert_ne!(outcome.safety_sha, target.sha);

        assert_eq!(
            fs::read_to_string(workspace.path().join("kept.txt")).unwrap(),
            "original\n"
        );
        assert!(
            !workspace.path().join("new.txt").exists(),
            "reset --hard deve remover arquivos criados depois do snapshot alvo, não só restaurar os rastreados"
        );
    }

    #[tokio::test]
    async fn revert_never_touches_the_workspace_git_directory() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("a.txt"), "one\n").unwrap();
        let (service, _root) = service();
        let target = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        // Simula o repositório .git real do usuário dentro do workspace: um
        // revert nunca pode mexer nisso, mesmo indiretamente via reset --hard.
        let dot_git = workspace.path().join(".git");
        fs::create_dir_all(&dot_git).unwrap();
        fs::write(dot_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(workspace.path().join("a.txt"), "two\n").unwrap();

        service
            .revert_to_snapshot(workspace.path(), &target.sha)
            .await
            .unwrap();

        assert_eq!(
            fs::read_to_string(dot_git.join("HEAD")).unwrap(),
            "ref: refs/heads/main\n",
            ".git do workspace do usuário nunca deve ser alterado por um revert"
        );
    }

    #[tokio::test]
    async fn reverting_to_the_safety_snapshot_undoes_the_revert() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("a.txt"), "original\n").unwrap();
        let (service, _root) = service();
        let target = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .unwrap();

        fs::write(workspace.path().join("a.txt"), "state before revert\n").unwrap();
        let outcome = service
            .revert_to_snapshot(workspace.path(), &target.sha)
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(workspace.path().join("a.txt")).unwrap(),
            "original\n"
        );

        // Nenhum revert é uma via de mão única: reverter para o SHA de
        // segurança restaura exatamente o que havia antes do primeiro revert.
        service
            .revert_to_snapshot(workspace.path(), &outcome.safety_sha)
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(workspace.path().join("a.txt")).unwrap(),
            "state before revert\n"
        );
    }

    #[tokio::test]
    async fn handles_paths_and_names_with_spaces() {
        let workspace = tempfile::tempdir().unwrap();
        let dir_with_spaces = workspace.path().join("dir with spaces");
        fs::create_dir_all(&dir_with_spaces).unwrap();
        fs::write(dir_with_spaces.join("file with spaces.txt"), "conteúdo\n").unwrap();

        let (service, _root) = service();
        let outcome = service
            .snapshot_before(workspace.path(), trailers(1, "node-1"))
            .await
            .expect("snapshot should handle spaces in paths");
        assert!(!outcome.sha.is_empty());
    }

    #[tokio::test]
    async fn serializes_concurrent_snapshots_of_the_same_workspace() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("shared.txt"), "start\n").unwrap();
        let (service, _root) = service();
        let service = Arc::new(service);

        let mut handles = Vec::new();
        for index in 0..8u32 {
            let service = service.clone();
            let workspace_path = workspace.path().to_path_buf();
            handles.push(tokio::spawn(async move {
                service
                    .snapshot(
                        &workspace_path,
                        SnapshotPhase::Before,
                        trailers(index, "node-1"),
                    )
                    .await
            }));
        }
        let mut shas = Vec::new();
        for handle in handles {
            let outcome = handle.await.unwrap().expect("concurrent snapshot failed");
            shas.push(outcome.sha);
        }
        shas.sort();
        shas.dedup();
        assert_eq!(
            shas.len(),
            8,
            "each snapshot should produce a distinct commit"
        );
    }

    #[tokio::test]
    async fn snapshot_failure_reports_a_descriptive_error() {
        let (service, _root) = service();
        let missing = std::env::temp_dir().join("orq-missing-workspace-does-not-exist");
        let error = service
            .snapshot_before(&missing, trailers(1, "node-1"))
            .await
            .expect_err("snapshot over a missing workspace must fail");
        match error {
            VcsError::Io(_) => {}
            other => panic!("unexpected error variant: {other:?}"),
        }
    }

    #[tokio::test]
    async fn commit_trailers_carry_run_step_node_and_optional_verdict() {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join("file.txt"), "content\n").unwrap();
        let (service, _root) = service();
        let mut with_verdict = trailers(3, "node-9");
        with_verdict.verdict = Some("approved".to_owned());
        let outcome = service
            .snapshot_before(workspace.path(), with_verdict)
            .await
            .unwrap();

        let shadow_dir = service.root.join(&outcome.workspace_id);
        let message =
            run_git(&shadow_dir, workspace.path(), &["log", "-1", "--format=%B"]).unwrap();
        assert!(message.contains("orq-run: run-1"));
        assert!(message.contains("orq-step: 3"));
        assert!(message.contains("orq-node: node-9 (Agente de teste)"));
        assert!(message.contains("orq-verdict: approved"));
    }
}
