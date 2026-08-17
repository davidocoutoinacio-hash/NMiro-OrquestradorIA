//! Operações git de verdade (10.x), sobre o repositório real do usuário —
//! nada a ver com `vcs::VcsService` (repositório-sombra isolado, próprio
//! `GIT_DIR`, nunca toca `.git` real). Aqui é o oposto: sempre `git` binário
//! instalado, sempre dentro do `.git` real da pasta vinculada, exatamente
//! como um agente rodando `git commit` no terminal já faria — só que
//! disparado pela UI em vez de digitado.
//!
//! Cada operação é sua própria chamada a `git`, capturando stdout/stderr/
//! exit code. Sem timeout manual pra a maioria (operações locais, rápidas);
//! `push`/`fetch` (rede) usam `-c http.lowSpeedLimit`/`-c http.lowSpeedTime`
//! — configuração nativa do próprio git pra abandonar uma transferência
//! travada, mais simples e mais correto que reimplementar timeout+kill.

use std::{
    path::Path,
    process::{Command, Output},
};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStatus {
    pub path: String,
    pub index_status: String,
    pub worktree_status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitEntry {
    pub sha: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchInfo {
    pub name: String,
    pub is_current: bool,
}

const RECORD_SEP: &str = "\x1e";
const FIELD_SEP: &str = "\x1f";

fn run(repo: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .map_err(|error| format!("falha ao executar git {}: {error}", args.join(" ")))
}

/// Roda `args` e devolve stdout como texto se o exit code for 0; senão,
/// devolve stderr (ou stdout, se stderr estiver vazio) como erro — git
/// normalmente explica o problema em stderr, e essa mensagem é o que a UI
/// mostra direto, sem reformular.
fn run_text(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = run(repo, args)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(if stderr.trim().is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr.trim().to_owned()
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn init_repo(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| error.to_string())?;
    run_text(path, &["init"]).map(|_| ())
}

pub fn status(repo: &Path) -> Result<Vec<FileStatus>, String> {
    let raw = run_text(repo, &["status", "--porcelain=v1"])?;
    Ok(raw
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut chars = line.chars();
            let index_status = chars.next().unwrap_or(' ').to_string();
            let worktree_status = chars.next().unwrap_or(' ').to_string();
            // formato: "XY PATH" — os dois primeiros chars são status, um
            // espaço, depois o caminho (que pode conter "-> " em renomeios,
            // preservado como está pra UI mostrar o rename inteiro).
            let path = line.get(3..).unwrap_or("").to_owned();
            FileStatus { path, index_status, worktree_status }
        })
        .collect())
}

pub fn diff(repo: &Path, staged: bool) -> Result<String, String> {
    let mut args = vec!["diff"];
    if staged {
        args.push("--cached");
    }
    run_text(repo, &args)
}

pub fn log(repo: &Path, limit: u32) -> Result<Vec<CommitEntry>, String> {
    let format = format!("--pretty=format:%H{FIELD_SEP}%an{FIELD_SEP}%ad{FIELD_SEP}%s{RECORD_SEP}");
    let limit_arg = format!("-{limit}");
    let raw = run_text(repo, &["log", "--date=iso-strict", &limit_arg, &format])?;
    Ok(raw
        .split(RECORD_SEP)
        .map(str::trim)
        .filter(|record| !record.is_empty())
        .filter_map(|record| {
            let mut fields = record.splitn(4, FIELD_SEP);
            Some(CommitEntry {
                sha: fields.next()?.to_owned(),
                author: fields.next()?.to_owned(),
                date: fields.next()?.to_owned(),
                subject: fields.next().unwrap_or("").to_owned(),
            })
        })
        .collect())
}

pub fn show(repo: &Path, sha: &str) -> Result<String, String> {
    run_text(repo, &["show", sha])
}

pub fn branches(repo: &Path) -> Result<Vec<BranchInfo>, String> {
    let raw = run_text(repo, &["branch", "--list"])?;
    Ok(raw
        .lines()
        .filter_map(|line| {
            let is_current = line.starts_with('*');
            let name = line.trim_start_matches('*').trim();
            if name.is_empty() || name.starts_with('(') {
                return None;
            }
            Some(BranchInfo { name: name.to_owned(), is_current })
        })
        .collect())
}

pub fn current_branch(repo: &Path) -> Result<String, String> {
    Ok(run_text(repo, &["rev-parse", "--abbrev-ref", "HEAD"])?
        .trim()
        .to_owned())
}

pub fn create_branch(repo: &Path, name: &str) -> Result<(), String> {
    run_text(repo, &["branch", name]).map(|_| ())
}

pub fn checkout_branch(repo: &Path, name: &str) -> Result<(), String> {
    run_text(repo, &["checkout", name]).map(|_| ())
}

pub fn stage_all(repo: &Path) -> Result<(), String> {
    run_text(repo, &["add", "-A"]).map(|_| ())
}

pub fn stage_paths(repo: &Path, paths: &[String]) -> Result<(), String> {
    let mut args = vec!["add", "--"];
    let path_refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    args.extend(path_refs);
    run_text(repo, &args).map(|_| ())
}

pub fn commit(repo: &Path, message: &str) -> Result<String, String> {
    run_text(repo, &["commit", "-m", message])?;
    current_sha(repo)
}

fn current_sha(repo: &Path) -> Result<String, String> {
    Ok(run_text(repo, &["rev-parse", "HEAD"])?.trim().to_owned())
}

pub fn add_remote(repo: &Path, name: &str, url: &str) -> Result<(), String> {
    // `remote add` falha se o nome já existir — `set-url` é idempotente,
    // então tenta atualizar primeiro; se o remoto não existir ainda,
    // `set-url` retorna erro e cai para `remote add`.
    if run(repo, &["remote", "set-url", name, url])?.status.success() {
        return Ok(());
    }
    run_text(repo, &["remote", "add", name, url]).map(|_| ())
}

/// `token`, quando presente, é injetado só nesta chamada via
/// `http.extraHeader` (nunca gravado em `.git/config`, nunca aparece em
/// `git remote -v`) — ver `docs/SECURITY.md` pela janela de exposição real
/// (visível a inspeção de processo do mesmo usuário enquanto este comando
/// roda, igual variáveis de ambiente de segredo já documentadas ali).
pub fn push(repo: &Path, remote: &str, branch: &str, token: Option<&str>) -> Result<(), String> {
    let mut args: Vec<String> = vec![
        "-c".into(),
        "http.lowSpeedLimit=1000".into(),
        "-c".into(),
        "http.lowSpeedTime=15".into(),
    ];
    if let Some(token) = token {
        args.push("-c".into());
        args.push(format!("http.extraHeader=Authorization: Bearer {token}"));
    }
    args.push("push".into());
    args.push(remote.into());
    args.push(branch.into());
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_text(repo, &arg_refs).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command as StdCommand;

    fn init_test_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        StdCommand::new("git").arg("init").current_dir(dir.path()).output().unwrap();
        StdCommand::new("git").args(["config", "user.email", "test@example.com"]).current_dir(dir.path()).output().unwrap();
        StdCommand::new("git").args(["config", "user.name", "Test"]).current_dir(dir.path()).output().unwrap();
        dir
    }

    #[test]
    fn status_reports_an_untracked_file() {
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let entries = status(dir.path()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "a.txt");
        assert_eq!(entries[0].worktree_status, "?");
    }

    #[test]
    fn stage_and_commit_produce_a_sha_and_clear_status() {
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        stage_all(dir.path()).unwrap();
        let sha = commit(dir.path(), "first commit").unwrap();
        assert_eq!(sha.len(), 40);
        assert!(status(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn log_returns_committed_entries_with_the_right_subject() {
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        stage_all(dir.path()).unwrap();
        commit(dir.path(), "add a.txt").unwrap();
        let entries = log(dir.path(), 10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].subject, "add a.txt");
        assert_eq!(entries[0].author, "Test");
    }

    #[test]
    fn show_returns_a_diff_containing_the_added_line() {
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello\n").unwrap();
        stage_all(dir.path()).unwrap();
        let sha = commit(dir.path(), "add a.txt").unwrap();
        let patch = show(dir.path(), &sha).unwrap();
        assert!(patch.contains("+hello"));
    }

    #[test]
    fn branches_lists_the_default_branch_as_current() {
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        stage_all(dir.path()).unwrap();
        commit(dir.path(), "init").unwrap();
        let current = current_branch(dir.path()).unwrap();
        let list = branches(dir.path()).unwrap();
        assert!(list.iter().any(|branch| branch.name == current && branch.is_current));
    }

    #[test]
    fn create_and_checkout_branch_switches_the_current_branch() {
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        stage_all(dir.path()).unwrap();
        commit(dir.path(), "init").unwrap();
        create_branch(dir.path(), "feature-x").unwrap();
        checkout_branch(dir.path(), "feature-x").unwrap();
        assert_eq!(current_branch(dir.path()).unwrap(), "feature-x");
    }

    #[test]
    fn push_with_a_local_bare_remote_does_not_leak_the_token_into_remote_config() {
        let remote_dir = tempfile::tempdir().unwrap();
        StdCommand::new("git").args(["init", "--bare"]).current_dir(remote_dir.path()).output().unwrap();
        let dir = init_test_repo();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        stage_all(dir.path()).unwrap();
        commit(dir.path(), "init").unwrap();
        let remote_url = remote_dir.path().to_string_lossy().into_owned();
        add_remote(dir.path(), "origin", &remote_url).unwrap();
        let current = current_branch(dir.path()).unwrap();
        push(dir.path(), "origin", &current, Some("fake-token-should-not-be-persisted")).unwrap();
        let config = std::fs::read_to_string(dir.path().join(".git/config")).unwrap();
        assert!(!config.contains("fake-token-should-not-be-persisted"));
        let remote_v = run_text(dir.path(), &["remote", "-v"]).unwrap();
        assert!(!remote_v.contains("fake-token-should-not-be-persisted"));
    }

    #[test]
    fn add_remote_is_idempotent_when_called_twice() {
        let dir = init_test_repo();
        add_remote(dir.path(), "origin", "https://example.com/a.git").unwrap();
        add_remote(dir.path(), "origin", "https://example.com/b.git").unwrap();
        let remote_v = run_text(dir.path(), &["remote", "-v"]).unwrap();
        assert!(remote_v.contains("example.com/b.git"));
    }

    #[test]
    fn init_repo_creates_the_directory_and_a_git_folder() {
        let base = tempfile::tempdir().unwrap();
        let target = base.path().join("nested/project");
        init_repo(&target).unwrap();
        assert!(target.join(".git").is_dir());
    }
}
