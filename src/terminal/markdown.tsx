import { Fragment, type ReactNode } from "react";

/**
 * Renderizador de markdown leve para o modo Chat (terminal/TerminalPane.tsx),
 * inspirado na apresentação do Claude Code web: cabeçalhos, listas, citação,
 * blocos de código com botão Copiar, negrito/itálico/código inline e links.
 * Não é CommonMark completo de propósito — cobre o que uma resposta de
 * agente de CLI realmente produz, sem puxar uma dependência nova só pra
 * isso (mesmo raciocínio do parser de diff em `history/diffParser.ts`,
 * ver ADR-031: escrever à mão o que o caso de uso pede, não importar uma
 * lib genérica para um subconjunto do problema).
 */
export function renderMarkdown(text: string, keyPrefix = "md"): ReactNode {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let index = 0;
  let blockIndex = 0;

  while (index < lines.length) {
    const line = lines[index];

    if (/^\s*$/.test(line)) {
      index += 1;
      continue;
    }

    const fence = line.match(/^(```|~~~)\s*([\w+-]*)\s*$/);
    if (fence) {
      const marker = fence[1];
      const lang = fence[2];
      const codeLines: string[] = [];
      index += 1;
      while (index < lines.length && lines[index].trim() !== marker) {
        codeLines.push(lines[index]);
        index += 1;
      }
      index += 1; // pula a cerca de fechamento (ou EOF, se o bloco nunca fechou)
      blocks.push(<CodeBlock key={`${keyPrefix}-${blockIndex++}`} lang={lang} code={codeLines.join("\n")} />);
      continue;
    }

    const heading = line.match(/^(#{1,6})\s+(.*)$/);
    if (heading) {
      const level = heading[1].length;
      const Tag = `h${Math.min(level + 3, 6)}` as "h4" | "h5" | "h6";
      blocks.push(<Tag key={`${keyPrefix}-${blockIndex++}`} className="md-heading">{renderInline(heading[2])}</Tag>);
      index += 1;
      continue;
    }

    if (/^(-{3,}|\*{3,}|_{3,})\s*$/.test(line)) {
      blocks.push(<hr key={`${keyPrefix}-${blockIndex++}`} className="md-rule" />);
      index += 1;
      continue;
    }

    if (/^>\s?/.test(line)) {
      const quoteLines: string[] = [];
      while (index < lines.length && /^>\s?/.test(lines[index])) {
        quoteLines.push(lines[index].replace(/^>\s?/, ""));
        index += 1;
      }
      blocks.push(<blockquote key={`${keyPrefix}-${blockIndex++}`} className="md-quote">{renderInline(quoteLines.join("\n"))}</blockquote>);
      continue;
    }

    const orderedStart = line.match(/^\s*\d+[.)]\s+/);
    const unorderedStart = line.match(/^\s*[-*+]\s+/);
    if (orderedStart || unorderedStart) {
      const ordered = Boolean(orderedStart);
      const items: string[] = [];
      const itemPattern = ordered ? /^\s*\d+[.)]\s+/ : /^\s*[-*+]\s+/;
      while (index < lines.length && (itemPattern.test(lines[index]) || (items.length > 0 && /^\s{2,}\S/.test(lines[index])))) {
        if (itemPattern.test(lines[index])) items.push(lines[index].replace(itemPattern, ""));
        else items[items.length - 1] += ` ${lines[index].trim()}`;
        index += 1;
      }
      const ListTag = ordered ? "ol" : "ul";
      blocks.push(<ListTag key={`${keyPrefix}-${blockIndex++}`} className="md-list">{items.map((item, itemIndex) => <li key={itemIndex}>{renderInline(item)}</li>)}</ListTag>);
      continue;
    }

    const paragraphLines: string[] = [];
    while (index < lines.length && !/^\s*$/.test(lines[index]) && !/^(```|~~~)/.test(lines[index]) && !/^#{1,6}\s+/.test(lines[index]) && !/^>\s?/.test(lines[index]) && !/^\s*(\d+[.)]|[-*+])\s+/.test(lines[index])) {
      paragraphLines.push(lines[index]);
      index += 1;
    }
    blocks.push(<p key={`${keyPrefix}-${blockIndex++}`}>{renderInline(paragraphLines.join("\n"))}</p>);
  }

  return blocks;
}

const INLINE_PATTERN = /(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|(__[^_\n]+__)|(\*[^*\n]+\*)|(_[^_\n]+_)|(\[[^\]\n]+\]\([^)\n]+\))/;

function renderInline(text: string): ReactNode {
  const parts = text.split(INLINE_PATTERN).filter((part) => part !== undefined && part !== "");
  return parts.map((part, index) => {
    if (part.startsWith("`") && part.endsWith("`")) return <code key={index} className="md-inline-code">{part.slice(1, -1)}</code>;
    if (part.startsWith("**") && part.endsWith("**")) return <strong key={index}>{part.slice(2, -2)}</strong>;
    if (part.startsWith("__") && part.endsWith("__")) return <strong key={index}>{part.slice(2, -2)}</strong>;
    if (part.startsWith("*") && part.endsWith("*")) return <em key={index}>{part.slice(1, -1)}</em>;
    if (part.startsWith("_") && part.endsWith("_")) return <em key={index}>{part.slice(1, -1)}</em>;
    const link = part.match(/^\[([^\]]+)\]\(([^)]+)\)$/);
    if (link) return <a key={index} href={link[2]} target="_blank" rel="noopener noreferrer">{link[1]}</a>;
    return <Fragment key={index}>{part.split("\n").map((segment, lineIndex, all) => <Fragment key={lineIndex}>{segment}{lineIndex < all.length - 1 && <br />}</Fragment>)}</Fragment>;
  });
}

function CodeBlock({ lang, code }: { lang: string; code: string }) {
  return (
    <div className="md-code-block">
      {lang && <span className="md-code-lang">{lang}</span>}
      <button type="button" className="md-code-copy" onClick={() => void navigator.clipboard.writeText(code)} title="Copiar código">Copiar</button>
      <pre><code>{code}</code></pre>
    </div>
  );
}
