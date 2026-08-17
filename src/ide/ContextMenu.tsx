import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";

export interface ContextMenuItem {
  label: string;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
}

interface ContextMenuProps {
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
}

/** Menu de contexto genérico (clique direito na árvore de arquivos, 10.x) —
    sem lib nova: posicionamento fixo nas coordenadas do clique, fecha ao
    clicar fora ou Escape. */
export function ContextMenu({ x, y, items, onClose }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const handlePointerDown = (event: PointerEvent) => {
      if (ref.current && !ref.current.contains(event.target as Node)) onClose();
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("pointerdown", handlePointerDown, true);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown, true);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [onClose]);

  // Evita o menu nascer fora da viewport quando o clique acontece perto da
  // borda direita/inferior do card.
  const style = { left: Math.min(x, window.innerWidth - 180), top: Math.min(y, window.innerHeight - items.length * 28 - 12) };

  // Portal pra `document.body`: o nó da IDE vive dentro do container
  // transformado (`transform: translate()/scale()`) do React Flow pra
  // pan/zoom do canvas — um ancestral com `transform` vira o containing
  // block de qualquer `position: fixed` descendente (regra do próprio CSS),
  // então sem o portal o menu nasceria deslocado pelo zoom/pan atual em vez
  // de nas coordenadas reais do clique na tela. Mesmo motivo que o
  // mecanismo de tela cheia de `IdeNode`/`AgentNode` já reparenta conteúdo
  // pra fora da árvore normal do nó.
  return createPortal(
    <div ref={ref} className="ide-context-menu" style={style} onContextMenu={(event) => event.preventDefault()}>
      {items.map((item) => (
        <button
          key={item.label}
          className={item.danger ? "ide-context-menu-item is-danger" : "ide-context-menu-item"}
          disabled={item.disabled}
          onClick={() => { item.onSelect(); onClose(); }}
        >
          {item.label}
        </button>
      ))}
    </div>,
    document.body,
  );
}
