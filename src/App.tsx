
import { Background, BackgroundVariant, ConnectionMode, Controls, MarkerType, ReactFlow, addEdge, applyEdgeChanges, applyNodeChanges, type Edge, type EdgeTypes, type NodeTypes, type Viewport } from "@xyflow/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import "@xyflow/react/dist/style.css";
import { AgentNode, type AgentFlowNode, type ExpansionMode, type NodeKind, type PromptTrigger } from "./canvas/AgentNode";
import { NodeKindIcon } from "./canvas/NodeKindIcon";
import { TypedNode } from "./canvas/TypedNode";
import { OrqEdge } from "./canvas/OrqEdge";
import { connectCore, subscribeCoreEvents, type EventEnvelope, type SystemStatus } from "./state/core";
import { exitAndShutdown, listPtySessions, programForProvider, recordManualPrompt, terminateNodeSessions, writePty } from "./terminal/api";
import type { CompletionStrategyConfig, Provider } from "./terminal/api";
import { DEFAULT_FLOW_ID, createFlow, exportCanvasLayout, getActiveFlowId, importCanvasLayout, listFlows, loadCanvasLayout, saveCanvasLayout, setActiveFlowId, type CanvasLayout, type FlowSummary } from "./state/canvas";
import { NodeInspector } from "./inspector/NodeInspector";
import { resolveAgentContextBundle, resolvePrompt, unifiedAssociates } from "./state/promptResolver";
import { abortExecutionRun, pauseExecutionRun, resumeExecutionRun, startExecutionRun, subscribeFilesystemEvents, subscribeRunEvents, takeControlExecutionRun, type PreparedExecutionStep, type RunStatus } from "./state/execution";
import { HistoryPanel } from "./history/HistoryPanel";
import { GitPanel } from "./git/GitPanel";
import { IdeNode } from "./canvas/IdeNode";
import { FullscreenTerminalContext } from "./canvas/FullscreenTerminalContext";
import { FullscreenTerminalOverlay } from "./canvas/FullscreenTerminalOverlay";
import { CommandPalette, type PaletteAction } from "./CommandPalette";
import { ShortcutsHelp } from "./ShortcutsHelp";
import { Onboarding, hasSeenOnboarding } from "./Onboarding";

const nodeTypes: NodeTypes = {
  agent: AgentNode,
  identity: TypedNode,
  prompt: TypedNode,
  condition: TypedNode,
  rule: TypedNode,
  artifact: TypedNode,
  context: TypedNode,
  supervisor: TypedNode,
  gate: TypedNode,
  command: TypedNode,
  folder: TypedNode,
  unifier: TypedNode,
  ide: IdeNode,
};
const edgeTypes: EdgeTypes = { orq: OrqEdge };

const nodeLabels: Record<NodeKind, string> = {
  agent: "Agente",
  identity: "Identidade",
  prompt: "Prompt",
  condition: "Condição",
  rule: "Regra",
  artifact: "Artefato",
  context: "Contexto",
  supervisor: "Supervisor",
  gate: "Gate",
  command: "Comando",
  folder: "Pasta",
  unifier: "Unificador",
  ide: "IDE",
};

type EdgeKind = "execution" | "supervision" | "context" | "relay";
type ExecutionDirection = "forward" | "reverse" | "bidirectional" | "loop";

function edgePresentation(kind: EdgeKind, directed = false): Pick<Edge, "animated" | "className" | "style" | "markerEnd"> {
  const color = kind === "supervision" ? "#8567ac" : kind === "context" ? "#658272" : kind === "relay" ? "#b2762f" : "#645e54";
  const markerEnd = directed ? { type: MarkerType.ArrowClosed, width: 18, height: 18, color } : undefined;
  if (kind === "supervision") return { animated: true, className: "flow-edge flow-edge--supervision", style: { stroke: "#8567ac", strokeWidth: 2 }, markerEnd };
  if (kind === "context") return { animated: false, className: "flow-edge flow-edge--context", style: { stroke: "#658272", strokeWidth: 1.5, strokeDasharray: "2 6" }, markerEnd };
  // Relay (9.x): traço-ponto pra ficar visualmente distinto tanto de
  // contexto (pontilhado fino) quanto de execução (sólido) — é uma
  // automação reativa (saída de um agente vira entrada de outro), não um
  // fluxo de execução nem um vínculo passivo de contexto.
  if (kind === "relay") return { animated: true, className: "flow-edge flow-edge--relay", style: { stroke: "#b2762f", strokeWidth: 2, strokeDasharray: "8 4 2 4" }, markerEnd };
  return { animated: false, className: "flow-edge flow-edge--execution", style: { stroke: "#645e54", strokeWidth: 2 }, markerEnd };
}

function normalizeEdgeKind(kind: string): EdgeKind {
  return kind === "supervision" || kind === "context" || kind === "relay" ? kind : "execution";
}

function classifyEdge(source: string, target: string, nodes: AgentFlowNode[]): EdgeKind {
  const sourceKind = nodes.find((node) => node.id === source)?.type;
  const targetKind = nodes.find((node) => node.id === target)?.type;
  const kinds = [sourceKind, targetKind];
  if ((sourceKind === "condition" || sourceKind === "prompt") && targetKind === "agent") return "execution";
  if (targetKind === "condition") return "context";
  if (kinds.includes("supervisor")) return "supervision";
  if (kinds.some((kind) => kind && ["identity", "prompt", "condition", "rule", "artifact", "context", "folder", "unifier"].includes(kind))) return "context";
  return "execution";
}

/** 9.x: nó agente que supervisiona `agentId`, via papel explícito
    (`supervisorRole`, ver menu da aresta) ou, por compatibilidade com fluxos
    salvos antes dessa opção existir, inferido do tipo de nó (qualquer ponta
    "supervisor"). Só nós do tipo "agent" viram `SupervisorStepConfig` de
    verdade (têm `provider`/CLI pra rodar) — um nó "supervisor" (texto livre)
    ainda não é suportado como supervisor executável, então resolve pra
    `undefined` nesse caso, igual o comportamento antes desta feature. */
function resolveSupervisorAgent(agentId: string, nodes: AgentFlowNode[], edges: Edge[]): AgentFlowNode | undefined {
  for (const edge of edges) {
    if (edge.data?.kind !== "supervision" || (edge.source !== agentId && edge.target !== agentId)) continue;
    const role = edge.data?.supervisorRole as "source" | "target" | undefined;
    const supervisorId = role === "source" ? edge.source : role === "target" ? edge.target
      : edge.source === agentId ? edge.target : edge.source;
    if (role && supervisorId === agentId) continue;
    const candidate = nodes.find((node) => node.id === supervisorId);
    if (candidate?.type === "agent") return candidate;
  }
  return undefined;
}

