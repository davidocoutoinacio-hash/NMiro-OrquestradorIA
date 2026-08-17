import { parseEvidencePackage } from "../state/history";

interface EvidenceViewProps {
  evidenceJson?: string;
}

const diffStatusLabels: Record<string, string> = {
  added: "novo", modified: "alterado", deleted: "removido", renamed: "renomeado", other: "outro",
};

/// Mostra exatamente o pacote de evidências (5.3/5.4) que fundamentou o
/// veredito do supervisor (6.4) — congelado no momento da avaliação, não
/// uma reconstrução ao vivo. Por isso o diff aqui pode ser truncado
/// (`patchTruncated`) mesmo quando o `DiffViewer` (6.3), que busca o
/// arquivo completo sob demanda, mostra mais linhas: são visões diferentes
/// do mesmo passo, uma histórica e uma atual.
export function EvidenceView({ evidenceJson }: EvidenceViewProps) {
  const evidence = parseEvidencePackage(evidenceJson);
  if (!evidence) {
    return <div className="inspector-empty">
      <strong>Sem avaliação do supervisor</strong>
      <p>Este passo não tinha supervisor configurado, então foi aprovado implicitamente ao concluir.</p>
    </div>;
  }
  return (
    <div className="step-evidence">
      <div className="step-evidence-section">
        <small>Diff visto pelo supervisor</small>
        {evidence.diffNote && <p className="history-verdict-detail">{evidence.diffNote}</p>}
        {evidence.diff.files.length === 0 && !evidence.diffNote && <p>Sem alterações observadas.</p>}
        {evidence.diff.files.map((file) => (
          <details key={file.path} className="step-evidence-item">
            <summary>
              <span className={`history-diff-status history-diff-status--${file.status}`}>{diffStatusLabels[file.status]}</span>
              <code>{file.previousPath ? `${file.previousPath} → ${file.path}` : file.path}</code>
              <small>+{file.addedLines} · −{file.removedLines}</small>
            </summary>
            <pre className="step-evidence-text">{file.patch}{file.patchTruncated ? "\n… patch truncado …" : ""}</pre>
          </details>
        ))}
        {evidence.diff.omittedFiles > 0 && <p className="step-evidence-note">+ {evidence.diff.omittedFiles} arquivo(s) além do limite, omitidos do pacote.</p>}
      </div>
      <div className="step-evidence-section">
        <small>Comandos de verificação</small>
        {evidence.verification.length === 0 && <p>Nenhum comando de verificação configurado para este passo.</p>}
        {evidence.verification.map((command, index) => (
          <details key={`${command.label}-${index}`} className="step-evidence-item">
            <summary>
              <span className={`history-status-badge${command.exitCode === 0 ? "" : " history-status-badge--failed"}`}>{command.label} · exit {command.exitCode ?? "—"}</span>
              <code>{command.command}</code>
            </summary>
            {command.stdoutTail && <pre className="step-evidence-text">{command.stdoutTail}</pre>}
            {command.stderrTail && <pre className="step-evidence-text step-evidence-text--stderr">{command.stderrTail}</pre>}
            {command.truncated && <p className="step-evidence-note">Saída truncada.</p>}
          </details>
        ))}
      </div>
      <div className="step-evidence-section">
        <small>Transcript visto pelo supervisor</small>
        <pre className="step-evidence-text">{evidence.transcript.tail || "(vazio)"}</pre>
        {evidence.transcript.truncated && <p className="step-evidence-note">Cauda truncada — o transcript completo está na aba Transcript.</p>}
      </div>
    </div>
  );
}
