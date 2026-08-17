import { useEffect } from "react";
import type { AgentFlowNode } from "./AgentNode";
import { ProviderIcon } from "../terminal/ProviderIcon";
import { useFullscreenTerminal } from "./FullscreenTerminalContext";

interface FullscreenTerminalOverlayProps {
  agents: AgentFlowNode[];
  /** 10.x: nós "ide" também usam este mesmo slot global de tela cheia (só
      um objeto por vez, igual qualquer janela do SO) — cabeçalho mais
      simples que o dos agentes, sem seletor entre múltiplas IDEs. */
  ideNodes: AgentFlowNode[];
}

/// Overlay de objeto em tela cheia (terminal de agente ou IDE). Não
/// renderiza o conteúdo em si — só o cabeçalho e o `<div>` alvo
/// (`containerRef`) para onde `AgentNode`/`IdeNode` reparenta seu conteúdo
/// via portal. A posição/tamanho do nó no canvas nunca muda: isto é só
/// outro lugar onde o mesmo DOM pode aparecer.
export function FullscreenTerminalOverlay({ agents, ideNodes }: FullscreenTerminalOverlayProps) {
  const fullscreen = useFullscreenTerminal();
  const nodeId = fullscreen?.fullscreenNodeId;
  const currentAgent = agents.find((agent) => agent.id === nodeId);
  const currentIde = ideNodes.find((node) => node.id === nodeId);

  useEffect(() => {
    if (!nodeId) return;
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") { event.preventDefault(); fullscreen?.setFullscreenNodeId(undefined); }
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [nodeId, fullscreen]);

  if (!fullscreen || !nodeId || (!currentAgent && !currentIde)) return null;

  return (
    <div className="terminal-fullscreen-backdrop">
      <section className="terminal-fullscreen-panel" aria-label={`${currentAgent?.data.label ?? currentIde?.data.label ?? "Objeto"} em tela cheia`}>
        <header className="terminal-fullscreen-header">
          {currentAgent ? <div className="terminal-fullscreen-selector" role="tablist" aria-label="Agentes disponíveis neste fluxo">
            {agents.map((agent) => (
              <button key={agent.id} type="button" data-active={agent.id === nodeId} onClick={() => fullscreen.setFullscreenNodeId(agent.id)} title={agent.data.cwd}>
                <ProviderIcon provider={agent.data.provider} size={13} />
                {agent.data.label}
              </button>
            ))}
          </div> : <strong className="terminal-fullscreen-ide-label">{currentIde?.data.label}</strong>}
          <button type="button" className="terminal-fullscreen-close" onClick={() => fullscreen.setFullscreenNodeId(undefined)} title="Sair da tela cheia (Esc)">×</button>
        </header>
        <div className="terminal-fullscreen-host" ref={fullscreen.containerRef} />
      </section>
    </div>
  );
}
