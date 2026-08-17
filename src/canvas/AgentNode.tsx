import { NodeResizer, useReactFlow, useViewport, type Node, type NodeProps } from "@xyflow/react";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { TerminalPane } from "../terminal/TerminalPane";
import { ProviderIcon } from "../terminal/ProviderIcon";
import { writePty } from "../terminal/api";
import type { PtySession } from "../terminal/api";
import type { CompletionStrategyConfig, Provider } from "../terminal/api";
import { NodeHandles } from "./NodeHandles";
import { useFullscreenTerminal } from "./FullscreenTerminalContext";

export type NodeKind = "agent" | "identity" | "prompt" | "condition" | "rule" | "artifact" | "context" | "supervisor" | "gate" | "command" | "folder" | "unifier" | "ide";
export type PromptTriggerMode = "manual" | "delay" | "hierarchy" | "terminal_completion";
export interface PromptTrigger { mode: PromptTriggerMode; delayMs?: number; executionOrder?: number; afterAgentId?: string }
export type ExpansionMode = "floating" | "spatial";
export type AgentFlowNode = Node<{ label: string; flowId?: string; cwd: string; writableGlobs?: string[]; allowedDomains?: string[]; secretKeys?: string[]; jailEnabled?: boolean; jailRoot?: string; contextBundle?: string; activity?: "working" | "question" | "finished"; lastAssistantReply?: string; theme?: "light" | "dark"; provider: Provider; content: string; completion?: CompletionStrategyConfig; collapsed: boolean; expandedWidth: number; expandedHeight: number; collapsedPositionX?: number; collapsedPositionY?: number; expansionMode?: ExpansionMode; trigger?: PromptTrigger; linkedAgents?: Array<{ id: string; label: string; provider: Provider }>; session?: PtySession; liveTerminalId?: string; terminalRunning?: boolean; executionRunId?: string; executionStatus?: "running" | "paused" | "awaiting_human" | "done" | "failed" | "aborted"; executionStep?: number; executionTotalSteps?: number; onDelete?: (id: string, terminalId?: string) => void; onProviderChange?: (id: string, provider: Provider) => void; onLabelChange?: (id: string, label: string) => void; onContentChange?: (id: string, content: string) => void; onTriggerChange?: (id: string, trigger: PromptTrigger) => void; onToggleCollapsed?: (id: string, mode?: ExpansionMode) => void; onTerminalStateChange?: (id: string, terminalId?: string, running?: boolean) => void; onActivityChange?: (id: string, activity: "working" | "question" | "finished" | undefined) => void; onAssistantReply?: (id: string, text: string) => void }, NodeKind>;

