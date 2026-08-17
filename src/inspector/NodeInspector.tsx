import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Edge } from "@xyflow/react";
import type { AgentFlowNode, NodeKind } from "../canvas/AgentNode";
import type { CompletionStrategyConfig, Provider } from "../terminal/api";
import { resolvePrompt, unifiedAssociates } from "../state/promptResolver";
import { setNodeSecret, deleteNodeSecret, jailSupported, writePty } from "../terminal/api";
import { NodeHistoryTab } from "../history/NodeHistoryTab";

const kindLabels: Record<NodeKind, string> = {
  agent: "Agente", identity: "Identidade", prompt: "Prompt", rule: "Regra",
  condition: "Condição",
  artifact: "Artefato", context: "Contexto", supervisor: "Supervisor", gate: "Gate",
  command: "Comando", folder: "Pasta", unifier: "Unificador", ide: "IDE",
};

type InspectorTab = "edit" | "history" | "connections";

interface NodeInspectorProps {
  node: AgentFlowNode;
  nodes: AgentFlowNode[];
  edges: Edge[];
  pinned: boolean;
  onPin: () => void;
  onClose: () => void;
  onSave: (changes: { label: string; content: string; cwd: string; writableGlobs: string[]; allowedDomains: string[]; secretKeys: string[]; jailEnabled?: boolean; provider: Provider; completion?: CompletionStrategyConfig }) => void;
  onOpenHistory: (nodeId: string) => void;
}

