export type TerminalPresentationKind = "assistant" | "question" | "result" | "user" | "tool" | "reasoning" | "code" | "system";

export interface TerminalPresentationBlock {
  id: string;
  kind: TerminalPresentationKind;
  text: string;
  createdAt: number;
}

const ANSI_CSI = /\x1b\[[0-?]*[ -/]*[@-~]/g;
const ANSI_OSC = /\x1b\][^\x07]*(?:\x07|\x1b\\)/g;

/**
 * Converte a saída já existente do PTY em texto apenas para apresentação.
 * Nunca altera os bytes entregues ao xterm, ao transcript ou ao agente.
 */
export function terminalOutputToText(value: string): string {
  const plain = value
    .replace(ANSI_OSC, "")
    .replace(ANSI_CSI, "")
    .replace(/\r(?!\n)/g, "\n")
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, "");

  const lines = plain.split("\n");
  const compact: string[] = [];
  for (const rawLine of lines) {
    const line = rawLine.replace(/[ \t]+$/g, "");
    if (!line && !compact.at(-1)) continue;
    // TUIs repintam a mesma linha diversas vezes. A camada visual evita
    // duplicatas adjacentes sem modificar o transcript auditável.
    if (line && compact.at(-1) === line) continue;
    if (/^[●○◉◌·*✦✳✽⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏\s]{1,4}$/.test(line)) continue;
    compact.push(line);
  }
  return compact.join("\n").trim();
}

export function classifyTerminalBlock(text: string): TerminalPresentationKind {
  if (/^(?:>|❯|›|〉)\s*\S/.test(text)) return "user";
  if (/^(?:●|•)\s*\S/.test(text)) return "assistant";
  if (/^(?:⏺|▶|Running|Executing|Executando|Lendo|Searching|Buscando)\s*/i.test(text) || /^(?:\$|➜|PS>)\s/.test(text) || /^(?:npm|pnpm|yarn|cargo|git|python|node|go)\s+[^\n]+/i.test(text)) return "tool";
  if (/^(?:⎿|✓|✔)\s*/.test(text) || /^(?:Done|Completed|Concluído|Resultado|Ran|Read|Searched|Edited|Wrote|Created|Updated|Explored|Used)\b/i.test(text)) return "result";
  if (/^(?:✻|✽|✳|\*)\s*/.test(text) || /\b(?:thinking|working|crafting|drizzling|brewed|churned|crunched|tokens?|thought for|high effort|analyzing|planning)\b/i.test(text)) return "reasoning";
  if (/```[\s\S]*```/.test(text) || /(?:^|\n)(?:diff --git|@@ |\+\+\+ |--- )/m.test(text)) return "code";
  if (/^\[?(?:orq|process|system|warning|error|warn|heads up)\b/i.test(text) || /(?:⚠|warning|error|failed)/i.test(text)) return "system";
  return "assistant";
}

function cleanUserPrefix(text: string) {
  return text.replace(/^(?:>|❯|›|〉)\s*/, "").trim();
}

function cleanPresentationPrefix(kind: TerminalPresentationKind, text: string) {
  if (kind === "user") return cleanUserPrefix(text);
  if (kind === "assistant") return text.replace(/^(?:●|•)\s*/, "");
  if (kind === "reasoning") return text.replace(/^(?:✻|✽|✳|\*)\s*/, "");
  if (kind === "tool") return text.replace(/^(?:⏺|▶)\s*/, "");
  if (kind === "result") return text.replace(/^(?:⎿|✓|✔)\s*/, "");
  return text;
}

function refineAssistantSegments(segments: Array<{ kind: TerminalPresentationKind; text: string }>) {
  return segments.map((segment) => {
    if (segment.kind !== "assistant") return segment;
    const text = segment.text.trim();
    if (/[?？]\s*$/.test(text) || /\b(?:quer que eu|você prefere|posso|devo|qual|confirma|escolha)\b[^.!]*$/i.test(text)) {
      return { ...segment, kind: "question" as const };
    }
    if (/^(?:feito|pronto|concluído|finalizado|resultado|sucesso|implementado|corrigido)\b/i.test(text)) {
      return { ...segment, kind: "result" as const };
    }
    return segment;
  });
}

/** Divide uma rajada do PTY por significado visual, sem tentar reinterpretar
 * o que o modelo disse. Linhas consecutivas da mesma categoria viram um card. */
export function segmentTerminalOutput(value: string, knownUserMessages: readonly string[] = []): Array<{ kind: TerminalPresentationKind; text: string }> {
  const clean = terminalOutputToText(value);
  if (!clean) return [];
  const segments: Array<{ kind: TerminalPresentationKind; text: string }> = [];
  let fenced = false;
  for (const rawLine of clean.split("\n")) {
    const line = rawLine.trimEnd();
    if (/^\s*(?:·\s*)?(?:←\s*)?\d+\s+agents?\s*$/i.test(line) || /(?:shift\+tab|esc to interrupt|auto mode on)/i.test(line)) continue;
    if (line.trimStart().startsWith("```")) fenced = !fenced;
    const kind = fenced || line.trimStart().startsWith("```") ? "code" : classifyTerminalBlock(line.trimStart());
    const text = cleanPresentationPrefix(kind, kind === "assistant" || kind === "user" || kind === "reasoning" ? line.trimStart() : line);
    if (kind === "user" && !knownUserMessages.some((message) => sameUserMessage(message, text))) continue;
    if (!text.trim()) {
      const previous = segments.at(-1);
      if (previous && !previous.text.endsWith("\n")) previous.text += "\n";
      continue;
    }
    const previous = segments.at(-1);
    if (previous?.kind === kind) previous.text += `${previous.text.endsWith("\n") ? "" : "\n"}${text}`;
    else segments.push({ kind, text });
  }
  return refineAssistantSegments(segments.filter((segment) => segment.text.trim()));
}

function sameUserMessage(expected: string, rendered: string) {
  const normalize = (value: string) => value.replace(/\s+/g, " ").trim().toLocaleLowerCase();
  const left = normalize(expected);
  const right = normalize(rendered);
  return Boolean(left) && (left === right || left.startsWith(right) || right.startsWith(left));
}

export function appendPresentationBlock(
  blocks: TerminalPresentationBlock[],
  text: string,
  now = Date.now(),
): TerminalPresentationBlock[] {
  const additions = segmentTerminalOutput(text).map((segment, index) => ({
    id: crypto.randomUUID(),
    kind: segment.kind,
    text: segment.text,
    createdAt: now + index,
  }));
  return [...blocks, ...additions].slice(-100);
}
