import { useEffect, useState } from "react";
import { getFilePatch, type DiffEntry, type FilePatch } from "../state/history";
import { parseUnifiedDiff } from "./diffParser";

interface DiffViewerProps {
  stepId: string;
  files: DiffEntry[];
  selectedPath: string;
  onSelectPath: (path: string) => void;
}

/// Diff lado a lado navegável entre arquivos de um mesmo passo (6.3): busca
/// o patch completo do arquivo selecionado (`get_file_patch`, 6.3) e o
/// reorganiza em duas colunas com `parseUnifiedDiff` — nenhum recálculo de
/// diff no cliente, só reformatação do que o git já produziu.
export function DiffViewer({ stepId, files, selectedPath, onSelectPath }: DiffViewerProps) {
  const [patch, setPatch] = useState<FilePatch>();
  const [error, setError] = useState<string>();
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setPatch(undefined);
    setError(undefined);
    if (!selectedPath) return;
    setLoading(true);
    getFilePatch(stepId, selectedPath)
      .then((result) => { if (!cancelled) setPatch(result); })
      .catch((err) => { if (!cancelled) setError(String(err instanceof Error ? err.message : err)); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [stepId, selectedPath]);

  const index = files.findIndex((file) => file.path === selectedPath);
  const goTo = (delta: number) => {
    const next = files[index + delta];
    if (next) onSelectPath(next.path);
  };
  const hunks = patch ? parseUnifiedDiff(patch.patch) : [];

  return (
    <div className="diff-viewer">
      <div className="diff-viewer-toolbar">
        <button type="button" onClick={() => goTo(-1)} disabled={index <= 0} title="Arquivo anterior">←</button>
        <div className="diff-viewer-file">
          <code>{selectedPath}</code>
          {patch && <small>+{patch.addedLines} · −{patch.removedLines}</small>}
        </div>
        <button type="button" onClick={() => goTo(1)} disabled={index === -1 || index >= files.length - 1} title="Próximo arquivo">→</button>
        {index !== -1 && <span className="diff-viewer-position">{index + 1} / {files.length}</span>}
      </div>
      <div className="diff-viewer-body">
        {loading && <p className="diff-viewer-status">Carregando…</p>}
        {error && <p className="diff-viewer-status diff-viewer-status--error">{error}</p>}
        {patch && hunks.length === 0 && <p className="diff-viewer-status">Sem diferenças de texto para exibir (binário, ou nenhuma linha alterada).</p>}
        {hunks.map((hunk, hunkIndex) => (
          <div key={hunkIndex} className="diff-hunk">
            <div className="diff-hunk-header">{hunk.header}</div>
            {hunk.rows.map((row, rowIndex) => (
              <div key={rowIndex} className="diff-row">
                <span className={`diff-cell diff-cell--${row.leftKind}`}>
                  <span className="diff-line-no">{row.leftNo ?? ""}</span>
                  <span className="diff-line-text">{row.leftText ?? ""}</span>
                </span>
                <span className={`diff-cell diff-cell--${row.rightKind}`}>
                  <span className="diff-line-no">{row.rightNo ?? ""}</span>
                  <span className="diff-line-text">{row.rightText ?? ""}</span>
                </span>
              </div>
            ))}
          </div>
        ))}
        {patch?.truncated && <p className="diff-viewer-status">Patch truncado — arquivo grande demais para exibir por completo.</p>}
      </div>
    </div>
  );
}
