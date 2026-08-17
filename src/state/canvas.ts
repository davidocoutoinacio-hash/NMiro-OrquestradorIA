import { invoke } from "@tauri-apps/api/core";
import type { PromptTrigger } from "../canvas/AgentNode";
import type { CompletionStrategyConfig } from "../terminal/api";

export const DEFAULT_FLOW_ID = "default";

export interface FlowSummary {
  id: string;
  name: string;
  schemaVersion: number;
  nodeCount: number;
  updatedAt: string;
}

export interface CanvasLayout {
  schemaVersion: 1;
  flowId: string;
  viewport: { x: number; y: number; zoom: number };
  edges: Array<{
    id: string;
    source: string;
    target: string;
    sourceHandle?: string | null;
    targetHandle?: string | null;
    kind: string;
    directed?: boolean;
    direction?: "forward" | "reverse" | "bidirectional" | "loop";
    executionOrder?: number;
    /** Só tem efeito em arestas "supervision" (9.x) — ver `App.tsx`'s
        `updateEdge`/`startRun`. */
    supervisorRole?: "source" | "target";
    /** Só tem efeito em arestas "relay" (9.x): instrução livre aplicada
        automaticamente sempre que o agente de origem (conforme
        `relayDirection`) termina uma resposta — ver `App.tsx`'s efeito de
        relay. */
    relayInstruction?: string;
    relayDirection?: "sourceToTarget" | "targetToSource";
  }>;
  nodes: Array<{
    id: string;
    kind: string;
    label: string;
    cwd: string;
    writableGlobs?: string[];
    allowedDomains?: string[];
    secretKeys?: string[];
    providerId: string;
    content: string;
    trigger?: PromptTrigger;
    completion?: CompletionStrategyConfig;
    collapsed: boolean;
    expandedWidth: number;
    expandedHeight: number;
    collapsedPositionX?: number;
    collapsedPositionY?: number;
    expansionMode?: "floating" | "spatial";
    /** Só tem efeito em nós "folder" (9.x) — ver `NodeInspector.tsx`. */
    jailEnabled?: boolean;
    positionX: number;
    positionY: number;
    width: number;
    height: number;
  }>;
}

export function loadCanvasLayout(flowId = DEFAULT_FLOW_ID) {
  return invoke<CanvasLayout | null>("load_canvas_layout", { flowId });
}

export function saveCanvasLayout(layout: CanvasLayout) {
  return invoke<void>("save_canvas_layout", { layout });
}

export function exportCanvasLayout(layout: CanvasLayout) {
  return invoke<string | null>("export_canvas_layout", { layout });
}

export function importCanvasLayout(flowId: string) {
  return invoke<CanvasLayout | null>("import_canvas_layout", { flowId });
}

export function listFlows() { return invoke<FlowSummary[]>("list_flows"); }
export function getActiveFlowId() { return invoke<string>("get_active_flow_id"); }
export function setActiveFlowId(flowId: string) { return invoke<void>("set_active_flow_id", { flowId }); }
export function createFlow(name: string) { return invoke<CanvasLayout>("create_flow", { name }); }
export function renameFlow(flowId: string, name: string) { return invoke<void>("rename_flow", { flowId, name }); }
