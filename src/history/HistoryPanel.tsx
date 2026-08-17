import { useEffect, useMemo, useRef, useState } from "react";
import { getStepDiff, listHistoryEntries, parseSupervisorVerdict, type DiffEntry, type HistoryEntry } from "../state/history";
import { DiffViewer } from "./DiffViewer";
import { EvidenceView } from "./EvidenceView";
import { TranscriptView } from "./TranscriptView";
import { RunCatalog } from "./RunCatalog";
import { RevertControls } from "./RevertControls";

type DetailTab = "overview" | "evidence" | "transcript";
type PanelMode = "timeline" | "catalog";

interface HistoryPanelProps {
  onClose: () => void;
  /** Quando aberto a partir do inspector de um agente (6.2a), a timeline já nasce filtrada por ele. */
  initialNodeId?: string;
}

const statusLabels: Record<HistoryEntry["status"], string> = {
  passed: "Aprovado", needs_fix: "Precisa de ajuste", failed: "Falhou", running: "Em execução",
};

const diffStatusLabels: Record<DiffEntry["status"], string> = {
  added: "novo", modified: "alterado", deleted: "removido", renamed: "renomeado", other: "outro",
};

function truncate(text: string, max: number) {
  const oneLine = text.replace(/\s+/g, " ").trim();
  return oneLine.length > max ? `${oneLine.slice(0, max - 1)}…` : oneLine;
}

