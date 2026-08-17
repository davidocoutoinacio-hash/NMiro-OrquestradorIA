import { useEffect, useMemo, useState } from "react";
import type { AgentFlowNode } from "../canvas/AgentNode";
import { parseUnifiedDiff } from "../history/diffParser";
import {
  gitAddRemote, gitBranches, gitCheckoutBranch, gitCommit, gitCreateBranch, gitCurrentBranch,
  gitDiff, gitInit, gitLog, gitPush, gitShow, gitStage, gitStatus,
  githubCreatePullRequest, githubCreateRepo, githubTokenConfigured, setGithubToken, deleteGithubToken,
  splitDiffByFile,
  type BranchInfo, type CommitEntry, type FileStatus,
} from "./api";

interface GitPanelProps {
  nodes: AgentFlowNode[];
  initialRepoPath?: string;
  onClose: () => void;
}

function repoOptionsFrom(nodes: AgentFlowNode[]) {
  const seen = new Map<string, string>();
  for (const node of nodes) {
    const path = node.type === "folder" ? node.data.content.trim() : node.type === "agent" ? node.data.cwd.trim() : "";
    if (path && !seen.has(path)) seen.set(path, node.data.label);
  }
  return Array.from(seen, ([path, label]) => ({ path, label }));
}

function FileDiffView({ patch }: { patch: string }) {
  const files = useMemo(() => splitDiffByFile(patch), [patch]);
  if (files.length === 0) return <p className="git-empty">Sem alterações.</p>;
  return <div className="git-diff-files">
    {files.map((file) => {
      const hunks = parseUnifiedDiff(file.patch);
      return <div key={file.path} className="git-diff-file">
        <strong>{file.path}</strong>
        {hunks.map((hunk, index) => <table key={index} className="git-diff-hunk">
          <tbody>
            <tr className="git-diff-hunk-header"><td colSpan={4}>{hunk.header}</td></tr>
            {hunk.rows.map((row, rowIndex) => <tr key={rowIndex}>
              <td className="git-diff-no">{row.leftNo ?? ""}</td>
              <td className={`git-diff-cell git-diff-cell--${row.leftKind}`}>{row.leftText}</td>
              <td className="git-diff-no">{row.rightNo ?? ""}</td>
              <td className={`git-diff-cell git-diff-cell--${row.rightKind}`}>{row.rightText}</td>
            </tr>)}
          </tbody>
        </table>)}
      </div>;
    })}
  </div>;
}

