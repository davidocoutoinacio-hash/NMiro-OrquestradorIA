import { useEffect } from "react";

interface ShortcutsHelpProps {
  onClose: () => void;
}

const shortcuts: Array<{ keys: string; description: string }> = [
  { keys: "⌘/Ctrl K", description: "Abrir a paleta de comandos" },
  { keys: "?", description: "Mostrar esta lista de atalhos" },
  { keys: "⌘/Ctrl C", description: "Copiar os componentes selecionados" },
  { keys: "⌘/Ctrl V", description: "Colar os componentes copiados" },
  { keys: "⌘/Ctrl D", description: "Duplicar os componentes selecionados" },
  { keys: "Delete / Backspace", description: "Excluir o componente selecionado" },
  { keys: "Duplo clique num nó minimizado", description: "Abrir como card flutuante" },
  { keys: "Espaço + arrastar", description: "Mover o canvas (pan)" },
  { keys: "Roda do mouse / pinça no trackpad", description: "Aproximar ou afastar o canvas" },
  { keys: "Duplo clique numa conexão", description: "Alternar entre linha e seta" },
  { keys: "Esc", description: "Fechar o painel/inspector/modal aberto" },
  { keys: "⌘/Ctrl Enter", description: "Salvar o inspector aberto" },
];

export function ShortcutsHelp({ onClose }: ShortcutsHelpProps) {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") { event.preventDefault(); onClose(); }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return (
    <div className="shortcuts-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <section className="shortcuts-panel" role="dialog" aria-modal="true" aria-label="Atalhos de teclado">
        <header><strong>Atalhos de teclado</strong><button onClick={onClose} title="Fechar (Esc)">×</button></header>
        <ul>
          {shortcuts.map((shortcut) => <li key={shortcut.keys}><kbd>{shortcut.keys}</kbd><span>{shortcut.description}</span></li>)}
        </ul>
      </section>
    </div>
  );
}