export function NodeInspector({ node, nodes, edges, pinned, onPin, onClose, onSave, onOpenHistory }: NodeInspectorProps) {
  const [tab, setTab] = useState<InspectorTab>("edit");
  const [label, setLabel] = useState(node.data.label);
  const [content, setContent] = useState(node.data.content);
  const [cwd, setCwd] = useState(node.data.cwd);
  const [writableGlobs, setWritableGlobs] = useState((node.data.writableGlobs ?? ["**/*"]).join("\n"));
  const [allowedDomains, setAllowedDomains] = useState((node.data.allowedDomains ?? []).join("\n"));
  const [secretKeys, setSecretKeys] = useState(node.data.secretKeys ?? []);
  const [jailEnabled, setJailEnabled] = useState(node.data.jailEnabled ?? false);
  const [jailAvailable, setJailAvailable] = useState(false);
  const [newSecretKey, setNewSecretKey] = useState("");
  const [newSecretValue, setNewSecretValue] = useState("");
  const [savingSecret, setSavingSecret] = useState(false);
  const [provider, setProvider] = useState(node.data.provider);
  const [completion, setCompletion] = useState<CompletionStrategyConfig>(node.data.completion ?? { kind: "process_exit" });
  const [saved, setSaved] = useState(false);
  const [minimized, setMinimized] = useState(true);
  const [variableValues, setVariableValues] = useState<Record<string, string>>({});
  const kind = (node.type ?? "agent") as NodeKind;

  useEffect(() => {
    setLabel(node.data.label);
    setContent(node.data.content);
    setCwd(node.data.cwd);
    setWritableGlobs((node.data.writableGlobs ?? ["**/*"]).join("\n"));
    setAllowedDomains((node.data.allowedDomains ?? []).join("\n"));
    setSecretKeys(node.data.secretKeys ?? []);
    setJailEnabled(node.data.jailEnabled ?? false);
    setProvider(node.data.provider);
    setCompletion(node.data.completion ?? { kind: "process_exit" });
  }, [node.id, node.data.completion, node.data.content, node.data.cwd, node.data.label, node.data.provider, node.data.writableGlobs, node.data.allowedDomains, node.data.secretKeys, node.data.jailEnabled]);

  useEffect(() => {
    void jailSupported().then(setJailAvailable);
  }, []);

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      } else if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
        event.preventDefault();
        onSave({ label, content, cwd, writableGlobs: parseGlobs(writableGlobs), allowedDomains: parseDomains(allowedDomains), secretKeys, jailEnabled, provider, completion });
        setSaved(true);
        window.setTimeout(() => setSaved(false), 1200);
      }
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [completion, content, cwd, label, onClose, onSave, provider, writableGlobs, allowedDomains, secretKeys, jailEnabled]);

  const addSecret = async () => {
    const key = newSecretKey.trim();
    if (!key || !newSecretValue) return;
    setSavingSecret(true);
    try {
      await setNodeSecret(node.id, key, newSecretValue);
      const nextKeys = secretKeys.includes(key) ? secretKeys : [...secretKeys, key];
      setSecretKeys(nextKeys);
      setNewSecretKey("");
      setNewSecretValue("");
      onSave({ label, content, cwd, writableGlobs: parseGlobs(writableGlobs), allowedDomains: parseDomains(allowedDomains), secretKeys: nextKeys, jailEnabled, provider, completion });
    } finally {
      setSavingSecret(false);
    }
  };

  const removeSecret = async (key: string) => {
    await deleteNodeSecret(node.id, key);
    const nextKeys = secretKeys.filter((existing) => existing !== key);
    setSecretKeys(nextKeys);
    onSave({ label, content, cwd, writableGlobs: parseGlobs(writableGlobs), allowedDomains: parseDomains(allowedDomains), secretKeys: nextKeys, jailEnabled, provider, completion });
  };

  const [generateStatus, setGenerateStatus] = useState<string | undefined>(undefined);
  const linkedRunningAgent = useMemo(() => {
    if (kind !== "artifact") return undefined;
    const associated = unifiedAssociates(node.id, nodes, edges);
    return nodes.find((candidate) => associated.has(candidate.id) && candidate.type === "agent" && candidate.data.terminalRunning && candidate.data.liveTerminalId);
  }, [edges, kind, node.id, nodes]);

  const generateViaAgent = async () => {
    if (!linkedRunningAgent?.data.liveTerminalId) return;
    const instruction = `Gere o conteúdo do artefato "${label}". Responda apenas com o conteúdo final, sem comentários extras — vou colar sua resposta direto no campo de conteúdo deste artefato.`;
    const encoder = new TextEncoder();
    await writePty(linkedRunningAgent.data.liveTerminalId, encoder.encode(`\x1b[200~${instruction}\x1b[201~`));
    await new Promise((resolve) => window.setTimeout(resolve, 80));
    await writePty(linkedRunningAgent.data.liveTerminalId, encoder.encode("\r"));
    setGenerateStatus(`Instrução enviada para ${linkedRunningAgent.data.label} — quando a resposta chegar no terminal dele, cole o conteúdo final aqui.`);
    window.setTimeout(() => setGenerateStatus(undefined), 8_000);
  };

  // 9.4 (fast-follow): última resposta capturada automaticamente do agente
  // vinculado (mesmo canal `onAssistantReply` que alimenta o relay, 9.6) —
  // só mostra "Aceitar" quando difere do conteúdo atual, pra não repetir a
  // sugestão depois que o usuário já aceitou. Aceitar só preenche o campo
  // (não salva sozinho) — o usuário ainda revisa e clica Salvar.
  const pendingReply = linkedRunningAgent?.data.lastAssistantReply?.trim();
  const showAcceptReply = Boolean(pendingReply && pendingReply !== content.trim());

  const connections = useMemo(() => edges.flatMap((edge) => {
    if (edge.source !== node.id && edge.target !== node.id) return [];
    const peerId = edge.source === node.id ? edge.target : edge.source;
    const peer = nodes.find((candidate) => candidate.id === peerId);
    return [{ edge, peer, direction: edge.source === node.id ? "Saída" : "Entrada" }];
  }), [edges, node.id, nodes]);

  const promptPreview = useMemo(() => {
    if (kind !== "prompt") return undefined;
    const previewNodes = nodes.map((candidate) => candidate.id === node.id ? { ...candidate, data: { ...candidate.data, label, content } } : candidate);
    const associated = unifiedAssociates(node.id, previewNodes, edges);
    const agent = previewNodes.find((candidate) => associated.has(candidate.id) && candidate.type === "agent");
    try {
      return resolvePrompt(node.id, agent?.id, previewNodes, edges, variableValues);
    } catch {
      return undefined;
    }
  }, [content, edges, kind, label, node.id, nodes, variableValues]);

  const highlightedPreview = useMemo(() => {
    if (!promptPreview) return [];
    return promptPreview.text.split(/({{\s*[\w.-]+\s*}})/g).filter(Boolean);
  }, [promptPreview]);

  const save = () => {
    onSave({ label, content, cwd, writableGlobs: parseGlobs(writableGlobs), allowedDomains: parseDomains(allowedDomains), secretKeys, jailEnabled, provider, completion });
    setSaved(true);
    window.setTimeout(() => setSaved(false), 1200);
  };

  const selectDirectory = async (target: "cwd" | "content") => {
    const current = target === "cwd" ? cwd : content;
    const selected = await invoke<string | null>("select_workspace_directory", { initialPath: current || undefined });
    if (!selected) return;
    if (target === "cwd") setCwd(selected);
    else setContent(selected);
  };

  return (
    <section className={`node-inspector${minimized ? " node-inspector--minimized" : ""}`} aria-label={`Inspector de ${node.data.label}`}>
      <header className="node-inspector-header">
        <div><small>{kindLabels[kind]}</small><strong>{node.data.label}</strong></div>
        <div className="node-inspector-actions">
          <button className={pinned ? "is-pinned" : ""} onClick={onPin} title={pinned ? "Desafixar card" : "Fixar para comparar"}>⌖</button>
          <button onClick={() => setMinimized((value) => !value)} title={minimized ? "Restaurar inspector" : "Minimizar inspector"}>{minimized ? "□" : "−"}</button>
          <button onClick={onClose} title="Fechar inspector (Esc)">×</button>
        </div>
      </header>
      {!minimized && <><nav className="node-inspector-tabs" aria-label="Abas do inspector">
        <button data-active={tab === "edit"} onClick={() => setTab("edit")}>Editar</button>
        <button data-active={tab === "history"} onClick={() => setTab("history")}>Histórico</button>
        <button data-active={tab === "connections"} onClick={() => setTab("connections")}>Conexões <span>{connections.length}</span></button>
      </nav>
      <div className="node-inspector-body">
        {tab === "edit" && <div className="inspector-form">
          <label>Nome<input value={label} onChange={(event) => setLabel(event.target.value)} /></label>
          {kind === "agent" && <>
            <label>CLI<select value={provider} onChange={(event) => setProvider(event.target.value as Provider)}><option value="shell">Shell</option><option value="codex">Codex</option><option value="claude">Claude</option><option value="gemini">Gemini</option><option value="aider">Aider</option><option value="grok">Grok Build</option><option value="kimi">Kimi Code</option><option value="opencode">OpenCode</option><option value="glm">GLM via OpenCode</option><option value="deepseek">DeepSeek via OpenCode</option></select></label>
            <label>Pasta de trabalho<div className="native-path-field"><input value={cwd} onChange={(event) => setCwd(event.target.value)} /><button type="button" onClick={() => void selectDirectory("cwd")} title="Selecionar no Explorer/Finder">Escolher…</button></div></label>
            <label>Arquivos graváveis <small>um glob por linha</small><textarea value={writableGlobs} onChange={(event) => setWritableGlobs(event.target.value)} placeholder={"src/**\ntests/**"} /></label>
            <label>Domínios de rede permitidos <small>um por linha · vazio = sem restrição</small><textarea value={allowedDomains} onChange={(event) => setAllowedDomains(event.target.value)} placeholder={"api.anthropic.com\n*.github.com"} /></label>
            <div className="inspector-secrets">
              <label>Segredos <small>valor fica só no keychain do SO — nunca no arquivo do fluxo</small></label>
              {secretKeys.length > 0 && <ul className="inspector-secrets-list">
                {secretKeys.map((key) => <li key={key}><code>{key}</code><button type="button" onClick={() => void removeSecret(key)} title="Remover (apaga do keychain)">×</button></li>)}
              </ul>}
              <div className="inspector-secret-add">
                <input value={newSecretKey} onChange={(event) => setNewSecretKey(event.target.value)} placeholder="NOME_DA_VARIÁVEL" />
                <input type="password" value={newSecretValue} onChange={(event) => setNewSecretValue(event.target.value)} placeholder="valor" autoComplete="off" />
                <button type="button" onClick={() => void addSecret()} disabled={savingSecret || !newSecretKey.trim() || !newSecretValue}>{savingSecret ? "Salvando…" : "Adicionar"}</button>
              </div>
            </div>
            <label>Detecção de término<select value={completion.kind} onChange={(event) => { const kind = event.target.value as CompletionStrategyConfig["kind"]; setCompletion(kind === "sentinel" ? { kind, stepId: node.id } : kind === "prompt_regex" ? { kind, pattern: "[$#>]\\s*$" } : kind === "idle_timeout" ? { kind, quietMs: 30_000 } : { kind: "process_exit" }); }}><option value="process_exit">ProcessExit — recomendado</option><option value="sentinel">Sentinel</option><option value="prompt_regex">PromptRegex</option><option value="idle_timeout">IdleTimeout — inferido</option></select></label>
            {completion.kind === "sentinel" && <label>ID esperado do passo<input value={completion.stepId} onChange={(event) => setCompletion({ ...completion, stepId: event.target.value })} /></label>}
            {completion.kind === "prompt_regex" && <label>Regex do prompt<input value={completion.pattern} onChange={(event) => setCompletion({ ...completion, pattern: event.target.value })} /></label>}
            {completion.kind === "idle_timeout" && <><label>Quietude conjunta (ms)<input type="number" min={1_000} step={1_000} value={completion.quietMs} onChange={(event) => setCompletion({ ...completion, quietMs: Math.max(1_000, Number(event.target.value) || 1_000) })} /></label><div className="completion-inferred-warning"><strong>Término inferido</strong><span>Só conclui quando terminal e filesystem ficam quietos pelo mesmo período.</span></div></>}
          </>}
          {kind !== "agent" && <label>{kind === "folder" ? "Caminho" : "Conteúdo"}{kind === "folder" ? <div className="native-path-field"><input value={content} onChange={(event) => setContent(event.target.value)} /><button type="button" onClick={() => void selectDirectory("content")} title="Selecionar no Explorer/Finder">Escolher…</button></div> : <textarea value={content} onChange={(event) => setContent(event.target.value)} placeholder={`Conteúdo de ${kindLabels[kind].toLowerCase()}`} />}</label>}
          {kind === "artifact" && <div className="inspector-artifact-generate">
            <button type="button" onClick={() => void generateViaAgent()} disabled={!linkedRunningAgent} title={linkedRunningAgent ? `Pede pra ${linkedRunningAgent.data.label} gerar este conteúdo` : "Vincule e inicie um agente pra gerar via IA"}>Gerar via IA</button>
            {generateStatus && <small>{generateStatus}</small>}
          </div>}
          {kind === "artifact" && showAcceptReply && pendingReply && <div className="inspector-artifact-accept">
            <strong>Resposta de {linkedRunningAgent?.data.label}</strong>
            <p>{pendingReply.length > 320 ? `${pendingReply.slice(0, 320)}…` : pendingReply}</p>
            <button type="button" onClick={() => setContent(pendingReply)}>Aceitar como conteúdo</button>
          </div>}
          {kind === "folder" && jailAvailable && <label className="inspector-jail-toggle"><input type="checkbox" checked={jailEnabled} onChange={(event) => setJailEnabled(event.target.checked)} /> Jail <small>experimental, só macOS — trava leitura/escrita do agente vinculado fora desta pasta a nível de kernel; confirme que o agente ainda inicia antes de confiar (alguns CLIs baseados em Node ainda não são compatíveis).</small></label>}
          {kind === "folder" && !jailAvailable && <p className="inspector-jail-unavailable"><small>Jail real (sandbox-exec) não disponível nesta plataforma — só macOS por enquanto.</small></p>}
          {kind === "prompt" && promptPreview && <div className="prompt-preview-panel">
            <div className="prompt-preview-heading"><strong>Preview resolvido</strong><span>≈ {promptPreview.estimatedTokens} tokens</span></div>
            {promptPreview.variables.length > 0 && <div className="prompt-variables"><small>Variáveis</small>{promptPreview.variables.map((name) => <label key={name}><code>{`{{${name}}}`}</code><input value={variableValues[name] ?? ""} onChange={(event) => setVariableValues((current) => ({ ...current, [name]: event.target.value }))} placeholder="valor para preview" /></label>)}</div>}
            <pre className="prompt-resolved-text">{highlightedPreview.map((part, index) => /^{{/.test(part) ? <mark key={`${part}-${index}`}>{part}</mark> : part)}</pre>
            <small>{promptPreview.includedNodeIds.length} componentes incluídos{promptPreview.unresolvedVariables.length > 0 ? ` · ${promptPreview.unresolvedVariables.length} variáveis sem valor` : " · todas as variáveis resolvidas"}</small>
          </div>}
          <div className="inspector-save-row"><small>⌘/Ctrl + Enter</small><button onClick={save}>{saved ? "Salvo" : "Salvar"}</button></div>
        </div>}
        {tab === "history" && <NodeHistoryTab nodeId={node.id} onOpenFullHistory={() => onOpenHistory(node.id)} />}
        {tab === "connections" && <div className="inspector-connections">
          {connections.length === 0 ? <div className="inspector-empty"><strong>Sem conexões</strong><p>Arraste de qualquer um dos quatro pontos do componente para criar um vínculo.</p></div> : connections.map(({ edge, peer, direction }) => <div key={edge.id} className="inspector-connection-row"><span data-kind={String(edge.data?.kind ?? "execution")} /><div><strong>{peer?.data.label ?? "Componente removido"}</strong><small>{direction} · {String(edge.data?.kind ?? "execution")}</small></div></div>)}
        </div>}
      </div></>}
    </section>
  );
}

function parseGlobs(value: string) {
  const globs = value.split("\n").map((item) => item.trim()).filter(Boolean);
  return globs.length > 0 ? globs : ["**/*"];
}

function parseDomains(value: string) {
  // Diferente de `parseGlobs`: lista vazia É o valor válido "sem restrição"
  // (ver `proxy::DomainAllowlist::new` no core), não um placeholder a
  // substituir por um coringa.
  return value.split("\n").map((item) => item.trim()).filter(Boolean);
}