export function GitPanel({ nodes, initialRepoPath, onClose }: GitPanelProps) {
  const repoOptions = useMemo(() => repoOptionsFrom(nodes), [nodes]);
  const [repoPath, setRepoPath] = useState(initialRepoPath ?? repoOptions[0]?.path ?? "");
  const [hasRepo, setHasRepo] = useState<boolean>();
  const [statusEntries, setStatusEntries] = useState<FileStatus[]>([]);
  const [stagedView, setStagedView] = useState(false);
  const [diffText, setDiffText] = useState("");
  const [commitMessage, setCommitMessage] = useState("");
  const [branches, setBranchList] = useState<BranchInfo[]>([]);
  const [newBranchName, setNewBranchName] = useState("");
  const [commits, setCommits] = useState<CommitEntry[]>([]);
  const [expandedSha, setExpandedSha] = useState<string>();
  const [commitDiff, setCommitDiff] = useState("");
  const [tokenConfigured, setTokenConfigured] = useState(false);
  const [tokenInput, setTokenInput] = useState("");
  const [notice, setNotice] = useState<{ text: string; error?: boolean }>();
  const [newRepoName, setNewRepoName] = useState("");
  const [newRepoPrivate, setNewRepoPrivate] = useState(true);
  const [prOwner, setPrOwner] = useState("");
  const [prRepo, setPrRepo] = useState("");
  const [prBase, setPrBase] = useState("main");
  const [prHead, setPrHead] = useState("");
  const [prTitle, setPrTitle] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); onClose(); } };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [onClose]);

  const notify = (text: string, error = false) => setNotice({ text, error });

  const refresh = async () => {
    if (!repoPath) return;
    try {
      const [entries, branchList, current, log] = await Promise.all([
        gitStatus(repoPath), gitBranches(repoPath), gitCurrentBranch(repoPath), gitLog(repoPath, 50),
      ]);
      setHasRepo(true);
      setStatusEntries(entries);
      setBranchList(branchList);
      setCommits(log);
      if (!prHead) setPrHead(current);
    } catch {
      setHasRepo(false);
      setStatusEntries([]);
      setBranchList([]);
      setCommits([]);
    }
  };

  useEffect(() => { void refresh(); }, [repoPath]);
  useEffect(() => { void githubTokenConfigured().then(setTokenConfigured); }, []);
  useEffect(() => {
    if (!repoPath || hasRepo !== true) { setDiffText(""); return; }
    void gitDiff(repoPath, stagedView).then(setDiffText).catch(() => setDiffText(""));
  }, [repoPath, stagedView, hasRepo, statusEntries]);

  const run = async (label: string, action: () => Promise<void>) => {
    setBusy(true);
    try {
      await action();
      notify(label);
      await refresh();
    } catch (error) {
      notify(String(error instanceof Error ? error.message : error), true);
    } finally {
      setBusy(false);
    }
  };

  const toggleCommitDiff = async (sha: string) => {
    if (expandedSha === sha) { setExpandedSha(undefined); return; }
    setExpandedSha(sha);
    try {
      setCommitDiff(await gitShow(repoPath, sha));
    } catch {
      setCommitDiff("");
    }
  };

  return (
    <div className="git-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section className="git-panel" aria-label="Git" role="dialog" aria-modal="true">
        <header className="git-panel-header">
          <div>
            <strong>Git</strong>
            <select value={repoPath} onChange={(event) => setRepoPath(event.target.value)}>
              {repoOptions.length === 0 && <option value="">Nenhuma pasta vinculada</option>}
              {repoOptions.map((option) => <option key={option.path} value={option.path}>{option.label} — {option.path}</option>)}
            </select>
          </div>
          <button className="git-panel-close" onClick={onClose} title="Fechar (Esc)">×</button>
        </header>
        {notice && <div className="git-notice" data-error={Boolean(notice.error)} role="status">{notice.text}</div>}
        {!repoPath && <p className="git-empty">Vincule uma pasta a um agente (ou selecione um nó "Pasta") pra operar git sobre ela.</p>}
        {repoPath && hasRepo === false && <div className="git-init-prompt">
          <p>Não há repositório git em <code>{repoPath}</code>.</p>
          <button disabled={busy} onClick={() => void run("Repositório criado.", () => gitInit(repoPath))}>git init</button>
        </div>}
        {repoPath && hasRepo && <div className="git-panel-body">
          <section className="git-section">
            <h3>Status</h3>
            {statusEntries.length === 0 ? <p className="git-empty">Nada pra commitar.</p> : <ul className="git-status-list">
              {statusEntries.map((entry) => <li key={entry.path}><code>{entry.indexStatus}{entry.worktreeStatus}</code> {entry.path}</li>)}
            </ul>}
            {statusEntries.length > 0 && <button disabled={busy} onClick={() => void run("Arquivos preparados.", () => gitStage(repoPath))}>Preparar tudo (stage)</button>}
            <div className="git-diff-toggle">
              <button data-active={!stagedView} onClick={() => setStagedView(false)}>Diff não preparado</button>
              <button data-active={stagedView} onClick={() => setStagedView(true)}>Diff preparado</button>
            </div>
            <FileDiffView patch={diffText} />
          </section>

          <section className="git-section">
            <h3>Commit</h3>
            <textarea value={commitMessage} onChange={(event) => setCommitMessage(event.target.value)} placeholder="Mensagem do commit" />
            <div className="git-actions-row">
              <button disabled={busy || !commitMessage.trim()} onClick={() => void run("Commit criado.", async () => { await gitCommit(repoPath, commitMessage); setCommitMessage(""); })}>Commit</button>
              <button disabled={busy || !commitMessage.trim()} onClick={() => void run("Tudo preparado e commitado.", async () => { await gitStage(repoPath); await gitCommit(repoPath, commitMessage); setCommitMessage(""); })}>Preparar tudo + Commit</button>
            </div>
          </section>

          <section className="git-section">
            <h3>Branches</h3>
            <ul className="git-branch-list">
              {branches.map((branch) => <li key={branch.name} data-current={branch.isCurrent}>
                {branch.name}{branch.isCurrent ? " (atual)" : <button disabled={busy} onClick={() => void run(`Trocado para ${branch.name}.`, () => gitCheckoutBranch(repoPath, branch.name))}>Trocar</button>}
              </li>)}
            </ul>
            <div className="git-actions-row">
              <input value={newBranchName} onChange={(event) => setNewBranchName(event.target.value)} placeholder="nome-da-branch" />
              <button disabled={busy || !newBranchName.trim()} onClick={() => void run(`Branch ${newBranchName} criada.`, async () => { await gitCreateBranch(repoPath, newBranchName); setNewBranchName(""); })}>Nova branch</button>
            </div>
          </section>

          <section className="git-section">
            <h3>Commits</h3>
            <ul className="git-commit-list">
              {commits.map((commit) => <li key={commit.sha}>
                <button className="git-commit-row" onClick={() => void toggleCommitDiff(commit.sha)}>
                  <code>{commit.sha.slice(0, 7)}</code> <span>{commit.subject}</span> <small>{commit.author} · {commit.date.slice(0, 10)}</small>
                </button>
                {expandedSha === commit.sha && <FileDiffView patch={commitDiff} />}
              </li>)}
              {commits.length === 0 && <p className="git-empty">Sem commits ainda.</p>}
            </ul>
          </section>

          <section className="git-section">
            <h3>Push</h3>
            <div className="git-actions-row">
              <button disabled={busy} onClick={() => void run("Push enviado.", async () => { const current = await gitCurrentBranch(repoPath); await gitPush(repoPath, "origin", current); })}>Push origin</button>
            </div>
          </section>

          <section className="git-section">
            <h3>GitHub</h3>
            <div className="git-github-token">
              {tokenConfigured
                ? <div className="git-actions-row"><span>Token configurado.</span><button disabled={busy} onClick={() => void run("Token removido.", async () => { await deleteGithubToken(); setTokenConfigured(false); })}>Remover</button></div>
                : <div className="git-actions-row">
                    <input type="password" value={tokenInput} onChange={(event) => setTokenInput(event.target.value)} placeholder="Personal Access Token" autoComplete="off" />
                    <button disabled={busy || !tokenInput.trim()} onClick={() => void run("Token salvo.", async () => { await setGithubToken(tokenInput); setTokenInput(""); setTokenConfigured(true); })}>Salvar</button>
                  </div>}
            </div>
            {tokenConfigured && <>
              <div className="git-subsection">
                <label>Nome do repositório<input value={newRepoName} onChange={(event) => setNewRepoName(event.target.value)} placeholder="meu-repo" /></label>
                <label className="git-checkbox-row"><input type="checkbox" checked={newRepoPrivate} onChange={(event) => setNewRepoPrivate(event.target.checked)} /> Privado</label>
                <button disabled={busy || !newRepoName.trim()} onClick={() => void run("Repositório criado no GitHub.", async () => {
                  const repo = await githubCreateRepo(newRepoName, newRepoPrivate);
                  await gitAddRemote(repoPath, "origin", repo.cloneUrl);
                  setPrOwner(repo.fullName.split("/")[0] ?? "");
                  setPrRepo(repo.name);
                })}>Criar repositório no GitHub</button>
              </div>
              <div className="git-subsection">
                <label>Owner<input value={prOwner} onChange={(event) => setPrOwner(event.target.value)} /></label>
                <label>Repo<input value={prRepo} onChange={(event) => setPrRepo(event.target.value)} /></label>
                <label>Base<input value={prBase} onChange={(event) => setPrBase(event.target.value)} /></label>
                <label>Head<input value={prHead} onChange={(event) => setPrHead(event.target.value)} /></label>
                <label>Título<input value={prTitle} onChange={(event) => setPrTitle(event.target.value)} /></label>
                <button disabled={busy || !prOwner.trim() || !prRepo.trim() || !prTitle.trim()} onClick={() => void run("PR criada.", async () => { await githubCreatePullRequest(prOwner, prRepo, prBase, prHead, prTitle); })}>Criar PR</button>
              </div>
            </>}
          </section>
        </div>}
      </section>
    </div>
  );
}
