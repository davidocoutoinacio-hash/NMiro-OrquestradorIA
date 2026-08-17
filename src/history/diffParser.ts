export type DiffRowSide = "context" | "added" | "removed" | "empty";

export interface DiffRow {
  leftNo?: number;
  leftText?: string;
  leftKind: DiffRowSide;
  rightNo?: number;
  rightText?: string;
  rightKind: DiffRowSide;
}

export interface DiffHunk {
  header: string;
  rows: DiffRow[];
}

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

/**
 * Lê um patch unificado (`git diff --unified=3`, já vindo pronto do core)
 * e monta linhas pareadas para um diff viewer lado a lado (6.3). Não
 * recalcula o diff — git já fez isso; aqui só reorganiza `-`/`+`
 * consecutivos em colunas alinhadas, pareando posicionalmente (a mesma
 * técnica usada por visualizadores split simples: sem realce intra-linha,
 * só alinhamento de blocos). Lida com preâmbulo (`diff --git`, `index`,
 * `---`/`+++`) simplesmente ignorando qualquer linha antes do primeiro
 * `@@`, e com o marcador `\ No newline at end of file` pulando-o sem virar
 * uma linha própria.
 */
export function parseUnifiedDiff(patch: string): DiffHunk[] {
  const lines = patch.split("\n");
  const hunks: DiffHunk[] = [];
  let i = 0;

  while (i < lines.length) {
    const header = lines[i];
    const match = HUNK_HEADER.exec(header);
    if (!match) { i++; continue; }
    i++;

    let leftNo = Number(match[1]);
    let rightNo = Number(match[3]);
    const rows: DiffRow[] = [];
    let removedBuf: string[] = [];
    let addedBuf: string[] = [];

    const flushChange = () => {
      const count = Math.max(removedBuf.length, addedBuf.length);
      for (let k = 0; k < count; k++) {
        const left = removedBuf[k];
        const right = addedBuf[k];
        rows.push({
          leftNo: left !== undefined ? leftNo++ : undefined,
          leftText: left,
          leftKind: left !== undefined ? "removed" : "empty",
          rightNo: right !== undefined ? rightNo++ : undefined,
          rightText: right,
          rightKind: right !== undefined ? "added" : "empty",
        });
      }
      removedBuf = [];
      addedBuf = [];
    };

    while (i < lines.length && !lines[i].startsWith("@@")) {
      const line = lines[i];
      if (line.startsWith("-") && !line.startsWith("---")) { removedBuf.push(line.slice(1)); i++; continue; }
      if (line.startsWith("+") && !line.startsWith("+++")) { addedBuf.push(line.slice(1)); i++; continue; }
      flushChange();
      if (line.startsWith(" ")) {
        rows.push({
          leftNo: leftNo++, leftText: line.slice(1), leftKind: "context",
          rightNo: rightNo++, rightText: line.slice(1), rightKind: "context",
        });
      }
      // Linhas como "\ No newline at end of file" não viram uma linha do diff.
      i++;
    }
    flushChange();
    hunks.push({ header, rows });
  }
  return hunks;
}
