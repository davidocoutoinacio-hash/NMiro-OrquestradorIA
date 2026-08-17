import { useEffect, useMemo, useRef, useState } from "react";
import { getStepDiff, listHistoryEntries, parseSupervisorVerdict, type DiffEntry, type HistoryEntry } from "../state/history";

interface NodeHistoryTabProps {
  nodeId: string;
  onOpenFullHistory: () => void;
}

const statusLabels: Record<HistoryEntry["status"], string> = {
  passed: "Aprovado", needs_fix: "Precisa de ajuste", failed: "Falhou", running: "Em execução",
};

const diffStatusLabels: Record<DiffEntry["status"], string> = {
  added: "novo", modified: "alterado", deleted: "removido", renamed: "renomeado", other: "outro",
};

function folderOf(path: string) {
  const index = path.lastIndexOf("/");
  return index === -1 ? "." : path.slice(0, index);
}

/// Aba Histórico do inspector (6.2a): a mesma timeline do botão global
/// (`list_history_entries`, 6.2), filtrada por este agente no cliente —
/// nenhum passo é derivado ou fabricado localmente, tudo vem do mesmo
/// event log e dos mesmos SHAs-sombra. "Abrir histórico completo" leva a
/// mesma consulta para o `HistoryPanel` inteiro, já com este agente
/// pré-selecionado, para quando filtros adicionais (fluxo/status/data) ou o
/// diff lado a lado fizerem falta.
export function NodeHistoryTab({ nodeId, onOpenFullHistory }: NodeHistoryTabProps) {
  const [entries, setEntries] = useState<HistoryEntry[]>();
  const [error, setError] = useState<string>();
  const [expanded, setExpanded] = useState<string>();
  const [diffs, setDiffs] = useState<Map<string, DiffEntry[]>>(new Map());
  const [diffError, setDiffError] = useState<string>();
  const [loadingStepId, setLoadingStepId] = useState<string>();
  const diffCache = useRef(new Map<string, DiffEntry[]>());

  useEffect(() => {
    let cancelled = false;
    listHistoryEntries()
      .then((result) => { if (!cancelled) setEntries(result); })
      .catch((err) => { if (!cancelled) setError(String(err instanceof Error ? err.message : err)); });
    return () => { cancelled = true; };
  }, []);

  const nodeEntries = useMemo(() => entries?.filter((entry) => entry.nodeId === nodeId) ?? [], [entries, nodeId]);

  const toggle = (entry: HistoryEntry) => {
    if (expanded === entry.stepId) { setExpanded(undefined); return; }
    setExpanded(entry.stepId);
    setDiffError(undefined);
    if (diffCache.current.has(entry.stepId)) return;
    setLoadingStepId(entry.stepId);
    getStepDiff(entry.stepId)
      .then((result) => { diffCache.current.set(entry.stepId, result); setDiffs(new Map(diffCache.current)); })
      .catch((err) => setDiffError(String(err instanceof Error ? err.message : err)))
      .finally(() => setLoadingStepId(undefined));
  };

  return (
    <div className="node-history-tab">
      {error && <div className="inspector-empty"><strong>Falha ao carregar</strong><p>{error}</p></div>}
      {!error && !entries && <div className="inspector-empty"><strong>Carregando…</strong></div>}
      {entries && nodeEntries.length === 0 && <div className="inspector-empty">
        <strong>Sem execuções ainda</strong>
        <p>Passos deste agente aparecerão aqui assim que um run passar por ele.</p>
      </div>}
      {nodeEntries.length > 0 && <ul className="node-history-list">
        {nodeEntries.map((entry) => {
          const verdict = parseSupervisorVerdict(entry.supervisorVerdictJson);
          const files = diffs.get(entry.stepId);
          return (
            <li key={entry.stepId} className="node-history-entry">
              <button type="button" className="node-history-row" data-expanded={expanded === entry.stepId} onClick={() => toggle(entry)}>
                <span className={`history-status-dot history-status-dot--${entry.status}`} />
                <span className="node-history-row-main">
                  <strong>Etapa {entry.index} · {entry.flowName}</strong>
                  <small>{entry.runStartedAt.slice(0, 10)} às {entry.runStartedAt.slice(11, 16)}</small>
                </span>
                <span className={`history-status-badge history-status-badge--${entry.status}`}>{statusLabels[entry.status]}</span>
              </button>
              {expanded === entry.stepId && <div className="node-history-detail">
                <p className="node-history-prompt">{entry.promptSent}</p>
                {verdict && <p className="history-verdict-summary">{verdict.summary}</p>}
                {loadingStepId === entry.stepId && <p>Carregando arquivos…</p>}
                {diffError && <p className="history-verdict-detail">{diffError}</p>}
                {files && files.length === 0 && <p>Sem alterações observadas neste passo.</p>}
                {files && files.length > 0 && <ul className="node-history-diff-list">
                  {files.map((file) => <li key={file.path} className="node-history-diff-row">
                    <span className={`history-diff-status history-diff-status--${file.status}`}>{diffStatusLabels[file.status]}</span>
                    <span className="node-history-diff-path"><code>{file.path}</code><small>{folderOf(file.path)}</small></span>
                  </li>)}
                </ul>}
              </div>}
            </li>
          );
        })}
      </ul>}
      <button type="button" className="node-history-open-full" onClick={onOpenFullHistory}>Abrir histórico completo →</button>
    </div>
  );
}
