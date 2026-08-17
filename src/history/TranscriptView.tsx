import { useEffect, useState } from "react";
import { getStepTranscript, type TranscriptEvidence } from "../state/history";

interface TranscriptViewProps {
  stepId: string;
}

/// Transcript de um passo (6.4), buscado sob demanda com uma cauda bem
/// mais generosa (200 KB) que a do pacote de evidências (8 KB) — aqui é
/// para um humano ler o que aconteceu, não para caber no contexto de um
/// supervisor headless.
export function TranscriptView({ stepId }: TranscriptViewProps) {
  const [transcript, setTranscript] = useState<TranscriptEvidence>();
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setTranscript(undefined);
    setError(undefined);
    setLoading(true);
    getStepTranscript(stepId)
      .then((result) => { if (!cancelled) setTranscript(result); })
      .catch((err) => { if (!cancelled) setError(String(err instanceof Error ? err.message : err)); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [stepId]);

  return (
    <div className="step-transcript">
      {loading && <p className="diff-viewer-status">Carregando transcript…</p>}
      {error && <p className="diff-viewer-status diff-viewer-status--error">{error}</p>}
      {transcript && !transcript.tail && <p className="diff-viewer-status">Transcript vazio ou não encontrado.</p>}
      {transcript?.tail && <pre className="step-transcript-text">{transcript.tail}</pre>}
      {transcript?.truncated && <p className="step-evidence-note">Mostrando só a cauda — o arquivo é maior que o limite de exibição.</p>}
    </div>
  );
}