export function HistoryPanel({ onClose, initialNodeId }: HistoryPanelProps) {
  const [mode, setMode] = useState<PanelMode>("timeline");
  const [entries, setEntries] = useState<HistoryEntry[]>();
  const [error, setError] = useState<string>();
  const [flowId, setFlowId] = useState("");
  const [nodeId, setNodeId] = useState(initialNodeId ?? "");
  const [runIdFilter, setRunIdFilter] = useState<string>();
  const [status, setStatus] = useState("");
  const [date, setDate] = useState("");
  const [fileQuery, setFileQuery] = useState("");
  const [fileMatches, setFileMatches] = useState<Set<string>>();
  const [searchingFiles, setSearchingFiles] = useState(false);
  const [selected, setSelected] = useState<HistoryEntry>();
  const [diff, setDiff] = useState<DiffEntry[]>();
  const [diffError, setDiffError] = useState<string>();
  const [loadingDiff, setLoadingDiff] = useState(false);
  const [selectedFilePath, setSelectedFilePath] = useState<string>();
  const [detailTab, setDetailTab] = useState<DetailTab>("overview");
  const diffCache = useRef(new Map<string, DiffEntry[]>());

  useEffect(() => {
    let cancelled = false;
    listHistoryEntries()
      .then((result) => { if (!cancelled) setEntries(result); })
      .catch((err) => { if (!cancelled) setError(String(err instanceof Error ? err.message : err)); });
    return () => { cancelled = true; };
  }, []);

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") { event.preventDefault(); onClose(); }
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [onClose]);

  const flowOptions = useMemo(() => {
    const seen = new Map<string, string>();
    entries?.forEach((entry) => seen.set(entry.flowId, entry.flowName));
    return [...seen.entries()];
  }, [entries]);

  const nodeOptions = useMemo(() => {
    const seen = new Map<string, string>();
    entries?.forEach((entry) => seen.set(entry.nodeId, entry.nodeLabel));
    return [...seen.entries()];
  }, [entries]);

  const filtered = useMemo(() => {
    if (!entries) return [];
    return entries.filter((entry) =>
      (!flowId || entry.flowId === flowId)
      && (!nodeId || entry.nodeId === nodeId)
      && (!runIdFilter || entry.runId === runIdFilter)
      && (!status || entry.status === status)
      && (!date || entry.runStartedAt.slice(0, 10) === date)
      && (!fileMatches || fileMatches.has(entry.stepId)));
  }, [entries, flowId, nodeId, runIdFilter, status, date, fileMatches]);

  useEffect(() => {
    const query = fileQuery.trim().toLowerCase();
    if (!query) { setFileMatches(undefined); return; }
    let cancelled = false;
    const candidates = entries?.filter((entry) =>
      (!flowId || entry.flowId === flowId)
      && (!nodeId || entry.nodeId === nodeId)
      && (!status || entry.status === status)
      && (!date || entry.runStartedAt.slice(0, 10) === date)) ?? [];
    const timeout = window.setTimeout(async () => {
      setSearchingFiles(true);
      const matches = new Set<string>();
      for (const entry of candidates.slice(0, 200)) {
        if (cancelled) return;
        let files = diffCache.current.get(entry.stepId);
        if (!files) {
          try { files = await getStepDiff(entry.stepId); diffCache.current.set(entry.stepId, files); }
          catch { files = []; }
        }
        if (files.some((file) => file.path.toLowerCase().includes(query))) matches.add(entry.stepId);
      }
      if (!cancelled) { setFileMatches(matches); setSearchingFiles(false); }
    }, 260);
    return () => { cancelled = true; window.clearTimeout(timeout); setSearchingFiles(false); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fileQuery, flowId, nodeId, status, date, entries]);

  const openDetail = (entry: HistoryEntry) => {
    setSelected(entry);
    setDiff(undefined);
    setDiffError(undefined);
    setSelectedFilePath(undefined);
    setDetailTab("overview");
    const cached = diffCache.current.get(entry.stepId);
    if (cached) { setDiff(cached); setSelectedFilePath(cached[0]?.path); return; }
    setLoadingDiff(true);
    getStepDiff(entry.stepId)
      .then((result) => { diffCache.current.set(entry.stepId, result); setDiff(result); setSelectedFilePath(result[0]?.path); })
      .catch((err) => setDiffError(String(err instanceof Error ? err.message : err)))
      .finally(() => setLoadingDiff(false));
  };

  const verdict = selected ? parseSupervisorVerdict(selected.supervisorVerdictJson) : undefined;

  return (
    <div className="history-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section className="history-panel" aria-label="Histórico de execuções" role="dialog" aria-modal="true">
        <header className="history-panel-header">
          <div><span className="eyebrow">ORQ / HISTÓRICO</span><h2>{mode === "timeline" ? "Timeline de execuções" : "Catálogo de tarefas"}</h2></div>
          <div className="history-panel-header-actions">
            <div className="history-mode-toggle" role="tablist" aria-label="Modo de visualização">
              <button type="button" data-active={mode === "timeline"} onClick={() => setMode("timeline")}>Timeline</button>
              <button type="button" data-active={mode === "catalog"} onClick={() => setMode("catalog")}>Catálogo</button>
            </div>
            <button className="history-panel-close" onClick={onClose} title="Fechar (Esc)">×</button>
          </div>
        </header>
        {mode === "timeline" && <>
        <div className="history-filters">
          <select value={flowId} onChange={(event) => setFlowId(event.target.value)}>
            <option value="">Todos os fluxos</option>
            {flowOptions.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          </select>
          <select value={nodeId} onChange={(event) => setNodeId(event.target.value)}>
            <option value="">Todos os agentes</option>
            {nodeOptions.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </select>
          <select value={status} onChange={(event) => setStatus(event.target.value)}>
            <option value="">Todos os status</option>
            {Object.entries(statusLabels).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
          </select>
          <input type="date" value={date} onChange={(event) => setDate(event.target.value)} title="Data de início do run" />
          <input type="search" value={fileQuery} onChange={(event) => setFileQuery(event.target.value)} placeholder="Filtrar por arquivo alterado…" />
          {searchingFiles && <small className="history-file-search-status">buscando…</small>}
          {runIdFilter && <button type="button" className="history-run-filter-chip" onClick={() => setRunIdFilter(undefined)} title="Ver todos os runs">Run {runIdFilter.slice(0, 8)} ×</button>}
        </div>
        <div className="history-body">
          <div className="history-list" aria-label="Passos">
            {error && <div className="inspector-empty"><strong>Falha ao carregar</strong><p>{error}</p></div>}
            {!error && !entries && <div className="inspector-empty"><strong>Carregando…</strong></div>}
            {entries && filtered.length === 0 && <div className="inspector-empty">
              <strong>{entries.length === 0 ? "Nenhuma execução ainda" : "Nada corresponde aos filtros"}</strong>
              <p>{entries.length === 0 ? "Rode um fluxo para começar a preencher o histórico." : "Ajuste fluxo, agente, status, data ou arquivo."}</p>
            </div>}
            {filtered.map((entry) => (
              <button key={entry.stepId} className="history-row" data-selected={selected?.stepId === entry.stepId} onClick={() => openDetail(entry)}>
                <span className={`history-status-dot history-status-dot--${entry.status}`} />
                <span className="history-row-main">
                  <strong>{entry.nodeLabel}</strong>
                  <small>{entry.flowName} · etapa {entry.index} · {entry.runStartedAt.slice(0, 10)}</small>
                  <span className="history-row-prompt">{truncate(entry.promptSent, 96)}</span>
                </span>
                <span className={`history-status-badge history-status-badge--${entry.status}`}>{statusLabels[entry.status]}</span>
              </button>
            ))}
          </div>
          <div className="history-detail">
            {!selected && <div className="inspector-empty"><strong>Selecione um passo</strong><p>Veja o prompt enviado, o veredito do supervisor (quando houver) e os arquivos alterados.</p></div>}
            {selected && <>
              <header className="history-detail-header">
                <div><strong>{selected.nodeLabel}</strong><small>{selected.flowName} · etapa {selected.index} · run {selected.runStatus}</small></div>
                <span className={`history-status-badge history-status-badge--${selected.status}`}>{statusLabels[selected.status]}</span>
              </header>
              <nav className="history-detail-tabs" aria-label="Detalhe do passo">
                <button type="button" data-active={detailTab === "overview"} onClick={() => setDetailTab("overview")}>Resumo</button>
                <button type="button" data-active={detailTab === "evidence"} onClick={() => setDetailTab("evidence")}>Evidências</button>
                <button type="button" data-active={detailTab === "transcript"} onClick={() => setDetailTab("transcript")}>Transcript</button>
              </nav>
              {detailTab === "overview" && <>
                <div className="history-detail-section">
                  <small>Prompt enviado</small>
                  <pre className="history-prompt-text">{selected.promptSent}</pre>
                </div>
                {verdict && <div className="history-detail-section">
                  <small>Veredito do supervisor</small>
                  <p className="history-verdict-summary">{verdict.summary}</p>
                  {verdict.verdict === "request_changes" && <p className="history-verdict-detail">Correção pedida: {verdict.correctionInstructions}</p>}
                  {verdict.verdict === "escalate" && <p className="history-verdict-detail">Escalado: {verdict.escalationReason}</p>}
                </div>}
                <div className="history-detail-section">
                  <small>Arquivos alterados</small>
                  {loadingDiff && <p>Carregando diff…</p>}
                  {diffError && <p className="history-verdict-detail">{diffError}</p>}
                  {diff && diff.length === 0 && <p>Sem alterações observadas neste passo.</p>}
                  {diff && diff.length > 0 && <ul className="history-diff-list">
                    {diff.map((file) => <li key={file.path}>
                      <button type="button" className="history-diff-row" data-selected={selectedFilePath === file.path} onClick={() => setSelectedFilePath(file.path)}>
                        <span className={`history-diff-status history-diff-status--${file.status}`}>{diffStatusLabels[file.status]}</span>
                        <code>{file.previousPath ? `${file.previousPath} → ${file.path}` : file.path}</code>
                      </button>
                    </li>)}
                  </ul>}
                </div>
                {diff && diff.length > 0 && selectedFilePath && <DiffViewer stepId={selected.stepId} files={diff} selectedPath={selectedFilePath} onSelectPath={setSelectedFilePath} />}
                <div className="history-detail-section">
                  <small>Reverter workspace</small>
                  <RevertControls key={selected.stepId} entry={selected} />
                </div>
              </>}
              {detailTab === "evidence" && <EvidenceView evidenceJson={selected.supervisorEvidenceJson} />}
              {detailTab === "transcript" && <TranscriptView stepId={selected.stepId} />}
            </>}
          </div>
        </div>
        </>}
        {mode === "catalog" && <>
          {error && <div className="inspector-empty"><strong>Falha ao carregar</strong><p>{error}</p></div>}
          {!error && !entries && <div className="inspector-empty"><strong>Carregando…</strong></div>}
          {entries && <RunCatalog entries={entries} onSelectRun={(runId) => { setRunIdFilter(runId); setMode("timeline"); }} />}
        </>}
      </section>
    </div>
  );
}