function serializeCanvasLayout(flowId: string, nodes: AgentFlowNode[], edges: Edge[], viewport: Viewport): CanvasLayout {
  return {
    schemaVersion: 1,
    flowId,
    viewport,
    edges: edges.map((edge) => ({ id: edge.id, source: edge.source, target: edge.target, sourceHandle: edge.sourceHandle, targetHandle: edge.targetHandle, kind: String(edge.data?.kind ?? "execution"), directed: Boolean(edge.data?.directed), direction: edge.data?.direction as ExecutionDirection | undefined, executionOrder: typeof edge.data?.executionOrder === "number" ? edge.data.executionOrder : undefined, supervisorRole: edge.data?.supervisorRole as "source" | "target" | undefined, relayInstruction: edge.data?.relayInstruction as string | undefined, relayDirection: edge.data?.relayDirection as "sourceToTarget" | "targetToSource" | undefined })),
    nodes: nodes.map((node) => ({
      id: node.id, kind: node.type ?? "agent", label: node.data.label, cwd: node.data.cwd,
      providerId: node.data.provider, content: node.data.content, trigger: node.data.trigger, completion: node.data.completion,
      writableGlobs: node.data.writableGlobs ?? ["**/*"],
      allowedDomains: node.data.allowedDomains ?? [],
      secretKeys: node.data.secretKeys ?? [],
      jailEnabled: node.data.jailEnabled ?? false,
      collapsed: node.data.collapsed, expandedWidth: node.data.expandedWidth, expandedHeight: node.data.expandedHeight,
      collapsedPositionX: node.data.collapsedPositionX, collapsedPositionY: node.data.collapsedPositionY,
      expansionMode: node.data.expansionMode, positionX: node.position.x, positionY: node.position.y,
      width: Number(node.width ?? node.style?.width ?? 520), height: Number(node.height ?? node.style?.height ?? 312),
    })),
  };
}

function findExpansionPosition(anchor: { x: number; y: number }, width: number, height: number, nodes: AgentFlowNode[], nodeId: string) {
  const gap = 24;
  const obstacles = nodes.filter((node) => node.id !== nodeId).map((node) => ({
    x: node.position.x,
    y: node.position.y,
    width: Number(node.width ?? node.style?.width ?? (node.data.collapsed ? 56 : 260)),
    height: Number(node.height ?? node.style?.height ?? (node.data.collapsed ? 56 : 130)),
  }));
  const preferred = { x: anchor.x - (width - 56) / 2, y: anchor.y - (height - 56) / 2 };
  const overlaps = (position: { x: number; y: number }) => obstacles.some((other) =>
    position.x < other.x + other.width + gap && position.x + width + gap > other.x &&
    position.y < other.y + other.height + gap && position.y + height + gap > other.y);
  if (!overlaps(preferred)) return preferred;

  const xs = new Set([preferred.x]);
  const ys = new Set([preferred.y]);
  obstacles.forEach((other) => {
    xs.add(other.x - width - gap);
    xs.add(other.x + other.width + gap);
    ys.add(other.y - height - gap);
    ys.add(other.y + other.height + gap);
  });
  const candidates = Array.from(xs).flatMap((x) => Array.from(ys).map((y) => ({ x, y })))
    .sort((left, right) => Math.hypot(left.x - preferred.x, left.y - preferred.y) - Math.hypot(right.x - preferred.x, right.y - preferred.y));
  return candidates.find((candidate) => !overlaps(candidate)) ?? preferred;
}

