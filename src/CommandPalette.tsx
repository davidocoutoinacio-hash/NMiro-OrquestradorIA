import { useEffect, useMemo, useRef, useState } from "react";

export interface PaletteAction {
  id: string;
  label: string;
  hint?: string;
  shortcut?: string;
  disabled?: boolean;
  run: () => void;
}

interface CommandPaletteProps {
  actions: PaletteAction[];
  onClose: () => void;
}

/** Paleta de comandos (8.x) — Cmd/Ctrl+K abre, busca fuzzy simples por
    substring no label/hint, setas navegam, Enter executa, Esc fecha. Reusa
    as mesmas funções que os botões da topbar já chamam — nenhuma ação nova,
    só um segundo caminho mais rápido para chegar nelas. */
export function CommandPalette({ actions, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const filtered = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    if (!normalized) return actions;
    return actions.filter((action) => `${action.label} ${action.hint ?? ""}`.toLowerCase().includes(normalized));
  }, [actions, query]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query]);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  const runActive = () => {
    const action = filtered[activeIndex];
    if (!action || action.disabled) return;
    action.run();
    onClose();
  };

  return (
    <div className="command-palette-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div className="command-palette" role="dialog" aria-modal="true" aria-label="Paleta de comandos">
        <input
          ref={inputRef}
          className="command-palette-input"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") { event.preventDefault(); onClose(); }
            else if (event.key === "ArrowDown") { event.preventDefault(); setActiveIndex((index) => Math.min(index + 1, filtered.length - 1)); }
            else if (event.key === "ArrowUp") { event.preventDefault(); setActiveIndex((index) => Math.max(index - 1, 0)); }
            else if (event.key === "Enter") { event.preventDefault(); runActive(); }
          }}
          placeholder="Buscar um comando…"
          aria-label="Buscar um comando"
        />
        <ul className="command-palette-list" role="listbox">
          {filtered.length === 0 && <li className="command-palette-empty">Nenhum comando encontrado.</li>}
          {filtered.map((action, index) => (
            <li key={action.id}>
              <button
                type="button"
                role="option"
                aria-selected={index === activeIndex}
                data-active={index === activeIndex}
                disabled={action.disabled}
                onMouseEnter={() => setActiveIndex(index)}
                onClick={() => { if (!action.disabled) { action.run(); onClose(); } }}
              >
                <span>{action.label}</span>
                {action.shortcut && <kbd>{action.shortcut}</kbd>}
              </button>
              {action.hint && <small>{action.hint}</small>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
