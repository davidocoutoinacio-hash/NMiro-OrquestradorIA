import { NodeResizer, type NodeProps } from "@xyflow/react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Code2 } from "lucide-react";
import type { AgentFlowNode } from "./AgentNode";
import { IdeWorkspace } from "../ide/IdeWorkspace";
import { NodeHandles } from "./NodeHandles";
import { useFullscreenTerminal } from "./FullscreenTerminalContext";

/** Nó "ide" (10.x): mesmo formato de dado genérico dos `TypedNode` — usa
    `content` como caminho da última pasta aberta (igual "folder" já faz),
    sem schema novo no core. `data.theme` é injetado em `App.tsx`'s
    `displayNodes` (estado de tema é da UI, não do nó — não persiste). */
export function IdeNode({ id, data, selected }: NodeProps<AgentFlowNode>) {
  const fullscreen = useFullscreenTerminal();
  const isFullscreen = fullscreen?.fullscreenNodeId === id;

  // Mesmo truque de portal do `AgentNode`/`TerminalPane`: o host nunca é
  // recriado, só reparentado entre o slot inline do card e o container de
  // tela cheia — preserva a instância do Monaco (conteúdo não salvo,
  // scroll, cursor) entre os dois lugares.
  const [portalHost] = useState(() => {
    const host = document.createElement("div");
    host.className = "ide-portal-host";
    return host;
  });
  const inlineSlotRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const target = isFullscreen ? fullscreen?.containerRef.current : inlineSlotRef.current;
    if (target && portalHost.parentElement !== target) target.appendChild(portalHost);
  });

  useEffect(() => () => { portalHost.remove(); }, [portalHost]);

  return (
    <article className={`${data.collapsed ? "ide-node-collapsed" : "ide-node"}${data.expansionMode === "floating" ? " node-floating" : ""}${selected ? " ide-node--selected" : ""}`} onDoubleClick={data.collapsed ? () => data.onToggleCollapsed?.(id, "floating") : undefined}>
      <NodeResizer minWidth={320} minHeight={220} isVisible={!data.collapsed && selected} lineClassName="agent-resize-line" handleClassName="agent-resize-handle" />
      <NodeHandles />
      {data.collapsed && <div className="collapsed-node-hover-area">
        <span className="collapsed-node-button provider-icon" title="IDE"><Code2 size={22} aria-hidden /></span>
      </div>}
      {!data.collapsed && <header>
        <div><span className="agent-mark provider-icon" title="IDE"><Code2 size={16} aria-hidden /></span><input className="agent-label nodrag" value={data.label} onChange={(event) => data.onLabelChange?.(id, event.target.value)} onKeyDown={(event) => event.stopPropagation()} aria-label="Nome da IDE" /></div>
        <div className="agent-header-actions">
          <span className="agent-provider" title={data.content}>{data.content ? data.content.split("/").pop() : "sem pasta"}</span>
          <button className="agent-fullscreen nodrag" data-active={isFullscreen} onClick={() => fullscreen?.setFullscreenNodeId(isFullscreen ? undefined : id)} title={isFullscreen ? "Sair da tela cheia" : "Abrir em tela cheia"}>⛶</button>
          {selected && <button className="agent-delete nodrag" onClick={() => data.onDelete?.(id)} title="Excluir componente (Delete)">⌫</button>}
          <button className="agent-collapse nodrag" onClick={() => data.onToggleCollapsed?.(id)} title="Minimizar componente">−</button>
        </div>
      </header>}
      <div className={`terminal-retainer${data.collapsed ? " terminal-retainer--hidden" : ""}${isFullscreen ? " terminal-retainer--away" : ""}`}>
        <div className="terminal-away-notice"><span>⛶</span>Aberto em tela cheia</div>
        <div ref={inlineSlotRef} className="terminal-pane-slot" />
      </div>
      {createPortal(
        <IdeWorkspace nodeId={id} root={data.content} onRootChange={(root) => data.onContentChange?.(id, root)} theme={data.theme ?? "light"} collapsed={data.collapsed} />,
        portalHost,
      )}
    </article>
  );
}