export default function App() {
  const [status, setStatus] = useState<SystemStatus | null>();
  const [connectionError, setConnectionError] = useState<string>();
  const [lastEvent, setLastEvent] = useState<EventEnvelope>();
  const [activeRun, setActiveRun] = useState<{ id: string; status: RunStatus; humanControl?: boolean }>();
  const [nodes, setNodes] = useState<AgentFlowNode[]>([]);
  const [edges, setEdges] = useState<Edge[]>([]);
  const [viewport, setViewport] = useState<Viewport>({ x: 0, y: 0, zoom: 1 });
  const [contextNode, setContextNode] = useState<{ id: string; terminalId?: string; x: number; y: number }>();
  const [contextEdge, setContextEdge] = useState<{ id: string; x: number; y: number }>();
  const [exiting, setExiting] = useState(false);
  const [shutdownArmed, setShutdownArmed] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [onboardingOpen, setOnboardingOpen] = useState(() => !hasSeenOnboarding());
  const [theme, setTheme] = useState<"light" | "dark">(() => {
    const stored = window.localStorage.getItem("orq.theme");
    if (stored === "light" || stored === "dark") return stored;
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  });
  const [historyRequest, setHistoryRequest] = useState<{ nodeId?: string }>();
  const [gitRequest, setGitRequest] = useState<{ repoPath?: string }>();
  const [fullscreenNodeId, setFullscreenNodeId] = useState<string>();
  const fullscreenContainerRef = useRef<HTMLDivElement>(null);
  const fullscreenContextValue = useMemo(() => ({ fullscreenNodeId, containerRef: fullscreenContainerRef, setFullscreenNodeId }), [fullscreenNodeId]);
  const [actionNotice, setActionNotice] = useState<{ text: string; error?: boolean }>();
  const [activeFlowId, setActiveFlowIdState] = useState(DEFAULT_FLOW_ID);
  const [flows, setFlows] = useState<FlowSummary[]>([]);
  const [creatingFlow, setCreatingFlow] = useState(false);
  const [newFlowName, setNewFlowName] = useState("");
  const [inspectorIds, setInspectorIds] = useState<string[]>([]);
  const [pinnedInspectorIds, setPinnedInspectorIds] = useState<string[]>([]);
  const hydrated = useRef(false);
  const copiedNodes = useRef<AgentFlowNode[]>([]);
  const runTotals = useRef(new Map<string, number>());
  const currentLayout = useMemo(() => serializeCanvasLayout(activeFlowId, nodes, edges, viewport), [activeFlowId, edges, nodes, viewport]);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    window.localStorage.setItem("orq.theme", theme);
  }, [theme]);

  const removeAgent = useCallback((id: string, terminalId?: string) => {
    setContextNode(undefined);
    setNodes((current) => current.filter((node) => node.id !== id));
    setEdges((current) => current.filter((edge) => edge.source !== id && edge.target !== id));
    setFullscreenNodeId((current) => current === id ? undefined : current);
    void terminateNodeSessions(id, terminalId).catch((error) => setActionNotice({ text: `Não foi possível remover a sessão: ${String(error)}`, error: true }));
  }, []);

  const updateProvider = useCallback((id: string, provider: Provider) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, provider } } : node));
  }, []);

  const updateLabel = useCallback((id: string, label: string) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, label } } : node));
  }, []);

  const updateContent = useCallback((id: string, content: string) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, content } } : node));
  }, []);

  const updateCwd = useCallback((id: string, cwd: string) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, cwd } } : node));
  }, []);

  const updateTrigger = useCallback((id: string, trigger: PromptTrigger) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, trigger } } : node));
  }, []);

  const updateTerminalState = useCallback((id: string, terminalId?: string, running = false) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, liveTerminalId: terminalId, terminalRunning: running } } : node));
  }, []);

  const updateAgentActivity = useCallback((id: string, activity: "working" | "question" | "finished" | undefined) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, activity } } : node));
  }, []);

  // 9.x: contador de disparos de relay numa janela de 60s — corta-circuito
  // pra um loop A→B→A→... de dois agentes com arestas de relay cruzadas
  // continuar respondendo um ao outro indefinidamente. Não é um contador de
  // ciclo do grafo (isso exigiria rastrear caminhos), só um limite bruto de
  // taxa: suficiente pra qualquer loop real se manifestar rápido e parar,
  // sem impedir um relay legítimo de disparar algumas vezes seguidas.
  const relayGuardRef = useRef<{ count: number; windowStart: number }>({ count: 0, windowStart: 0 });

  // `updateAgentReply` precisa ler `edges`/`nodes` sempre atuais (pra achar
  // arestas de relay e o terminal do agente-alvo), mas NÃO pode ter
  // `[edges, nodes]` como dependência do próprio `useCallback`: isso trocaria
  // sua referência a cada arrasto/criação/remoção de nó, e como esta função
  // é passada pra dentro de `data.onAssistantReply` em TODO node (inclusive
  // dentro do efeito de hidratação/reconexão do mount), uma referência nova
  // a cada mudança de `nodes` disparava aquele efeito de novo — recarregando
  // o canvas do último layout salvo em disco no meio de um arrasto (posição
  // "voltava"), ou antes do autosave (350ms) terminar ao adicionar um nó
  // (componente "sumia"). Refs espelhando o estado atual resolvem: a função
  // exposta fica estável, o conteúdo lido nunca fica desatualizado.
  const edgesRef = useRef(edges);
  edgesRef.current = edges;
  const nodesRef = useRef(nodes);
  nodesRef.current = nodes;

  const updateAgentReply = useCallback((id: string, text: string) => {
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, lastAssistantReply: text } } : node));
    const relayEdges = edgesRef.current.filter((edge) => edge.data?.kind === "relay" &&
      ((edge.data?.relayDirection ?? "sourceToTarget") === "sourceToTarget" ? edge.source === id : edge.target === id));
    if (relayEdges.length === 0) return;
    const now = Date.now();
    if (now - relayGuardRef.current.windowStart > 60_000) relayGuardRef.current = { count: 0, windowStart: now };
    for (const edge of relayEdges) {
      const instruction = (edge.data?.relayInstruction as string | undefined)?.trim();
      if (!instruction) continue;
      const targetId = (edge.data?.relayDirection ?? "sourceToTarget") === "sourceToTarget" ? edge.target : edge.source;
      const target = nodesRef.current.find((node) => node.id === targetId && node.type === "agent");
      if (!target?.data.liveTerminalId || !target.data.terminalRunning) continue;
      if (relayGuardRef.current.count >= 8) {
        setActionNotice({ text: "Relay pausado: muitos disparos automáticos em 1 minuto — possível loop entre agentes.", error: true });
        break;
      }
      relayGuardRef.current.count += 1;
      const terminalId = target.data.liveTerminalId;
      const message = `${instruction}\n\n${text}`;
      const encoder = new TextEncoder();
      void writePty(terminalId, encoder.encode(`\x1b[200~${message}\x1b[201~`))
        .then(() => new Promise((resolve) => window.setTimeout(resolve, 80)))
        .then(() => writePty(terminalId, encoder.encode("\r")));
    }
  }, []);

  const toggleCollapsed = useCallback((id: string, mode: ExpansionMode = "floating") => {
    setNodes((current) => current.map((node) => {
      if (node.id !== id) return node;
      if (!node.data.collapsed) {
        const width = Number(node.width ?? node.style?.width ?? (node.type === "agent" ? 520 : 260));
        const height = Number(node.height ?? node.style?.height ?? (node.type === "agent" ? 312 : 130));
        const position = node.data.collapsedPositionX === undefined ? node.position : { x: node.data.collapsedPositionX, y: node.data.collapsedPositionY ?? node.position.y };
        return { ...node, position, zIndex: 0, width: 56, height: 56, measured: { width: 56, height: 56 }, style: { ...node.style, width: 56, height: 56 }, data: { ...node.data, collapsed: true, expandedWidth: width, expandedHeight: height, collapsedPositionX: undefined, collapsedPositionY: undefined, expansionMode: undefined } };
      }
      const anchor = node.position;
      const position = mode === "spatial" ? findExpansionPosition(anchor, node.data.expandedWidth, node.data.expandedHeight, current, id) : anchor;
      return { ...node, position, zIndex: mode === "floating" ? 1000 : 0, width: node.data.expandedWidth, height: node.data.expandedHeight, measured: { width: node.data.expandedWidth, height: node.data.expandedHeight }, style: { ...node.style, width: node.data.expandedWidth, height: node.data.expandedHeight }, data: { ...node.data, collapsed: false, collapsedPositionX: anchor.x, collapsedPositionY: anchor.y, expansionMode: mode } };
    }));
  }, []);

  const duplicateNodes = useCallback((source: AgentFlowNode[]) => {
    if (source.length === 0) return;
    setContextNode(undefined);
    setNodes((current) => [
      ...current.map((node) => ({ ...node, selected: false })),
      ...source.map((node) => ({
        id: crypto.randomUUID(),
        type: node.type ?? "agent",
        position: { x: node.position.x + 40, y: node.position.y + 40 },
        style: { width: node.data.collapsed ? 56 : Number(node.width ?? node.style?.width ?? 520), height: node.data.collapsed ? 56 : Number(node.height ?? node.style?.height ?? 312) },
        selected: true,
        data: {
          label: `${node.data.label} cópia`,
          flowId: node.data.flowId,
          cwd: node.data.cwd,
          provider: node.data.provider,
          content: node.data.content,
          trigger: node.data.trigger,
          completion: node.data.completion,
          collapsed: node.data.collapsed,
          expandedWidth: node.data.expandedWidth,
          expandedHeight: node.data.expandedHeight,
          collapsedPositionX: undefined,
          collapsedPositionY: undefined,
          expansionMode: undefined,
          onDelete: removeAgent,
          onProviderChange: updateProvider,
          onLabelChange: updateLabel,
          onContentChange: updateContent,
          onTriggerChange: updateTrigger,
          onToggleCollapsed: toggleCollapsed,
          onTerminalStateChange: updateTerminalState,
          onActivityChange: updateAgentActivity,
          onAssistantReply: updateAgentReply,
        },
      })),
    ]);
  }, [removeAgent, toggleCollapsed, updateAgentActivity, updateAgentReply, updateContent, updateLabel, updateProvider, updateTerminalState, updateTrigger]);

  useEffect(() => {
    let cancelled = false;
    let dispose = () => {};
    void (async () => {
      try {
        dispose = await subscribeCoreEvents((event) => {
          if (!cancelled) setLastEvent(event);
        });
        const nextStatus = await connectCore();
        if (!cancelled) {
          setStatus(nextStatus);
          setConnectionError(undefined);
        }
        const selectedFlowId = await getActiveFlowId();
        const [sessions, layout, flowSummaries] = await Promise.all([
          listPtySessions(),
          loadCanvasLayout(selectedFlowId),
          listFlows(),
        ]);
        if (!cancelled) {
          setActiveFlowIdState(selectedFlowId);
          setFlows(flowSummaries);
          const activeSessions = sessions.filter((session) => session.state !== "exited" && session.flowId === selectedFlowId);
          if (layout) {
            const legacySessions = activeSessions.filter((session) => !session.nodeId);
            const originalNodes = layout.nodes.filter((node) => !node.id.startsWith("restored-"));
            const savedNodes = legacySessions.length > 0 && originalNodes.length > 0 ? originalNodes : layout.nodes;
            const usedTerminalIds = new Set<string>();
            const restored = savedNodes.map((node) => {
              const session = activeSessions.find((item) => item.nodeId === node.id) ?? (node.kind === "agent" ? legacySessions.shift() : undefined);
              if (session) usedTerminalIds.add(session.terminalId);
              return ({
              id: node.id,
              type: node.kind as NodeKind,
              position: { x: node.positionX, y: node.positionY },
              width: node.collapsed ? 56 : node.width,
              height: node.collapsed ? 56 : node.height,
              zIndex: node.expansionMode === "floating" ? 1000 : 0,
              style: { width: node.collapsed ? 56 : node.width, height: node.collapsed ? 56 : node.height },
              data: { label: node.label, flowId: selectedFlowId, cwd: node.cwd, writableGlobs: node.writableGlobs ?? ["**/*"], allowedDomains: node.allowedDomains ?? [], secretKeys: node.secretKeys ?? [], jailEnabled: node.jailEnabled ?? false, provider: node.providerId as Provider, content: node.content, trigger: node.trigger, completion: node.completion ?? { kind: "process_exit" }, collapsed: node.collapsed, expandedWidth: node.expandedWidth, expandedHeight: node.expandedHeight, collapsedPositionX: node.collapsedPositionX, collapsedPositionY: node.collapsedPositionY, expansionMode: node.expansionMode, session, liveTerminalId: session?.state === "running" ? session.terminalId : undefined, terminalRunning: session?.state === "running", onDelete: removeAgent, onProviderChange: updateProvider, onLabelChange: updateLabel, onContentChange: updateContent, onTriggerChange: updateTrigger, onToggleCollapsed: toggleCollapsed, onTerminalStateChange: updateTerminalState, onActivityChange: updateAgentActivity, onAssistantReply: updateAgentReply },
            });
            });
            // 9.1 fez todo nó "agent" sempre ter uma sessão PTY associada
            // (o shell pré-"Iniciar"), então qualquer sessão órfã/obsoleta
            // que o daemon ainda registre pro MESMO nodeId de um nó já
            // recuperado acima em `restored` não pode virar um segundo nó
            // "recuperado" com o mesmo id — isso quebrava `nodes.id` UNIQUE
            // no autosave e deixava o canvas com um nó fantasma duplicado,
            // travando a navegação. Filtra por id final, não só por
            // terminalId (que já é filtrado acima via `usedTerminalIds`).
            const restoredIds = new Set(restored.map((node) => node.id));
            const recovered = activeSessions.filter((session) => !usedTerminalIds.has(session.terminalId) && !restoredIds.has(session.nodeId || `restored-${session.terminalId}`)).map((session, index) => ({
              id: session.nodeId || `restored-${session.terminalId}`,
              type: "agent" as const,
              position: { x: 180 + index * 40, y: 120 + index * 40 },
              style: { width: 520, height: 312 },
              data: { label: session.state === "orphaned" ? `Sessão órfã ${index + 1}` : `Agente recuperado ${index + 1}`, flowId: selectedFlowId, cwd: session.cwd, provider: session.providerId === "custom" ? "shell" : session.providerId, content: "", completion: { kind: "process_exit" } as CompletionStrategyConfig, collapsed: false, expandedWidth: 520, expandedHeight: 312, session, liveTerminalId: session.state === "running" ? session.terminalId : undefined, terminalRunning: session.state === "running", onDelete: removeAgent, onProviderChange: updateProvider, onLabelChange: updateLabel, onContentChange: updateContent, onToggleCollapsed: toggleCollapsed, onTerminalStateChange: updateTerminalState, onActivityChange: updateAgentActivity, onAssistantReply: updateAgentReply },
            }));
            const seenIds = new Set<string>();
            const dedupedNodes = [...restored, ...recovered].filter((node) => seenIds.has(node.id) ? false : (seenIds.add(node.id), true));
            setNodes(dedupedNodes);
            setEdges(layout.edges.map((edge): Edge => { const kind = normalizeEdgeKind(edge.kind); return { id: edge.id, source: edge.source, target: edge.target, sourceHandle: edge.sourceHandle, targetHandle: edge.targetHandle, type: "default", data: { kind, directed: edge.directed, direction: edge.direction ?? (kind === "execution" ? "forward" : undefined), executionOrder: edge.executionOrder, supervisorRole: edge.supervisorRole, relayInstruction: edge.relayInstruction, relayDirection: edge.relayDirection }, ...edgePresentation(kind, edge.directed) }; }));
            setViewport(layout.viewport);
          } else {
            const seenSessionNodeIds = new Set<string>();
            const uniqueActiveSessions = activeSessions.filter((session) => {
              const id = session.nodeId || `restored-${session.terminalId}`;
              return seenSessionNodeIds.has(id) ? false : (seenSessionNodeIds.add(id), true);
            });
            setNodes(uniqueActiveSessions.map((session, index) => ({
              id: session.nodeId || `restored-${session.terminalId}`,
              type: "agent" as const,
              position: { x: 180 + index * 40, y: 120 + index * 40 },
              style: { width: 520, height: 312 },
              data: { label: session.state === "orphaned" ? `Sessão órfã ${index + 1}` : `Agente recuperado ${index + 1}`, flowId: selectedFlowId, cwd: session.cwd, provider: session.providerId === "custom" ? "shell" : session.providerId, content: "", completion: { kind: "process_exit" } as CompletionStrategyConfig, collapsed: false, expandedWidth: 520, expandedHeight: 312, session, liveTerminalId: session.state === "running" ? session.terminalId : undefined, terminalRunning: session.state === "running", onDelete: removeAgent, onProviderChange: updateProvider, onLabelChange: updateLabel, onContentChange: updateContent, onToggleCollapsed: toggleCollapsed, onTerminalStateChange: updateTerminalState, onActivityChange: updateAgentActivity, onAssistantReply: updateAgentReply },
            })));
          }
          hydrated.current = true;
        }
      } catch (error) {
        if (!cancelled) {
          setConnectionError(String(error));
          setStatus((current) => current ?? null);
        }
      }
    })();
    return () => {
      cancelled = true;
      dispose();
    };
  }, [removeAgent, toggleCollapsed, updateAgentActivity, updateAgentReply, updateContent, updateLabel, updateProvider, updateTerminalState, updateTrigger]);

  useEffect(() => {
    if (!hydrated.current || !status) return;
    const timeout = window.setTimeout(() => {
      void saveCanvasLayout(currentLayout);
    }, 350);
    return () => window.clearTimeout(timeout);
  }, [currentLayout, status]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const command = event.metaKey || event.ctrlKey;
      if (command && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setCommandPaletteOpen((open) => !open);
        return;
      }
      const target = event.target as HTMLElement | null;
      const typing = target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);
      if (!command && !typing && event.key === "?") {
        event.preventDefault();
        setShortcutsOpen((open) => !open);
        return;
      }
      if (command && event.key.toLowerCase() === "c") {
        const selected = nodes.filter((node) => node.selected);
        if (selected.length > 0) {
          event.preventDefault();
          copiedNodes.current = selected;
        }
      } else if (command && event.key.toLowerCase() === "v" && copiedNodes.current.length > 0) {
        event.preventDefault();
        duplicateNodes(copiedNodes.current);
      } else if (command && event.key.toLowerCase() === "d") {
        const selected = nodes.filter((node) => node.selected);
        if (selected.length > 0) {
          event.preventDefault();
          duplicateNodes(selected);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [duplicateNodes, nodes]);

  const statusLabel = status
    ? `Core + SQLite ${status.journalMode.toUpperCase()}`
    : status === null
      ? "Preview sem core"
      : "Conectando ao core";

  const updateEdge = useCallback((id: string, changes: { kind?: EdgeKind; directed?: boolean; direction?: ExecutionDirection; executionOrder?: number; supervisorRole?: "source" | "target"; relayInstruction?: string; relayDirection?: "sourceToTarget" | "targetToSource" }) => {
    setEdges((current) => current.map((edge) => {
      if (edge.id !== id) return edge;
      const nextKind = changes.kind ?? normalizeEdgeKind(String(edge.data?.kind ?? "execution"));
      const nextDirected = changes.directed ?? Boolean(edge.data?.directed);
      const nextDirection = nextKind === "execution" ? changes.direction ?? edge.data?.direction as ExecutionDirection | undefined ?? "forward" : undefined;
      const nextOrder = nextKind === "execution" ? changes.executionOrder ?? (typeof edge.data?.executionOrder === "number" ? edge.data.executionOrder : Math.max(0, ...current.filter((item) => item.id !== id && item.data?.kind === "execution").map((item) => Number(item.data?.executionOrder) || 0)) + 1) : undefined;
      const nextSupervisorRole = nextKind === "supervision" ? changes.supervisorRole ?? edge.data?.supervisorRole as "source" | "target" | undefined : undefined;
      const nextRelayInstruction = nextKind === "relay" ? changes.relayInstruction ?? edge.data?.relayInstruction as string | undefined : undefined;
      const nextRelayDirection = nextKind === "relay" ? changes.relayDirection ?? edge.data?.relayDirection as "sourceToTarget" | "targetToSource" | undefined ?? "sourceToTarget" : undefined;
      return { ...edge, data: { ...edge.data, kind: nextKind, directed: nextDirected, direction: nextDirection, executionOrder: nextOrder, supervisorRole: nextSupervisorRole, relayInstruction: nextRelayInstruction, relayDirection: nextRelayDirection }, ...edgePresentation(nextKind, nextDirected) };
    }));
  }, []);
  const displayNodes = useMemo(() => {
    const agents = new Map(nodes.filter((node) => node.type === "agent").map((node) => [node.id, { id: node.id, label: node.data.label, provider: node.data.provider }]));
    return nodes.map((node) => {
      const associates = unifiedAssociates(node.id, nodes, edges);
      if (node.type === "agent") {
        const linkedFolder = nodes.find((candidate) => associates.has(candidate.id) && candidate.type === "folder" && candidate.data.content.trim());
        // Pasta vinculada com jail habilitado (9.x): o agente só pode
        // enxergar essa pasta — ver `sandbox::build_profile` no core.
        // Contexto automático (9.x): identidade/regra/artefato/contexto/
        // pasta vinculados, enviado uma vez ao iniciar o agente de verdade
        // (ver `TerminalPane.tsx`'s `sendContextBundle`) sem precisar de um
        // nó de prompt manual.
        const contextBundle = resolveAgentContextBundle(node.id, nodes, edges);
        return linkedFolder || contextBundle
          ? { ...node, data: { ...node.data, cwd: linkedFolder?.data.content.trim() ?? node.data.cwd, jailRoot: linkedFolder?.data.jailEnabled ? linkedFolder.data.content.trim() : undefined, contextBundle } }
          : node;
      }
      if (node.type === "ide") return { ...node, data: { ...node.data, theme } };
      const linkedAgents = Array.from(new Map(Array.from(associates).flatMap((id) => {
        const agent = agents.get(id);
        return agent ? [[id, agent] as const] : [];
      })).values());
      return { ...node, data: { ...node.data, linkedAgents } };
    });
  }, [edges, nodes, theme]);

  const runImmediatePrompt = useCallback(async (promptId: string, agentId: string) => {
    try {
      const prompt = resolvePrompt(promptId, agentId, nodes, edges).text;
      const agent = nodes.find((node) => node.id === agentId && node.type === "agent");
      if (!agent?.data.liveTerminalId || !agent.data.terminalRunning) throw new Error("Inicie o terminal do agente antes de disparar o prompt.");
      const normalized = prompt.replace(/\r\n?/g, "\n");
      window.dispatchEvent(new CustomEvent("orq:terminal-input", {
        detail: { terminalId: agent.data.liveTerminalId, text: normalized },
      }));
      const encoder = new TextEncoder();
      await writePty(agent.data.liveTerminalId, encoder.encode(`\x1b[200~${normalized}\x1b[201~`));
      await new Promise((resolve) => window.setTimeout(resolve, 80));
      await writePty(agent.data.liveTerminalId, encoder.encode("\r"));
      await recordManualPrompt(promptId, agentId, agent.data.liveTerminalId, normalized);
      setActionNotice({ text: `Prompt enviado para ${agent.data.label}.` });
    } catch (error) {
      setActionNotice({ text: String(error instanceof Error ? error.message : error), error: true });
    }
  }, [edges, nodes]);

  const executionOrderErrors = useMemo(() => {
    const result = new Map<string, string>();
    const executionEdges = edges.filter((edge) => edge.data?.kind === "execution");
    const counts = new Map<number, number>();
    executionEdges.forEach((edge) => {
      const order = Number(edge.data?.executionOrder);
      if (!Number.isInteger(order) || order < 1) result.set(edge.id, "Defina uma ordem de execução positiva");
      else counts.set(order, (counts.get(order) ?? 0) + 1);
    });
    executionEdges.forEach((edge) => {
      const order = Number(edge.data?.executionOrder);
      if ((counts.get(order) ?? 0) > 1) result.set(edge.id, `Ordem ${order} duplicada`);
    });
    const maximum = Math.max(0, ...counts.keys());
    const missing = Array.from({ length: maximum }, (_, index) => index + 1).filter((order) => !counts.has(order));
    if (missing.length > 0) executionEdges.forEach((edge) => { if (!result.has(edge.id)) result.set(edge.id, `Sequência com lacunas: faltam ${missing.join(", ")}`); });
    return result;
  }, [edges]);

  const displayEdges = useMemo(() => edges.map((edge) => {
    const source = nodes.find((node) => node.id === edge.source);
    const target = nodes.find((node) => node.id === edge.target);
    const prompt = source?.type === "prompt" || source?.type === "condition" ? source : target?.type === "prompt" || target?.type === "condition" ? target : undefined;
    const agent = source?.type === "agent" ? source : target?.type === "agent" ? target : undefined;
    const orderError = executionOrderErrors.get(edge.id);
    if (!prompt || !agent) return { ...edge, type: "orq", data: { ...edge.data, orderError } };
    const reason = !prompt.data.content.trim() ? "Defina o conteúdo do Prompt" : !agent.data.terminalRunning ? "Inicie o terminal do agente" : undefined;
    return { ...edge, type: "orq", data: { ...edge.data, orderError, canPlay: true, playDisabledReason: reason, onPlay: () => runImmediatePrompt(prompt.id, agent.id) } };
  }), [edges, executionOrderErrors, nodes, runImmediatePrompt]);

  const addNode = useCallback((kind: NodeKind) => {
    const width = kind === "agent" || kind === "ide" ? 520 : 260;
    const height = kind === "agent" || kind === "ide" ? 312 : kind === "prompt" || kind === "condition" ? 170 : 140;
    setNodes((current) => [
      ...current,
      {
        id: crypto.randomUUID(),
        type: kind,
        position: { x: (window.innerWidth / 2 - viewport.x) / viewport.zoom - width / 2 + current.length * 12, y: ((window.innerHeight - 72) / 2 - viewport.y) / viewport.zoom - height / 2 + current.length * 12 },
        style: { width, height },
        data: { label: `${nodeLabels[kind]} ${current.filter((node) => node.type === kind).length + 1}`, flowId: activeFlowId, cwd: status?.workspaceDir ?? "", provider: "shell", content: kind === "folder" ? status?.workspaceDir ?? "" : "", trigger: kind === "prompt" ? { mode: "manual" } : kind === "condition" ? { mode: "terminal_completion" } : undefined, completion: kind === "agent" ? { kind: "process_exit" } : undefined, collapsed: false, expandedWidth: width, expandedHeight: height, collapsedPositionX: undefined, collapsedPositionY: undefined, expansionMode: undefined, onDelete: removeAgent, onProviderChange: updateProvider, onLabelChange: updateLabel, onContentChange: updateContent, onTriggerChange: updateTrigger, onToggleCollapsed: toggleCollapsed, onTerminalStateChange: updateTerminalState, onActivityChange: updateAgentActivity, onAssistantReply: updateAgentReply },
      },
    ]);
    setPaletteOpen(false);
  }, [activeFlowId, removeAgent, status?.workspaceDir, toggleCollapsed, updateAgentActivity, updateAgentReply, updateContent, updateLabel, updateProvider, updateTerminalState, updateTrigger, viewport]);

  const contextMenuNode = contextNode ? nodes.find((node) => node.id === contextNode.id) : undefined;
  const contextMenuEdge = contextEdge ? edges.find((edge) => edge.id === contextEdge.id) : undefined;
  const openInspector = useCallback((id: string) => {
    setInspectorIds((current) => [...current.filter((item) => pinnedInspectorIds.includes(item) && item !== id), id]);
  }, [pinnedInspectorIds]);
  const closeInspector = useCallback((id: string) => {
    setInspectorIds((current) => current.filter((item) => item !== id));
    setPinnedInspectorIds((current) => current.filter((item) => item !== id));
  }, []);
  const toggleInspectorPin = useCallback((id: string) => {
    setPinnedInspectorIds((current) => current.includes(id) ? current.filter((item) => item !== id) : [...current, id]);
  }, []);
  const saveInspectorNode = useCallback((id: string, changes: { label: string; content: string; cwd: string; writableGlobs: string[]; allowedDomains: string[]; secretKeys: string[]; jailEnabled?: boolean; provider: Provider; completion?: CompletionStrategyConfig }) => {
    updateLabel(id, changes.label);
    updateContent(id, changes.content);
    updateCwd(id, changes.cwd);
    updateProvider(id, changes.provider);
    setNodes((current) => current.map((node) => node.id === id ? { ...node, data: { ...node.data, completion: changes.completion, writableGlobs: changes.writableGlobs, allowedDomains: changes.allowedDomains, secretKeys: changes.secretKeys, jailEnabled: changes.jailEnabled ?? node.data.jailEnabled } } : node));
  }, [updateContent, updateCwd, updateLabel, updateProvider]);

  const exportFlow = useCallback(async () => {
    try {
      const path = await exportCanvasLayout(currentLayout);
      if (path) setActionNotice({ text: `Fluxo exportado para ${path}` });
    } catch (error) {
      setActionNotice({ text: String(error), error: true });
    }
  }, [currentLayout]);
  const importFlow = useCallback(async () => {
    try {
      const imported = await importCanvasLayout(activeFlowId);
      if (imported) window.location.reload();
    } catch (error) {
      setActionNotice({ text: String(error), error: true });
    }
  }, [activeFlowId]);
  const switchFlow = useCallback(async (flowId: string) => {
    if (flowId === activeFlowId) return;
    try {
      await saveCanvasLayout(currentLayout);
      await setActiveFlowId(flowId);
      window.location.reload();
    } catch (error) {
      setActionNotice({ text: String(error), error: true });
    }
  }, [activeFlowId, currentLayout]);
  const submitNewFlow = useCallback(async () => {
    const name = newFlowName.trim();
    if (!name) return;
    try {
      await saveCanvasLayout(currentLayout);
      await createFlow(name);
      window.location.reload();
    } catch (error) {
      setActionNotice({ text: String(error), error: true });
    }
  }, [currentLayout, newFlowName]);
  const hasRunningTerminal = nodes.some((node) => node.data.terminalRunning);
  const executionEdges = edges.filter((edge) => edge.data?.kind === "execution");
  const [startingRun, setStartingRun] = useState(false);
  const startRun = useCallback(async () => {
    try {
      if (executionOrderErrors.size > 0) throw new Error("Corrija a ordem das conexões de execução antes de iniciar.");
      const prepared: PreparedExecutionStep[] = executionEdges.map((edge) => {
        const candidates = [displayNodes.find((node) => node.id === edge.source), displayNodes.find((node) => node.id === edge.target)].filter(Boolean) as AgentFlowNode[];
        const agent = candidates.find((node) => node.type === "agent");
        const prompt = candidates.find((node) => node.type === "prompt" || node.type === "condition");
        if (!agent) throw new Error(`Conexão de execução sem agente: ${edge.id}`);
        if (!prompt) throw new Error(`Conexão de execução sem prompt: ${edge.id}`);
        if (!agent.data.liveTerminalId) throw new Error(`Inicie o terminal de ${agent.data.label} antes de executar.`);
        const conditionSource = prompt.type === "condition" ? displayNodes.find((node) => node.type === "agent" && edges.some((candidate) => candidate.data?.kind !== "execution" && candidate.source === node.id && candidate.target === prompt.id)) : undefined;
        const supervisorAgent = resolveSupervisorAgent(agent.id, displayNodes, edges);
        const supervisorCommand = supervisorAgent ? programForProvider(supervisorAgent.data.provider) : undefined;
        return {
          edgeId: edge.id,
          promptId: prompt.id,
          nodeId: agent.id,
          terminalId: agent.data.liveTerminalId,
          cwd: agent.data.cwd,
          writableGlobs: agent.data.writableGlobs ?? ["**/*"],
          prompt: resolvePrompt(prompt.id, agent.id, displayNodes, edges).text,
          transcriptPath: agent.data.session?.transcriptPath,
          completion: edges.some((candidate) => candidate.data?.kind !== "execution" && candidate.source === agent.id && displayNodes.find((node) => node.id === candidate.target)?.type === "condition") && (agent.data.completion?.kind ?? "process_exit") === "process_exit" ? { kind: "idle_timeout", quietMs: 2_500 } : agent.data.completion ?? { kind: "process_exit" },
          trigger: prompt.type === "condition" ? { mode: "terminal_completion", afterAgentId: conditionSource!.id } : prompt.data.trigger ?? { mode: "manual" },
          supervisor: supervisorCommand ? { program: supervisorCommand.program, args: supervisorCommand.args, verificationCommands: [] } : undefined,
        };
      });
      if (prepared.length === 0) throw new Error("Adicione ao menos uma conexão de execução numerada.");
      setStartingRun(true);
      await saveCanvasLayout(currentLayout);
      const started = await startExecutionRun(currentLayout, prepared);
      runTotals.current.set(started.run.id, executionEdges.length);
      setActiveRun({ id: started.run.id, status: started.run.status as RunStatus });
      if (started.firstStep) {
        setNodes((current) => current.map((node) => node.id === started.firstStep?.nodeId ? { ...node, data: { ...node.data, executionRunId: started.run.id, executionStatus: "running", executionStep: started.firstStep.index, executionTotalSteps: executionEdges.length } } : node));
      }
      setActionNotice({ text: started.firstStep ? `Run iniciado · etapa ${started.firstStep.index} enviada.` : "Run iniciado · aguardando o gatilho da primeira etapa." });
    } catch (error) {
      setActionNotice({ text: String(error instanceof Error ? error.message : error), error: true });
    } finally {
      setStartingRun(false);
    }
  }, [currentLayout, displayNodes, edges, executionEdges, executionOrderErrors]);
  const flowOptions = flows.some((flow) => flow.id === activeFlowId) ? flows : [{ id: activeFlowId, name: activeFlowId === DEFAULT_FLOW_ID ? "Fluxo principal" : activeFlowId, schemaVersion: 1, nodeCount: nodes.length, updatedAt: "" }, ...flows];

  const commandPaletteActions: PaletteAction[] = useMemo(() => [
    ...(Object.keys(nodeLabels) as NodeKind[]).map((kind) => ({
      id: `add-${kind}`,
      label: `Adicionar ${nodeLabels[kind]}`,
      hint: "Componente",
      disabled: !status,
      run: () => addNode(kind),
    })),
    { id: "run", label: "Executar fluxo", disabled: !status || startingRun || executionEdges.length === 0, run: () => void startRun() },
    { id: "history", label: "Abrir Histórico", disabled: !status, run: () => setHistoryRequest({}) },
    { id: "git", label: "Abrir Git", disabled: !status, run: () => setGitRequest({}) },
    { id: "import", label: "Importar fluxo", disabled: !status || hasRunningTerminal, run: () => void importFlow() },
    { id: "export", label: "Exportar fluxo", disabled: !status, run: () => void exportFlow() },
    { id: "shortcuts", label: "Ver atalhos de teclado", run: () => setShortcutsOpen(true) },
    { id: "onboarding", label: "Ver introdução do app", run: () => setOnboardingOpen(true) },
    { id: "theme", label: theme === "dark" ? "Alternar para tema claro" : "Alternar para tema escuro", run: () => setTheme((current) => current === "dark" ? "light" : "dark") },
  ], [addNode, executionEdges.length, exportFlow, hasRunningTerminal, importFlow, startRun, startingRun, status, theme]);

  return (
    <FullscreenTerminalContext.Provider value={fullscreenContextValue}>
    <main className="app-shell antialiased">
      <header className="topbar">
        <div>
          <span className="eyebrow">ORQ / LOCAL</span>
          <h1>Orquestrador de agentes</h1>
        </div>
        <div className="topbar-actions">
          <div className="flow-switcher">{creatingFlow ? <input value={newFlowName} onChange={(event) => setNewFlowName(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") void submitNewFlow(); if (event.key === "Escape") { setCreatingFlow(false); setNewFlowName(""); } }} onBlur={() => { if (!newFlowName.trim()) setCreatingFlow(false); }} placeholder="Nome do novo fluxo" autoFocus /> : <select value={activeFlowId} onChange={(event) => void switchFlow(event.target.value)} title="Fluxo ativo">{flowOptions.map((flow) => <option key={flow.id} value={flow.id}>{flow.name} · {flow.nodeCount}</option>)}</select>}<button onClick={() => { setCreatingFlow((value) => !value); setNewFlowName(""); }} title="Criar fluxo">{creatingFlow ? "×" : "+"}</button></div>
          <div className="flow-file-actions"><button onClick={() => void importFlow()} disabled={!status || hasRunningTerminal} title={hasRunningTerminal ? "Encerre os terminais antes de substituir o fluxo" : "Importar fluxo JSON versionado"}>Importar</button><button onClick={() => void exportFlow()} disabled={!status} title="Exportar o fluxo atual como JSON">Exportar</button></div>
          <button onClick={() => void startRun()} disabled={!status || startingRun || executionEdges.length === 0} title={executionEdges.length === 0 ? "Crie conexões de execução numeradas" : "Validar o fluxo e iniciar a execução sequencial"}>{startingRun ? "Iniciando…" : "Executar"}</button>
          {activeRun && !["done", "failed", "aborted"].includes(activeRun.status) && <div className="run-controls" aria-label="Controles do run">
            {activeRun.status === "running" ? <button onClick={() => void pauseExecutionRun(activeRun.id)}>Pausar</button> : <button onClick={() => void resumeExecutionRun(activeRun.id)}>Retomar</button>}
            <button onClick={() => void takeControlExecutionRun(activeRun.id)} disabled={Boolean(activeRun.humanControl)} title="Congelar a orquestração e usar o terminal manualmente">Assumir controle</button>
            <button className="danger" onClick={() => void abortExecutionRun(activeRun.id)} title="Abortar o run e encerrar o terminal da etapa ativa">Abortar</button>
          </div>}
          <button className="history-button" disabled={!status} onClick={() => setHistoryRequest({})} title="Ver a timeline de execuções, com diffs por passo">Histórico</button>
          <button className="history-button" disabled={!status} onClick={() => { const focused = nodes.find((node) => node.id === inspectorIds[0]); const repoPath = focused?.type === "folder" ? focused.data.content.trim() : focused?.type === "agent" ? focused.data.cwd.trim() : undefined; setGitRequest({ repoPath }); }} title="Commits, branches, push e PRs no repositório real">Git</button>
          <button className="shortcuts-toggle" onClick={() => setTheme((current) => current === "dark" ? "light" : "dark")} title={theme === "dark" ? "Tema claro" : "Tema escuro"}>{theme === "dark" ? "☾" : "☀"}</button>
          <button className="shortcuts-toggle" onClick={() => setShortcutsOpen(true)} title="Atalhos de teclado (?)">?</button>
          <div className="status" title={connectionError}><span data-ready={Boolean(status)} /> {connectionError && status ? "Core conectado · restauração falhou" : statusLabel}</div>
          <button className={`shutdown-button${shutdownArmed ? " shutdown-button--armed" : ""}`} disabled={!status || exiting} onClick={() => { if (!shutdownArmed) { setShutdownArmed(true); return; } setExiting(true); void exitAndShutdown(); }} title="Clique duas vezes para fechar os agentes, encerrar o daemon e sair">{exiting ? "Encerrando…" : shutdownArmed ? "Confirmar encerramento" : "Sair e encerrar agentes"}</button>
        </div>
      </header>
      <section className="canvas" aria-label="Canvas do fluxo">
        <ReactFlow nodes={displayNodes} edges={displayEdges} nodeTypes={nodeTypes} edgeTypes={edgeTypes} connectionMode={ConnectionMode.Loose} onNodesChange={(changes) => setNodes((current) => applyNodeChanges(changes, current))} onEdgesChange={(changes) => setEdges((current) => applyEdgeChanges(changes, current))} onConnect={(connection) => { if (!connection.source || !connection.target) return; const kind = classifyEdge(connection.source, connection.target, nodes); setEdges((current) => { const executionOrder = kind === "execution" ? Math.max(0, ...current.filter((edge) => edge.data?.kind === "execution").map((edge) => Number(edge.data?.executionOrder) || 0)) + 1 : undefined; return addEdge({ ...connection, id: crypto.randomUUID(), type: "orq", data: { kind, directed: false, direction: kind === "execution" ? "forward" : undefined, executionOrder }, ...edgePresentation(kind, false) }, current); }); }} onNodesDelete={(deleted) => deleted.forEach((node) => { closeInspector(node.id); setEdges((current) => current.filter((edge) => edge.source !== node.id && edge.target !== node.id)); void terminateNodeSessions(node.id, node.data.session?.terminalId); })} onNodeClick={(_event, node) => openInspector(node.id)} onNodeContextMenu={(event, node) => { event.preventDefault(); setContextEdge(undefined); setContextNode({ id: node.id, terminalId: node.data.session?.terminalId, x: event.clientX, y: event.clientY }); }} onEdgeContextMenu={(event, edge) => { event.preventDefault(); setContextNode(undefined); setContextEdge({ id: edge.id, x: event.clientX, y: event.clientY }); }} onEdgeDoubleClick={(_event, edge) => { const persisted = edges.find((item) => item.id === edge.id); updateEdge(edge.id, { directed: !Boolean(persisted?.data?.directed) }); }} onPaneClick={() => { setContextNode(undefined); setContextEdge(undefined); }} deleteKeyCode={["Backspace", "Delete"]} viewport={viewport} onViewportChange={setViewport} minZoom={0.001} maxZoom={16}>
          <Background variant={BackgroundVariant.Dots} gap={24} size={1.5} color={theme === "dark" ? "#453f35" : "#c9c2b3"} />
          <Controls position="bottom-left" />
        </ReactFlow>
        {inspectorIds.length > 0 && <aside className="inspector-stack" aria-label="Inspectores abertos">{inspectorIds.flatMap((id) => { const node = nodes.find((candidate) => candidate.id === id); return node ? [<NodeInspector key={id} node={node} nodes={nodes} edges={edges} pinned={pinnedInspectorIds.includes(id)} onPin={() => toggleInspectorPin(id)} onClose={() => closeInspector(id)} onSave={(changes) => saveInspectorNode(id, changes)} onOpenHistory={(nodeId) => setHistoryRequest({ nodeId })} />] : []; })}</aside>}
        {actionNotice && <div className="action-notice" data-error={Boolean(actionNotice.error)} role="status">{actionNotice.text}</div>}
        <aside className="edge-legend" aria-label="Legenda das conexões"><span><i className="edge-sample edge-sample--execution" />Execução</span><span><i className="edge-sample edge-sample--supervision" />Supervisão</span><span><i className="edge-sample edge-sample--context" />Contexto</span><span><i className="edge-sample edge-sample--relay" />Relay</span><small>Duplo clique: linha ↔ seta</small></aside>
        {contextNode && <div className="node-context-menu" style={{ left: contextNode.x, top: contextNode.y }}>{contextMenuNode?.data.collapsed ? <><button onClick={() => { toggleCollapsed(contextNode.id, "floating"); setContextNode(undefined); }}>Abrir como card flutuante</button><button onClick={() => { toggleCollapsed(contextNode.id, "spatial"); setContextNode(undefined); }}>Expandir no espaço livre</button></> : <button onClick={() => { toggleCollapsed(contextNode.id); setContextNode(undefined); }}>Minimizar componente</button>}<button onClick={() => { const node = nodes.find((item) => item.id === contextNode.id); if (node) duplicateNodes([node]); }}>Duplicar</button><button onClick={() => removeAgent(contextNode.id, contextNode.terminalId)}>Excluir componente</button></div>}
        {contextEdge && <div className="node-context-menu edge-context-menu" style={{ left: contextEdge.x, top: contextEdge.y }}>
          <strong>Tipo da conexão</strong>
          {(["execution", "supervision", "context", "relay"] as EdgeKind[]).map((kind) => <button key={kind} data-active={contextMenuEdge?.data?.kind === kind} onClick={() => updateEdge(contextEdge.id, { kind })}>{kind === "execution" ? "Execução — sólida" : kind === "supervision" ? "Supervisão — tracejada" : kind === "relay" ? "Relay — traço-ponto" : "Contexto — pontilhada"}</button>)}
          {contextMenuEdge?.data?.kind === "execution" && <>
            <strong>Sentido operacional</strong>
            <div className="edge-direction-options">{(["forward", "reverse", "bidirectional", "loop"] as ExecutionDirection[]).map((direction) => <button key={direction} data-active={contextMenuEdge.data?.direction === direction} onClick={() => updateEdge(contextEdge.id, { direction })}>{direction === "forward" ? "Frente →" : direction === "reverse" ? "Trás ←" : direction === "bidirectional" ? "Ida e volta ↔" : "Loop ⟳"}</button>)}</div>
            <label className="edge-order-input">Ordem no fluxo<input type="number" min={1} value={Number(contextMenuEdge.data?.executionOrder) || 1} onChange={(event) => updateEdge(contextEdge.id, { executionOrder: Math.max(1, Number(event.target.value) || 1) })} /></label>
          </>}
          {contextMenuEdge?.data?.kind === "supervision" && <>
            <strong>Quem supervisiona</strong>
            <div className="edge-direction-options">
              <button data-active={contextMenuEdge.data?.supervisorRole === "source"} onClick={() => updateEdge(contextEdge.id, { supervisorRole: "source" })}>Nó de origem supervisiona</button>
              <button data-active={contextMenuEdge.data?.supervisorRole === "target"} onClick={() => updateEdge(contextEdge.id, { supervisorRole: "target" })}>Nó de destino supervisiona</button>
            </div>
          </>}
          {contextMenuEdge?.data?.kind === "relay" && <>
            <strong>Relay automático</strong>
            <div className="edge-direction-options">
              <button data-active={(contextMenuEdge.data?.relayDirection ?? "sourceToTarget") === "sourceToTarget"} onClick={() => updateEdge(contextEdge.id, { relayDirection: "sourceToTarget" })}>Origem → destino</button>
              <button data-active={contextMenuEdge.data?.relayDirection === "targetToSource"} onClick={() => updateEdge(contextEdge.id, { relayDirection: "targetToSource" })}>Destino → origem</button>
            </div>
            <label className="edge-relay-instruction">Instrução <small>disparada automaticamente sempre que o agente de origem termina uma resposta</small><textarea value={(contextMenuEdge.data?.relayInstruction as string | undefined) ?? ""} onChange={(event) => updateEdge(contextEdge.id, { relayInstruction: event.target.value })} placeholder="Ex.: revise tudo que sair do outro agente" /></label>
          </>}
          <button onClick={() => updateEdge(contextEdge.id, { directed: !Boolean(contextMenuEdge?.data?.directed) })}>Alternar linha / seta visual</button>
          <button className="danger" onClick={() => { setEdges((current) => current.filter((edge) => edge.id !== contextEdge.id)); setContextEdge(undefined); }}>Excluir conexão</button>
        </div>}
        {nodes.length > 0 && <div className="canvas-palette"><button className="canvas-add-agent" onClick={() => setPaletteOpen((open) => !open)} disabled={!status}>+ Componente</button>{paletteOpen && <div className="node-palette">{(Object.keys(nodeLabels) as NodeKind[]).map((kind) => <button key={kind} onClick={() => addNode(kind)}><span><NodeKindIcon kind={kind} size={13} /></span>{nodeLabels[kind]}</button>)}</div>}</div>}
        {nodes.length === 0 && <div className="empty-state">
          <span className="empty-icon">+</span>
          <h2>Seu fluxo começa aqui</h2>
          <p>{status ? `${status.eventCount} eventos persistidos${lastEvent ? ` · push: ${lastEvent.kind}` : ""}.` : connectionError ? `Falha ao conectar: ${connectionError}` : "Abra pelo Tauri para conectar ao core local."}</p>
          <button onClick={() => addNode("agent")} disabled={!status} title={status ? "Criar um nó com PTY local" : "Aguardando o core local"}>Adicionar agente</button>
        </div>}
      </section>
      {historyRequest && <HistoryPanel onClose={() => setHistoryRequest(undefined)} initialNodeId={historyRequest.nodeId} />}
      {gitRequest && <GitPanel nodes={nodes} initialRepoPath={gitRequest.repoPath} onClose={() => setGitRequest(undefined)} />}
      {commandPaletteOpen && <CommandPalette actions={commandPaletteActions} onClose={() => setCommandPaletteOpen(false)} />}
      {shortcutsOpen && <ShortcutsHelp onClose={() => setShortcutsOpen(false)} />}
      {onboardingOpen && <Onboarding onClose={() => setOnboardingOpen(false)} />}
    </main>
    <FullscreenTerminalOverlay agents={nodes.filter((node) => node.type === "agent")} ideNodes={nodes.filter((node) => node.type === "ide")} />
    </FullscreenTerminalContext.Provider>
  );
}
