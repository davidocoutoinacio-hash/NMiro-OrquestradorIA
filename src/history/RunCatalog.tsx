import { useMemo, useState } from "react";
import type { HistoryEntry } from "../state/history";

interface RunCatalogProps {
  entries: HistoryEntry[];
  onSelectRun: (runId: string) => void;
}

interface RunSummary {
  runId: string;
  flowId: string;
  flowName: string;
  runStatus: string;
  runStartedAt: string;
  stepCount: number;
  agents: string[];
  totalDurationMs: number;
  estimatedTokens: number;
}

const runStatusLabels: Record<string, string> = {
  running: "Rodando", paused: "Pausado", awaiting_human: "Aguardando humano",
  done: "Concluído", failed: "Falhou", aborted: "Abortado",
};

/// Estimativa de tokens do prompt (~4 caracteres por token), a mesma
/// heurística já usada no preview do inspector (`state/promptResolver.ts`)
/// — não é custo em dinheiro: cada CLI de agente tem seu próprio provedor e
/// tabela de preços, que este app não enxerga (autenticação pertence ao
/// CLI, ADR-006). Soma só o prompt enviado, não a saída do agente — o
/// transcript não tem um tamanho "completo" facilmente disponível aqui sem
/// ler cada arquivo por inteiro.
function estimateTokens(text: string) {
  return Math.max(1, Math.ceil(text.length / 4));
}

function summarizeRuns(entries: HistoryEntry[]): RunSummary[] {
  const byRun = new Map<string, RunSummary>();
  for (const entry of entries) {
    let summary = byRun.get(entry.runId);
    if (!summary) {
      summary = {
        runId: entry.runId, flowId: entry.flowId, flowName: entry.flowName,
        runStatus: entry.runStatus, runStartedAt: entry.runStartedAt,
        stepCount: 0, agents: [], totalDurationMs: 0, estimatedTokens: 0,
      };
      byRun.set(entry.runId, summary);
    }
    summary.stepCount += 1;
    if (!summary.agents.includes(entry.nodeLabel)) summary.agents.push(entry.nodeLabel);
    summary.totalDurationMs += entry.durationMs;
    summary.estimatedTokens += estimateTokens(entry.promptSent);
  }
  return [...byRun.values()].sort((a, b) => b.runStartedAt.localeCompare(a.runStartedAt));
}

function formatDuration(ms: number) {
  if (ms < 1_000) return "<1s";
  const totalSeconds = Math.round(ms / 1_000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return minutes > 0 ? `${minutes}m${seconds.toString().padStart(2, "0")}s` : `${seconds}s`;
}

/// Catálogo de tarefas (6.5): agrega os mesmos `HistoryEntry` da timeline
/// global (6.2) por `runId`, no cliente — nenhuma consulta nova no core.
/// "Arquivos" fica para o detalhe por passo (Timeline/6.3), não uma coluna
/// aqui: contá-los exigiria um `git diff` por passo de cada run mostrado,
/// caro para uma lista (ADR-033).
export function RunCatalog({ entries, onSelectRun }: RunCatalogProps) {
  const [flowId, setFlowId] = useState("");
  const [runStatus, setRunStatus] = useState("");
  const [date, setDate] = useState("");

  const flowOptions = useMemo(() => {
    const seen = new Map<string, string>();
    entries.forEach((entry) => seen.set(entry.flowId, entry.flowName));
    return [...seen.entries()];
  }, [entries]);

  const runs = useMemo(() => summarizeRuns(entries), [entries]);
  const filtered = useMemo(() => runs.filter((run) =>
    (!flowId || run.flowId === flowId)
    && (!runStatus || run.runStatus === runStatus)
    && (!date || run.runStartedAt.slice(0, 10) === date)), [runs, flowId, runStatus, date]);

  return (
    <div className="run-catalog">
      <div className="history-filters">
        <select value={flowId} onChange={(event) => setFlowId(event.target.value)}>
          <option value="">Todos os fluxos</option>
          {flowOptions.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        <select value={runStatus} onChange={(event) => setRunStatus(event.target.value)}>
          <option value="">Todos os status</option>
          {Object.entries(runStatusLabels).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select>
        <input type="date" value={date} onChange={(event) => setDate(event.target.value)} title="Data de início do run" />
      </div>
      <div className="run-catalog-table" role="table" aria-label="Runs">
        <div className="run-catalog-row run-catalog-row--head" role="row">
          <span role="columnheader">Fluxo</span>
          <span role="columnheader">Status</span>
          <span role="columnheader">Iniciado em</span>
          <span role="columnheader">Agentes</span>
          <span role="columnheader">Passos</span>
          <span role="columnheader">Tempo</span>
          <span role="columnheader">Tokens (estimado)</span>
        </div>
        {filtered.length === 0 && <div className="inspector-empty">
          <strong>{runs.length === 0 ? "Nenhuma execução ainda" : "Nada corresponde aos filtros"}</strong>
          <p>{runs.length === 0 ? "Rode um fluxo para começar a preencher o catálogo." : "Ajuste fluxo, status ou data."}</p>
        </div>}
        {filtered.map((run) => (
          <button key={run.runId} type="button" className="run-catalog-row" role="row" onClick={() => onSelectRun(run.runId)} title="Ver os passos deste run na timeline">
            <span role="cell">{run.flowName}</span>
            <span role="cell"><span className={`history-status-badge history-status-badge--${run.runStatus === "failed" ? "failed" : run.runStatus === "paused" || run.runStatus === "awaiting_human" ? "needs_fix" : "passed"}`}>{runStatusLabels[run.runStatus] ?? run.runStatus}</span></span>
            <span role="cell">{run.runStartedAt.slice(0, 10)} {run.runStartedAt.slice(11, 16)}</span>
            <span role="cell" className="run-catalog-agents">{run.agents.join(", ")}</span>
            <span role="cell">{run.stepCount}</span>
            <span role="cell">{formatDuration(run.totalDurationMs)}</span>
            <span role="cell">≈ {run.estimatedTokens.toLocaleString("pt-BR")}</span>
          </button>
        ))}
      </div>
    </div>
  );
}
