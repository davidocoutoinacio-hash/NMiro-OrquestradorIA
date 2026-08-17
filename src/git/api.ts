import { invoke } from "@tauri-apps/api/core";

export interface FileStatus {
  path: string;
  indexStatus: string;
  worktreeStatus: string;
}

export interface CommitEntry {
  sha: string;
  author: string;
  date: string;
  subject: string;
}

export interface BranchInfo {
  name: string;
  isCurrent: boolean;
}

export interface RepoInfo {
  name: string;
  fullName: string;
  htmlUrl: string;
  cloneUrl: string;
  private: boolean;
}

export interface RepoSummary {
  name: string;
  fullName: string;
  htmlUrl: string;
  private: boolean;
}

export interface PrInfo {
  number: number;
  htmlUrl: string;
  title: string;
}

export function gitInit(repoPath: string) {
  return invoke<void>("git_init", { repoPath });
}

export function gitStatus(repoPath: string) {
  return invoke<FileStatus[]>("git_status", { repoPath });
}

export function gitDiff(repoPath: string, staged: boolean) {
  return invoke<string>("git_diff", { repoPath, staged });
}

export function gitLog(repoPath: string, limit = 50) {
  return invoke<CommitEntry[]>("git_log", { repoPath, limit });
}

export function gitShow(repoPath: string, sha: string) {
  return invoke<string>("git_show", { repoPath, sha });
}

export function gitBranches(repoPath: string) {
  return invoke<BranchInfo[]>("git_branches", { repoPath });
}

export function gitCurrentBranch(repoPath: string) {
  return invoke<string>("git_current_branch", { repoPath });
}

export function gitCreateBranch(repoPath: string, name: string) {
  return invoke<void>("git_create_branch", { repoPath, name });
}

export function gitCheckoutBranch(repoPath: string, name: string) {
  return invoke<void>("git_checkout_branch", { repoPath, name });
}

export function gitStage(repoPath: string, paths?: string[]) {
  return invoke<void>("git_stage", { repoPath, paths });
}

export function gitCommit(repoPath: string, message: string) {
  return invoke<string>("git_commit", { repoPath, message });
}

export function gitAddRemote(repoPath: string, name: string, url: string) {
  return invoke<void>("git_add_remote", { repoPath, name, url });
}

export function gitPush(repoPath: string, remote: string, branch: string) {
  return invoke<void>("git_push", { repoPath, remote, branch });
}

export function setGithubToken(value: string) {
  return invoke<void>("set_github_token", { value });
}

export function deleteGithubToken() {
  return invoke<void>("delete_github_token");
}

export function githubTokenConfigured() {
  return invoke<boolean>("github_token_configured");
}

export function githubCreateRepo(name: string, isPrivate: boolean, description?: string) {
  return invoke<RepoInfo>("github_create_repo", { name, private: isPrivate, description });
}

export function githubCreatePullRequest(owner: string, repo: string, base: string, head: string, title: string, body?: string) {
  return invoke<PrInfo>("github_create_pull_request", { owner, repo, base, head, title, body });
}

export function githubListRepos() {
  return invoke<RepoSummary[]>("github_list_repos");
}

/** `git diff`/`git show` combinam múltiplos arquivos num único texto — separa
    por arquivo (fronteira `diff --git a/X b/Y`) antes de passar cada patch
    individual pro `parseUnifiedDiff` (`history/diffParser.ts`), que só sabe
    reorganizar hunks de UM arquivo por vez. */
export interface FileDiff {
  path: string;
  patch: string;
}

export function splitDiffByFile(raw: string): FileDiff[] {
  const boundary = /^diff --git a\/(.+) b\/(.+)$/gm;
  const matches = Array.from(raw.matchAll(boundary));
  if (matches.length === 0) return raw.trim() ? [{ path: "", patch: raw }] : [];
  return matches.map((match, index) => {
    const start = match.index ?? 0;
    const end = index + 1 < matches.length ? matches[index + 1].index ?? raw.length : raw.length;
    return { path: match[2] || match[1], patch: raw.slice(start, end) };
  });
}
