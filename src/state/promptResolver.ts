import type { Edge } from "@xyflow/react";
import type { AgentFlowNode, NodeKind } from "../canvas/AgentNode";

const sectionLabels: Partial<Record<NodeKind, string>> = {
  identity: "Identidade",
  rule: "Regra",
  artifact: "Artefato",
  context: "Contexto",
  folder: "Pasta de trabalho",
  prompt: "Prompt",
  condition: "Condição de execução",
};

export interface ResolvedPrompt {
  text: string;
  variables: string[];
  unresolvedVariables: string[];
  estimatedTokens: number;
  includedNodeIds: string[];
}

export function unifiedAssociates(nodeId: string, nodes: AgentFlowNode[], edges: Edge[]) {
  const nodeKinds = new Map(nodes.map((node) => [node.id, node.type]));
  const result = new Set<string>();
  const visitedUnifiers = new Set<string>();
  const queue: string[] = [];
  const neighbors = (id: string) => edges.flatMap((edge) => edge.source === id ? [edge.target] : edge.target === id ? [edge.source] : []);
  neighbors(nodeId).forEach((neighbor) => {
    result.add(neighbor);
    if (nodeKinds.get(neighbor) === "unifier") queue.push(neighbor);
  });
  if (nodeKinds.get(nodeId) === "unifier") queue.push(nodeId);
  while (queue.length > 0) {
    const unifierId = queue.shift()!;
    if (visitedUnifiers.has(unifierId)) continue;
    visitedUnifiers.add(unifierId);
    neighbors(unifierId).forEach((neighbor) => {
      if (neighbor !== nodeId) result.add(neighbor);
      if (nodeKinds.get(neighbor) === "unifier" && !visitedUnifiers.has(neighbor)) queue.push(neighbor);
    });
  }
  visitedUnifiers.forEach((id) => { if (id !== nodeId) result.add(id); });
  return result;
}

function extractVariables(text: string) {
  return Array.from(new Set(Array.from(text.matchAll(/{{\s*([\w.-]+)\s*}}/g), (match) => match[1])));
}

const AUTO_CONTEXT_KINDS: NodeKind[] = ["identity", "rule", "artifact", "context", "folder"];

/** 9.x: bundle automático de contexto vinculado a um agente — mesma
    varredura de `unifiedAssociates` usada por `resolvePrompt`, mas sem
    depender de um nó de prompt (não exige `promptId`, nunca lança) e restrito
    a identidade/regra/artefato/contexto/pasta (exclui prompt/condition, que
    continuam disparados manualmente). `undefined` quando nada relevante está
    vinculado — o chamador não deve mandar uma mensagem vazia. */
export function resolveAgentContextBundle(agentId: string, nodes: AgentFlowNode[], edges: Edge[]): string | undefined {
  const associates = unifiedAssociates(agentId, nodes, edges);
  const sections = AUTO_CONTEXT_KINDS.flatMap((kind) => nodes
    .filter((node) => associates.has(node.id) && node.type === kind && node.data.content.trim())
    .map((node) => `## ${sectionLabels[kind]}: ${node.data.label}\n${node.data.content.trim()}`));
  return sections.length > 0 ? sections.join("\n\n") : undefined;
}

export function resolvePrompt(promptId: string, agentId: string | undefined, nodes: AgentFlowNode[], edges: Edge[], values: Record<string, string> = {}): ResolvedPrompt {
  const promptNode = nodes.find((node) => node.id === promptId && (node.type === "prompt" || node.type === "condition"));
  if (!promptNode?.data.content.trim()) throw new Error("Defina o conteúdo do Prompt antes de executar.");
  const included = new Set([promptId, ...(agentId ? [agentId] : []), ...unifiedAssociates(promptId, nodes, edges), ...(agentId ? unifiedAssociates(agentId, nodes, edges) : [])]);
  const order: NodeKind[] = ["identity", "rule", "artifact", "context", "folder", "prompt", "condition"];
  const sections = order.flatMap((kind) => nodes
    .filter((node) => included.has(node.id) && node.type === kind && node.data.content.trim())
    .map((node) => `## ${sectionLabels[kind]}: ${node.data.label}\n${node.data.content.trim()}`));
  const unresolvedText = sections.join("\n\n");
  const variables = extractVariables(unresolvedText);
  const unresolvedVariables = variables.filter((name) => values[name] === undefined);
  const text = unresolvedText.replace(/{{\s*([\w.-]+)\s*}}/g, (original, name: string) => values[name] ?? original);
  return {
    text,
    variables,
    unresolvedVariables,
    estimatedTokens: Math.max(1, Math.ceil(text.length / 4)),
    includedNodeIds: Array.from(included),
  };
}
