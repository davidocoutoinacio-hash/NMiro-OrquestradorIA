import { BaseEdge, EdgeLabelRenderer, getBezierPath, type Edge, type EdgeProps } from "@xyflow/react";
import { useState } from "react";

export type OrqEdgeData = {
  kind?: string;
  directed?: boolean;
  direction?: "forward" | "reverse" | "bidirectional" | "loop";
  executionOrder?: number;
  orderError?: string;
  canPlay?: boolean;
  playDisabledReason?: string;
  onPlay?: () => Promise<void>;
  /** 9.5: qual ponta supervisiona qual numa aresta "supervision" — ver menu
      de contexto da aresta em `App.tsx`. */
  supervisorRole?: "source" | "target";
};
export type OrqEdgeModel = Edge<OrqEdgeData, "orq">;

export function OrqEdge({ id, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, markerEnd, style, data }: EdgeProps<OrqEdgeModel>) {
  const [path, labelX, labelY] = getBezierPath({ sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition });
  const [running, setRunning] = useState(false);
  const showOrder = data?.kind === "execution" && Boolean(data.executionOrder);
  const showSupervisorBadge = data?.kind === "supervision" && Boolean(data.supervisorRole);
  return <>
    <BaseEdge id={id} path={path} markerEnd={markerEnd} style={style} />
    {(data?.canPlay || showOrder || showSupervisorBadge) && <EdgeLabelRenderer><div className="edge-label-group nodrag nopan" style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }}>
      {showOrder && <span className={`edge-order${data?.orderError ? " edge-order--invalid" : ""}`} title={data?.orderError || `Ordem ${data?.executionOrder}`}><b>{data?.executionOrder}</b><small>{data?.direction === "reverse" ? "←" : data?.direction === "bidirectional" ? "↔" : data?.direction === "loop" ? "⟳" : "→"}</small></span>}
      {showSupervisorBadge && <span className="edge-supervisor-badge" title={data?.supervisorRole === "source" ? "Nó de origem supervisiona o de destino" : "Nó de destino supervisiona o de origem"}><b>S</b><small>{data?.supervisorRole === "source" ? "→" : "←"}</small></span>}
      {data?.canPlay && <button className="edge-play" disabled={running || Boolean(data.playDisabledReason)} title={data.playDisabledReason || "Executar este prompt agora"} onClick={() => { if (!data.onPlay) return; setRunning(true); void data.onPlay().finally(() => setRunning(false)); }} aria-label="Executar prompt no agente vinculado">{running ? "…" : "▶"}</button>}
    </div></EdgeLabelRenderer>}
  </>;
}