export function AgentNode({ id, data, selected }: NodeProps<AgentFlowNode>) {
  const flow = useReactFlow();
  const { zoom } = useViewport();
  const fullscreen = useFullscreenTerminal();
  const isFullscreen = fullscreen?.fullscreenNodeId === id;
  const [terminalActivity, setTerminalActivity] = useState<"working" | "question" | "finished">();
  const executionClass = data.executionStatus ? ` agent-execution--${data.executionStatus}` : "";
  const progress = data.executionStep && data.executionTotalSteps ? Math.min(100, data.executionStep / data.executionTotalSteps * 100) : 0;
  const statusLabel = data.executionStatus === "running" ? "executando" : data.executionStatus === "paused" ? "pausado" : data.executionStatus === "awaiting_human" ? "aguardando humano" : data.executionStatus === "done" ? "concluído" : data.executionStatus === "failed" ? "falhou" : data.executionStatus === "aborted" ? "abortado" : undefined;

  // O host do portal é um <div> criado uma única vez e nunca recriado — é
  // ele que muda de pai (aqui dentro do card ou no overlay de tela cheia em
  // App.tsx), nunca o <TerminalPane>. Isso preserva a mesma instância do
  // xterm.js (scrollback, sessão PTY anexada, listeners) entre os dois
  // lugares: a posição do nó no canvas nunca muda, só onde o DOM do
  // terminal aparece visualmente.
  const [portalHost] = useState(() => {
    const host = document.createElement("div");
    host.className = "terminal-pane-portal-host";
    return host;
  });
  const inlineSlotRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const target = isFullscreen ? fullscreen?.containerRef.current : inlineSlotRef.current;
    if (target && portalHost.parentElement !== target) target.appendChild(portalHost);
  });

  useEffect(() => () => { portalHost.remove(); }, [portalHost]);

  // Preview leve do terminal (mini painel ao passar o mouse no ícone
  // minimizado): reusa a mesma tela já lida pelo modo Chat do
  // `TerminalPane`, sem abrir uma segunda instância do xterm.js.
  const [outputPreview, setOutputPreview] = useState("");
  const [hoverPanelOpen, setHoverPanelOpen] = useState(false);
  const [hoverAnchor, setHoverAnchor] = useState<DOMRect>();
  const hoverHideTimerRef = useRef<number>();
  const [quickCommandOpen, setQuickCommandOpen] = useState(false);
  const [quickCommandText, setQuickCommandText] = useState("");
  const [quickCommandSending, setQuickCommandSending] = useState(false);

  const openHoverPanel = (target: HTMLElement) => {
    if (hoverHideTimerRef.current) { window.clearTimeout(hoverHideTimerRef.current); hoverHideTimerRef.current = undefined; }
    setHoverAnchor(target.getBoundingClientRect());
    setHoverPanelOpen(true);
  };
  const scheduleCloseHoverPanel = () => {
    hoverHideTimerRef.current = window.setTimeout(() => setHoverPanelOpen(false), 200);
  };
  const cancelCloseHoverPanel = () => {
    if (hoverHideTimerRef.current) { window.clearTimeout(hoverHideTimerRef.current); hoverHideTimerRef.current = undefined; }
  };
  useEffect(() => () => { if (hoverHideTimerRef.current) window.clearTimeout(hoverHideTimerRef.current); }, []);

  const sendQuickCommand = async () => {
    const terminalId = data.liveTerminalId;
    const text = quickCommandText.trim();
    if (!terminalId || !text) return;
    setQuickCommandSending(true);
    try {
      window.dispatchEvent(new CustomEvent("orq:terminal-input", { detail: { terminalId, text } }));
      const encoder = new TextEncoder();
      await writePty(terminalId, encoder.encode(`\x1b[200~${text}\x1b[201~`));
      await new Promise((resolve) => window.setTimeout(resolve, 80));
      await writePty(terminalId, encoder.encode("\r"));
      setQuickCommandText("");
      setQuickCommandOpen(false);
    } finally {
      setQuickCommandSending(false);
    }
  };

  return (
    <article className={`${data.collapsed ? "agent-node-collapsed" : "agent-node"}${data.expansionMode === "floating" ? " node-floating" : ""}${selected ? " agent-node--selected" : ""}${executionClass}`} style={{ "--execution-progress": `${progress}%` } as CSSProperties} onDoubleClick={data.collapsed ? () => data.onToggleCollapsed?.(id, "floating") : undefined}>
      <NodeResizer minWidth={140} minHeight={110} isVisible={!data.collapsed && selected} lineClassName="agent-resize-line" handleClassName="agent-resize-handle" />
      <NodeHandles />
      {data.collapsed && <div className="collapsed-node-hover-area" onMouseEnter={(event) => openHoverPanel(event.currentTarget)} onMouseLeave={scheduleCloseHoverPanel}>
        <span className="collapsed-node-button provider-icon" title={data.provider}><ProviderIcon provider={data.provider} size={24} /></span>
        {terminalActivity && <span className={`terminal-activity-bubble terminal-activity-bubble--${terminalActivity}`} title={terminalActivity === "working" ? "Agente trabalhando" : terminalActivity === "question" ? "Agente aguardando resposta" : "Agente terminou"} aria-label={terminalActivity === "working" ? "Agente trabalhando" : terminalActivity === "question" ? "Agente aguardando resposta" : "Agente terminou"}>{terminalActivity === "working" ? "⚙" : terminalActivity === "question" ? "?" : "…"}</span>}
      </div>}
      {!data.collapsed && <header>
        <div><span className="agent-mark provider-icon" title={data.provider}><ProviderIcon provider={data.provider} size={16} /></span><input className="agent-label nodrag" value={data.label} onChange={(event) => data.onLabelChange?.(id, event.target.value)} onKeyDown={(event) => event.stopPropagation()} aria-label="Nome do agente" /></div>
        <div className="agent-header-actions">
          {statusLabel && <span className="agent-execution-badge" data-status={data.executionStatus}>{statusLabel}{data.executionStep ? ` · ${data.executionStep}/${data.executionTotalSteps}` : ""}</span>}
          <span className="agent-provider" title={data.cwd}>{data.cwd.split("/").at(-1) || "workspace"}</span>
          <button className="agent-fullscreen nodrag" data-active={isFullscreen} onClick={() => fullscreen?.setFullscreenNodeId(isFullscreen ? undefined : id)} title={isFullscreen ? "Sair da tela cheia" : "Abrir em tela cheia"}>⛶</button>
          {selected && <button className="agent-delete nodrag" onClick={() => data.onDelete?.(id, data.session?.terminalId)} title="Excluir componente (Delete)">⌫</button>}
          <button className="agent-collapse nodrag" onClick={() => data.onToggleCollapsed?.(id)} title="Minimizar componente">−</button>
        </div>
      </header>}
      <div className={`terminal-retainer${data.collapsed ? " terminal-retainer--hidden" : ""}${isFullscreen ? " terminal-retainer--away" : ""}`}>
        {/* O slot nunca é desmontado condicionalmente — só escondido por CSS
            (visibility, nunca display:none) quando em tela cheia. Removê-lo
            do React faria o navegador desanexar `portalHost` (e o <canvas>
            do xterm.js dentro dele) do documento antes do efeito de
            reparentamento rodar; em alguns motores de renderização isso
            perde o conteúdo já pintado do terminal — exatamente o "texto
            sumindo" relatado ao entrar/sair da tela cheia. Manter o slot
            sempre montado garante que `appendChild` só faça uma mudança de
            pai única e direta, nunca um desanexar-depois-reanexar. */}
        <div className="terminal-away-notice"><span>⛶</span>Aberto em tela cheia</div>
        <div ref={inlineSlotRef} className="terminal-pane-slot" />
      </div>
      {createPortal(
        <TerminalPane nodeId={id} flowId={data.flowId ?? "default"} cwd={data.cwd} initialProvider={data.provider} initialSession={data.session} allowedDomains={data.allowedDomains} secretKeys={data.secretKeys} writableGlobs={data.writableGlobs} jailRoot={data.jailRoot} contextBundle={data.contextBundle} completion={data.completion ?? { kind: "process_exit" }} canvasZoom={isFullscreen ? 1 : zoom} onProviderChange={(provider) => data.onProviderChange?.(id, provider)} onTerminalStateChange={(terminalId, running) => data.onTerminalStateChange?.(id, terminalId, running)} onActivityChange={(activity) => { setTerminalActivity(activity); data.onActivityChange?.(id, activity); }} onAssistantReply={(text) => data.onAssistantReply?.(id, text)} onOutputPreview={setOutputPreview} onCanvasZoom={(direction) => { if (direction === "in") void flow.zoomIn({ duration: 100 }); else void flow.zoomOut({ duration: 100 }); }} />,
        portalHost,
      )}
      {hoverPanelOpen && hoverAnchor && !quickCommandOpen && createPortal(
        <div className="agent-hover-preview" style={{ left: hoverAnchor.right + 10, top: hoverAnchor.top }} onMouseEnter={cancelCloseHoverPanel} onMouseLeave={scheduleCloseHoverPanel}>
          <header>
            <span className="provider-icon" title={data.provider}><ProviderIcon provider={data.provider} size={14} /></span>
            <strong>{data.label}</strong>
            {data.terminalRunning && <span className="agent-hover-preview-live">ao vivo</span>}
          </header>
          <pre className="agent-hover-preview-text">{outputPreview || "Sem atividade recente."}</pre>
          <div className="agent-hover-preview-actions">
            <button type="button" onClick={() => { fullscreen?.setFullscreenNodeId(id); setHoverPanelOpen(false); }}>⛶ Tela cheia</button>
            <button type="button" onClick={() => { setQuickCommandOpen(true); setHoverPanelOpen(false); }} disabled={!data.terminalRunning} title={data.terminalRunning ? "Enviar um comando sem abrir o card" : "Inicie o agente para enviar comandos"}>⏎ Comando rápido</button>
          </div>
        </div>,
        document.body,
      )}
      {quickCommandOpen && hoverAnchor && createPortal(
        <div className="agent-quick-command" style={{ left: hoverAnchor.right + 10, top: hoverAnchor.top }}>
          <header><strong>Comando rápido · {data.label}</strong><button type="button" onClick={() => setQuickCommandOpen(false)} title="Fechar (Esc)">×</button></header>
          <form onSubmit={(event) => { event.preventDefault(); void sendQuickCommand(); }}>
            <textarea autoFocus value={quickCommandText} onChange={(event) => setQuickCommandText(event.target.value)} onKeyDown={(event) => { event.stopPropagation(); if (event.key === "Escape") { setQuickCommandOpen(false); } else if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); void sendQuickCommand(); } }} placeholder={data.terminalRunning ? `Mensagem para ${data.label}…` : "Terminal não está rodando"} disabled={!data.terminalRunning || quickCommandSending} rows={2} />
            <button type="submit" disabled={!data.terminalRunning || quickCommandSending || !quickCommandText.trim()}>{quickCommandSending ? "Enviando…" : "Enviar ↑"}</button>
          </form>
        </div>,
        document.body,
      )}
    </article>
  );
}
