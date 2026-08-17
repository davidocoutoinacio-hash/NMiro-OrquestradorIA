import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { CanvasLayout } from "./canvas";
import type { CompletionStrategyConfig } from "../terminal/api";

export interface PreparedExecutionStep {
  edgeId: string;
  promptId: string;
  nodeId: string;
  terminalId: string;
  cwd: string;
  writableGlobs: string[];
  prompt: string;
  transcriptPath?: string;
  completion: CompletionStrategyConfig;
  trigger: { mode: "manual" | "delay" | "hierarchy" | "terminal_completion"; delayMs?: number; executionOrder?: number; afterAgentId?: string };
  /** 9.x: presente quando uma aresta "supervision" liga este agente a um
      supervisor com papel explícito (`supervisorRole`) ou, por
      compatibilidade, inferido do tipo de nó em fluxos já salvos — ver
      `App.tsx`'s `startRun`. Ausente = aprovado implicitamente ao concluir,
      igual ao comportamento anterior a esta feature. */
  supervisor?: { program: string; args: string[]; verificationCommands: Array<{ label: string; command: string }> };
}

export interface ExecutionRunStarted {
  run: { id: string; flowId: string; status: string; startedAt: string };
  firstStep: { id: string; nodeId: string; index: number; status: string } | null;
}

export function startExecutionRun(layout: CanvasLayout, steps: PreparedExecutionStep[]) {
  return invoke<ExecutionRunStarted>("start_execution_run", {
    request: {
      layout,
      budget: { maxSteps: 50, maxWallClockMs: 3_600_000, maxCorrections: 3 },
      steps,
    },
  });
}

export type RunStatus = "running" | "paused" | "awaiting_human" | "done" | "failed" | "aborted";
export interface RunEvent { runId: string; status: RunStatus; humanControl?: boolean; step?: { id: string; nodeId: string; index: number; status: string } | null }
export interface FilesystemEvent { terminalId: string; workspace: string; outsideScope: boolean; changes: Array<{ relativePath: string; kind: string; writable: boolean }> }

export function subscribeRunEvents(onEvent: (event: RunEvent) => void): Promise<UnlistenFn> {
  return listen<RunEvent>("orq://run", ({ payload }) => onEvent(payload));
}

export function subscribeFilesystemEvents(onEvent: (event: FilesystemEvent) => void): Promise<UnlistenFn> {
  return listen<FilesystemEvent>("orq://fs", ({ payload }) => onEvent(payload));
}

export function pauseExecutionRun(runId: string) { return invoke<void>("pause_execution_run", { runId }); }
export function takeControlExecutionRun(runId: string) { return invoke<void>("take_control_execution_run", { runId }); }
export function resumeExecutionRun(runId: string) { return invoke<void>("resume_execution_run", { runId }); }
export function abortExecutionRun(runId: string) { return invoke<void>("abort_execution_run", { runId }); }
