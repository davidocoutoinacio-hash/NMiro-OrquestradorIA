import { useState } from "react";
import { revertWorkspace, type HistoryEntry, type RevertOutcome, type SnapshotPhase } from "../state/history";

interface RevertControlsProps {
  entry: HistoryEntry;
}

/// Reverter workspace (6.6): sobrescreve os arquivos do nó no disco para o
/// estado de `snapshotBefore`/`snapshotAfter` deste passo. Confirmação é o
/// mesmo padrão de dois cliques já usado por "Sair e encerrar agentes" em
/// `App.tsx` — sem diálogo nativo do navegador. Este componente não
/// detecta sozinho se o agente está rodando agora; o aviso deixa isso
/// explícito para quem confirma (ver `ADR-034` em docs/DECISIONS.md).
export function RevertControls({ entry }: RevertControlsProps) {
  const [armedPhase, setArmedPhase] = useState<SnapshotPhase>();
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<RevertOutcome>();
  const [error, setError] = useState<string>();

  const runRevert = async (phase: SnapshotPhase) => {
    if (armedPhase !== phase) { setArmedPhase(phase); return; }
    const sha = phase === "before" ? entry.snapshotBefore : entry.snapshotAfter;
    if (!sha) return;
    setBusy(true);
    setError(undefined);
    try {
      setResult(await revertWorkspace(entry.nodeId, sha, entry.runId));
    } catch (err) {
      setError(String(err instanceof Error ? err.message : err));
    } finally {
      setBusy(false);
      setArmedPhase(undefined);
    }
  };

  const undoRevert = async () => {
    if (!result) return;
    setBusy(true);
    setError(undefined);
    try {
      setResult(await revertWorkspace(entry.nodeId, result.safetySha, entry.runId));
    } catch (err) {
      setError(String(err instanceof Error ? err.message : err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="revert-controls">
      <p className="step-evidence-note">Sobrescreve os arquivos deste workspace no disco. Um snapshot do estado atual é criado antes, então sempre dá para desfazer — mas confira que nenhum agente está rodando neste workspace agora antes de confirmar.</p>
      <div className="revert-buttons">
        <button type="button" disabled={!entry.snapshotBefore || busy} data-armed={armedPhase === "before"} onClick={() => void runRevert("before")}>
          {busy && armedPhase === "before" ? "Revertendo…" : armedPhase === "before" ? "Confirmar: reverter para antes" : "Reverter para antes deste passo"}
        </button>
        <button type="button" disabled={!entry.snapshotAfter || busy} data-armed={armedPhase === "after"} onClick={() => void runRevert("after")}>
          {busy && armedPhase === "after" ? "Revertendo…" : armedPhase === "after" ? "Confirmar: reverter para depois" : "Reverter para depois deste passo"}
        </button>
      </div>
      {error && <p className="history-verdict-detail">{error}</p>}
      {result && <p className="step-evidence-note">Revertido para <code>{result.revertedToSha.slice(0, 10)}</code>. Snapshot de segurança do estado anterior: <code>{result.safetySha.slice(0, 10)}</code> — <button type="button" className="revert-undo-link" onClick={() => void undoRevert()} disabled={busy}>desfazer</button></p>}
    </div>
  );
}
