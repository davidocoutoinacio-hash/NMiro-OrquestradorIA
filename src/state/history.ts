import { invoke } from "@tauri-apps/api/core";

/// Linha da timeline global de histórico (6.2): um Step já projetado com o
/// nome do fluxo e o status/horário do seu run (`list_history_entries` no
/// core). Data/hora exibida é a do run (`runStartedAt`), não do passo — o
/// core não persiste um timestamp por Step (ADR-028 em docs/DECISIONS.md).
export interface HistoryEntry {
  stepId: string;
  runId: string;
  flowId: string;
  flowName: string;
  nodeId: string;
  nodeLabel: string;
  index: number;
  status: "running" | "passed" | "needs_fix" | "failed";
  promptSent: string;
  durationMs: number;
  inferredCompletion: boolean;
  snapshotBefore?: string;
  snapshotAfter?: string;
  supervisorVerdictJson?: string;
  /// Pacote de evidências (5.3/5.4) exatamente como o supervisor o viu ao
  /// produzir o veredito (6.4) — congelado no momento da avaliação, não
  /// reconstruído ao vivo (comandos de verificação podem produzir
  /// resultados diferentes se re-executados). `undefined` no mesmo caso
  /// que `supervisorVerdictJson`.
  supervisorEvidenceJson?: string;
  runStatus: string;
  runStartedAt: string;
}

export function listHistoryEntries() {
  return invoke<HistoryEntry[]>("list_history_entries");
}

export type DiffStatus = "added" | "modified" | "deleted" | "renamed" | "other";
export interface DiffEntry {
  status: DiffStatus;
  path: string;
  previousPath?: string;
}

export function getStepDiff(stepId: string) {
  return invoke<DiffEntry[]>("get_step_diff", { stepId });
}

/// Patch completo de um arquivo entre os dois snapshots de um passo (6.3),
/// não truncado como o resumo usado pelo supervisor (`get_step_evidence`).
export interface FilePatch {
  path: string;
  addedLines: number;
  removedLines: number;
  patch: string;
  truncated: boolean;
}

export function getFilePatch(stepId: string, path: string) {
  return invoke<FilePatch>("get_file_patch", { stepId, path });
}

export type SupervisorVerdict =
  | { verdict: "approve"; summary: string }
  | { verdict: "request_changes"; summary: string; correctionInstructions: string }
  | { verdict: "escalate"; summary: string; escalationReason: string };

export function parseSupervisorVerdict(json: string | undefined): SupervisorVerdict | undefined {
  if (!json) return undefined;
  try {
    return JSON.parse(json) as SupervisorVerdict;
  } catch {
    return undefined;
  }
}

/// Espelha `evidence::TranscriptEvidence` no core: cauda de um transcript,
/// truncada por bytes, nunca cortando uma linha ao meio.
export interface TranscriptEvidence {
  path?: string;
  tail: string;
  truncated: boolean;
}

export function getStepTranscript(stepId: string) {
  return invoke<TranscriptEvidence>("get_step_transcript", { stepId });
}

/// Espelha `evidence::FileEvidence`: diff de um arquivo truncado para caber
/// no contexto do supervisor — é o que ele efetivamente viu, ao contrário
/// do patch completo do `DiffViewer` (6.3).
export interface FileEvidence {
  status: DiffStatus;
  path: string;
  previousPath?: string;
  addedLines: number;
  removedLines: number;
  patch: string;
  patchTruncated: boolean;
}

/// Espelha `evidence::CommandOutcome`: resultado de um comando de
/// verificação (`test`/`lint`/`build`) rodado antes do veredito (5.4).
export interface CommandOutcome {
  label: string;
  command: string;
  exitCode?: number;
  stdoutTail: string;
  stderrTail: string;
  truncated: boolean;
}

/// Espelha `evidence::EvidencePackage`: exatamente o que foi entregue ao
/// supervisor headless para produzir o veredito congelado em
/// `HistoryEntry.supervisorEvidenceJson` (6.4).
export interface EvidencePackage {
  runId: string;
  stepId: string;
  stepIndex: number;
  nodeId: string;
  nodeLabel: string;
  promptSent: string;
  stepStatus: string;
  durationMs: number;
  inferredCompletion: boolean;
  diff: { files: FileEvidence[]; omittedFiles: number };
  diffNote?: string;
  transcript: TranscriptEvidence;
  verification: CommandOutcome[];
}

export function parseEvidencePackage(json: string | undefined): EvidencePackage | undefined {
  if (!json) return undefined;
  try {
    return JSON.parse(json) as EvidencePackage;
  } catch {
    return undefined;
  }
}

export type SnapshotPhase = "before" | "after";

/// Resultado de um revert (6.6). `safetySha` é o snapshot do estado
/// imediatamente anterior ao revert — reverter para ele (`revertWorkspace`
/// de novo, com `safetySha` como `targetSha`) desfaz o revert. Nenhum
/// revert é uma via de mão única.
export interface RevertOutcome {
  safetySha: string;
  revertedToSha: string;
}

/// `targetSha` é o SHA exato para o qual o workspace deve ser revertido —
/// `snapshotBefore`/`snapshotAfter` de um `HistoryEntry`, ou o `safetySha`
/// de um revert anterior para desfazê-lo. `runId` é opcional, só para
/// correlacionar o evento a um run quando existir um óbvio.
export function revertWorkspace(nodeId: string, targetSha: string, runId?: string) {
  return invoke<RevertOutcome>("revert_workspace_to_sha", { nodeId, targetSha, runId });
}
