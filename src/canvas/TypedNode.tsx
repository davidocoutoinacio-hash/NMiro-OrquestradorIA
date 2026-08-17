import { NodeResizer, type NodeProps } from "@xyflow/react";
import { useState } from "react";
import type { AgentFlowNode, NodeKind, PromptTriggerMode } from "./AgentNode";
import { NodeKindIcon } from "./NodeKindIcon";
import { NodeHandles } from "./NodeHandles";
import { ProviderIcon } from "../terminal/ProviderIcon";

const meta: Record<NodeKind, { fallback: string }> = {
  agent: { fallback: "Agente" }, identity: { fallback: "Identidade" }, prompt: { fallback: "Prompt" },
  condition: { fallback: "Condição" },
  rule: { fallback: "Regra" }, artifact: { fallback: "Artefato" }, context: { fallback: "Contexto" },
  supervisor: { fallback: "Supervisor" }, gate: { fallback: "Gate" }, command: { fallback: "Comando" }, folder: { fallback: "Pasta" }, unifier: { fallback: "Unificador" }, ide: { fallback: "IDE" },
};

export function TypedNode({ id, type, data, selected }: NodeProps<AgentFlowNode>) {
  const kind = type as NodeKind;
  const presentation = meta[kind];
  const linkedNames = data.linkedAgents?.map((agent) => agent.label) ?? [];
  const tooltip = linkedNames.length > 0 ? `${data.label} (${linkedNames.join(", ")})` : data.label;
  const [triggerOpen, setTriggerOpen] = useState(false);
  const trigger = data.trigger ?? { mode: "manual" as const };
  if (data.collapsed) {
    return (
      <article className={`typed-node-collapsed collapsed-with-tooltip typed-node--${kind}${selected ? " typed-node--selected" : ""}`} data-tooltip={`${tooltip} · duplo clique: abrir flutuante`} onDoubleClick={() => data.onToggleCollapsed?.(id, "floating")}>
        <NodeHandles />
        <span className="collapsed-node-button"><NodeKindIcon kind={kind} size={19} /></span>
      </article>
    );
  }
  return (
    <article className={`typed-node typed-node--${kind}${data.expansionMode === "floating" ? " node-floating" : ""}${selected ? " typed-node--selected" : ""}`}>
      <NodeResizer minWidth={88} minHeight={kind === "prompt" || kind === "condition" ? 88 : 64} isVisible={selected} lineClassName="typed-resize-line" handleClassName="typed-resize-handle" />
      <NodeHandles />
      <span className="typed-node-icon"><NodeKindIcon kind={kind} size={17} /></span>
      <div className="typed-node-content">
        <span className="typed-node-kind">{presentation.fallback}</span>
        <strong className="typed-node-title"><span className="typed-node-title-label">{data.label}</span>{data.linkedAgents?.length === 1 && <span className="linked-agent-name">({data.linkedAgents[0].label})</span>}{data.linkedAgents && data.linkedAgents.length > 1 && <span className="linked-agent-icons" aria-label={`Agentes vinculados: ${linkedNames.join(", ")}`}>{data.linkedAgents.map((agent, index) => <span key={`${agent.label}-${index}`} className="linked-agent-icon provider-icon" title={agent.label}><ProviderIcon provider={agent.provider} size={14} /></span>)}</span>}</strong>
        {kind === "folder" ? <input className="folder-path nodrag" value={data.content} onChange={(event) => data.onContentChange?.(id, event.target.value)} onKeyDown={(event) => event.stopPropagation()} placeholder="/caminho/da/pasta" aria-label="Caminho da pasta" /> : kind === "prompt" || kind === "condition" ? <textarea className="prompt-inline nodrag nowheel" value={data.content} onChange={(event) => data.onContentChange?.(id, event.target.value)} onKeyDown={(event) => event.stopPropagation()} placeholder={kind === "condition" ? "Ex.: revise o trabalho concluído…" : "Escreva o prompt…"} aria-label={kind === "condition" ? "Tarefa disparada pela condição" : "Conteúdo do prompt"} /> : data.content && <p>{data.content}</p>}
      </div>
      <div className="typed-node-actions nodrag">{kind === "prompt" && <button className={`prompt-trigger-button${trigger.mode !== "manual" ? " is-configured" : ""}`} onClick={(event) => { event.stopPropagation(); setTriggerOpen((open) => !open); }} title="Configurar disparo do prompt">◷</button>}<button className="typed-node-collapse" onClick={(event) => { event.stopPropagation(); data.onToggleCollapsed?.(id); }} title="Minimizar componente">−</button></div>
      {kind === "prompt" && triggerOpen && <div className="prompt-trigger-panel nodrag nowheel" onDoubleClick={(event) => event.stopPropagation()}>
        <div><strong>Disparo do prompt</strong><button onClick={() => setTriggerOpen(false)} aria-label="Fechar">×</button></div>
        <label>Quando<select value={trigger.mode} onChange={(event) => data.onTriggerChange?.(id, { mode: event.target.value as PromptTriggerMode })}><option value="manual">Somente manual</option><option value="delay">Após um tempo</option><option value="hierarchy">Na ordem hierárquica</option><option value="terminal_completion">Quando outro agente terminar</option></select></label>
        {trigger.mode === "delay" && <label>Atraso em segundos<input type="number" min={1} value={Math.max(1, Math.round((trigger.delayMs ?? 1000) / 1000))} onChange={(event) => data.onTriggerChange?.(id, { ...trigger, delayMs: Math.max(1, Number(event.target.value)) * 1000 })} /></label>}
        {trigger.mode === "hierarchy" && <label>Ordem de execução<input type="number" min={1} value={trigger.executionOrder ?? 1} onChange={(event) => data.onTriggerChange?.(id, { ...trigger, executionOrder: Math.max(1, Number(event.target.value)) })} /></label>}
        {trigger.mode === "terminal_completion" && <label>Após o agente<select value={trigger.afterAgentId ?? ""} onChange={(event) => data.onTriggerChange?.(id, { ...trigger, afterAgentId: event.target.value })}><option value="">Selecione…</option>{data.linkedAgents?.map((agent) => <option key={agent.id} value={agent.id}>{agent.label}</option>)}</select></label>}
        {trigger.mode !== "manual" && <small>Aplicado pelo motor de execução do M3. O botão ▶ permanece manual.</small>}
      </div>}
    </article>
  );
}
