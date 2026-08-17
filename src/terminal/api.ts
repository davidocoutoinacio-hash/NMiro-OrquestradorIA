import { invoke } from "@tauri-apps/api/core";

export interface SpawnedPty {
  terminalId: string;
  pid: number | null;
  transcriptPath: string;
}

export interface PtyOutputEvent {
  terminalId: string;
  sequence: number;
  dataBase64: string;
}

export interface PtyExitEvent {
  terminalId: string;
  exitCode: number;
  signal: string | null;
}

export type Provider = "shell" | "codex" | "claude" | "gemini" | "aider" | "grok" | "kimi" | "opencode" | "glm" | "deepseek";
export type CompletionStrategyConfig =
  | { kind: "process_exit" }
  | { kind: "sentinel"; stepId: string }
  | { kind: "prompt_regex"; pattern: string }
  | { kind: "idle_timeout"; quietMs: number };

export interface PtySession {
  terminalId: string;
  nodeId: string;
  flowId: string;
  providerId: Provider | "custom";
  pid: number | null;
  processStartedAt: number;
  program: string;
  cwd: string;
  rows: number;
  cols: number;
  lastSequence: number;
  transcriptPath: string;
  state: "running" | "exited" | "orphaned";
}

const providerCommands: Record<Provider, { program: string; args: string[] }> = {
  shell: { program: "/bin/zsh", args: ["-l"] },
  codex: { program: "codex", args: [] },
  claude: { program: "claude", args: [] },
  gemini: { program: "gemini", args: [] },
  aider: { program: "aider", args: [] },
  grok: { program: "grok", args: [] },
  kimi: { program: "kimi", args: [] },
  opencode: { program: "opencode", args: [] },
  // GLM e selecionado dentro do OpenCode apos `opencode auth login`.
  glm: { program: "opencode", args: [] },
  // DeepSeek e selecionado como backend dentro do OpenCode.
  deepseek: { program: "opencode", args: [] },
};

/** 9.x: usado por `App.tsx`'s `startRun` pra montar o `SupervisorStepConfig`
    de um agente supervisor a partir do provider vinculado na aresta. */
export function programForProvider(provider: Provider) {
  return providerCommands[provider];
}

export function providerFromProgram(program?: string): Provider {
  const executable = program?.split("/").at(-1);
  if (executable === "codex" || executable === "claude" || executable === "gemini" || executable === "aider" || executable === "grok" || executable === "kimi" || executable === "opencode") {
    return executable;
  }
  return "shell";
}

export function spawnPty(
  terminalId: string,
  nodeId: string,
  flowId: string,
  provider: Provider,
  cwd: string,
  rows: number,
  cols: number,
  allowedDomains: string[] = [],
  secretKeys: string[] = [],
  writableGlobs: string[] = [],
  jailRoot?: string,
) {
  const command = providerCommands[provider];
  return invoke<SpawnedPty>("spawn_pty", {
    request: {
      terminalId,
      nodeId,
      flowId,
      providerId: provider,
      program: command.program,
      args: command.args,
      cwd,
      env: {},
      allowedDomains,
      secretKeys,
      writableGlobs,
      jailRoot,
      rows,
      cols,
    },
  });
}

/** 9.x: checa em runtime se o jail real (`sandbox-exec`) está disponível
    nesta plataforma — só macOS hoje. Usado pra esconder o checkbox de jail
    em outras plataformas em vez de deixar o usuário habilitar algo que não
    faz nada. */
export function jailSupported() {
  return invoke<boolean>("jail_supported");
}

/** Grava/substitui um segredo no keychain do SO para este nó (7.2). O valor
    nunca é persistido no layout JSON — só o nome da variável fica lá. */
export function setNodeSecret(nodeId: string, key: string, value: string) {
  return invoke<void>("set_node_secret", { nodeId, key, value });
}

export function deleteNodeSecret(nodeId: string, key: string) {
  return invoke<void>("delete_node_secret", { nodeId, key });
}

export function writePty(terminalId: string, data: Uint8Array) {
  return invoke<void>("write_pty", { terminalId, data: Array.from(data) });
}

export function recordManualPrompt(promptId: string, agentId: string, terminalId: string, resolvedPrompt: string) {
  return invoke("record_manual_prompt", { promptId, agentId, terminalId, resolvedPrompt });
}

export function resizePty(terminalId: string, rows: number, cols: number) {
  return invoke<void>("resize_pty", { terminalId, rows, cols });
}

export function killPty(terminalId: string) {
  return invoke<void>("kill_pty", { terminalId });
}

export function listPtySessions() {
  return invoke<PtySession[]>("list_pty_sessions");
}

export function attachPty(terminalId: string, afterSequence = 0) {
  return invoke<void>("attach_pty", { terminalId, afterSequence });
}

export function exitAndShutdown() {
  return invoke<void>("exit_and_shutdown");
}

export function terminateNodeSessions(nodeId: string, terminalId?: string) {
  return invoke<number>("terminate_node_sessions", { nodeId, terminalId });
}

export function decodeBase64(value: string): Uint8Array {
  const binary = atob(value);
  return Uint8Array.from(binary, (character) => character.charCodeAt(0));
}
