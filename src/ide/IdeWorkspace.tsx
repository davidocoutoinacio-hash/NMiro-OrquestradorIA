import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import Editor from "@monaco-editor/react";
import { ensureMonacoConfigured } from "./monacoSetup";
import { FileTree, type FileClipboard } from "./FileTree";
import {
  readFile, readFileBase64, writeFile, languageForPath, imageMimeForPath,
  codeServerInstalled, codeServerEmbedOpen, codeServerEmbedBounds, codeServerEmbedSetVisible, codeServerEmbedClose,
  createFile, createDirectory, renameEntry, deleteEntry, copyEntry,
  type EmbedBounds,
} from "./api";
import { TerminalPane } from "../terminal/TerminalPane";
import { usePersistentState } from "../hooks/usePersistentState";

const SIDEBAR_MIN_WIDTH = 140;
const SIDEBAR_MAX_WIDTH = 480;
const SIDEBAR_COLLAPSED_WIDTH = 28;
const TERMINAL_MIN_HEIGHT = 120;
const TERMINAL_MAX_HEIGHT = 640;

ensureMonacoConfigured();

// Reancorar o webview embutido do code-server é uma chamada de IPC + uma
// operação nativa barata (não um resize de PTY com repaint de CLI do outro
// lado), então pode acompanhar o gesto de perto — mesmo espírito do
// throttle de resize do PTY em `TerminalPane`, só que com uma janela menor
// porque aqui "atrasado" se vê como o VS Code descolado do card durante um
// arraste.
const CODESERVER_BOUNDS_THROTTLE_MS = 50;

interface IdeWorkspaceProps {
  nodeId: string;
  root: string;
  onRootChange: (root: string) => void;
  theme: "light" | "dark";
  /** Nó minimizado (10.x) — esconde o webview embutido do code-server sem
      destruí-lo nem parar o processo, mesma ideia de um terminal de agente
      minimizado continuar rodando. */
  collapsed?: boolean;
}

/** Conteúdo real da IDE (10.x) — árvore + editor, sem moldura própria.
    Usado dentro de `IdeNode.tsx`, no card inline e reparentado por portal
    pra tela cheia, exatamente como `TerminalPane` já é usado por
    `AgentNode.tsx`. */
export function IdeWorkspace({ nodeId, root, onRootChange, theme, collapsed }: IdeWorkspaceProps) {
  const [terminalOpen, setTerminalOpen] = useState(false);
  const [selectedPath, setSelectedPath] = useState<string>();
  const [content, setContent] = useState("");
  const [savedContent, setSavedContent] = useState("");
  const [imageSrc, setImageSrc] = useState<string>();
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string>();
  const [saving, setSaving] = useState(false);
  const [codeServerAvailable, setCodeServerAvailable] = useState<boolean>();
  const [codeServerBusy, setCodeServerBusy] = useState(false);
  const [codeServerRunning, setCodeServerRunning] = useState(false);
  const [ideMode, setIdeMode] = useState<"monaco" | "codeserver">("monaco");
  const codeServerHostRef = useRef<HTMLDivElement>(null);
  const [sidebarWidth, setSidebarWidth] = useState(200);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [terminalHeight, setTerminalHeight] = useState(220);
  // Diagnóstico temporário (bug de tamanho/posição do webview embutido
  // ainda sendo isolado): mostra os bounds calculados no frontend por cima
  // do placeholder, pra comparar contra o retângulo branco real na tela sem
  // depender de medir pixel por pixel numa captura de tela.
  const [debugBounds, setDebugBounds] = useState<EmbedBounds>();
  const [clipboard, setClipboard] = useState<FileClipboard>();
  const [treeRefresh, setTreeRefresh] = useState(0);
  const bumpTree = () => setTreeRefresh((value) => value + 1);
  const [editorFontSize, setEditorFontSize] = usePersistentState("orq:ideEditorFontSize", 12);
  const [wordWrap, setWordWrap] = usePersistentState("orq:ideWordWrap", true);
  // Terminais desta IDE (10.x): lista de sufixos de sessão próprios do nó,
  // nunca colide com sessão de agente nenhuma pelo mesmo motivo do
  // `${nodeId}-terminal` original — cada id vira `${nodeId}-terminal-${id}`.
  const [terminals, setTerminals] = useState<string[]>(["1"]);
  const [activeTerminalId, setActiveTerminalId] = useState("1");
  const [splitTerminalId, setSplitTerminalId] = useState<string>();
  const nextTerminalSeqRef = useRef(2);

  const addTerminal = () => {
    const id = String(nextTerminalSeqRef.current++);
    setTerminals((current) => [...current, id]);
    setActiveTerminalId(id);
  };

  const closeTerminal = (id: string) => {
    if (terminals.length <= 1) return;
    setTerminals((current) => current.filter((terminalId) => terminalId !== id));
    if (activeTerminalId === id) setActiveTerminalId((current) => terminals.find((terminalId) => terminalId !== id) ?? current);
    if (splitTerminalId === id) setSplitTerminalId(undefined);
  };

  const toggleSplit = () => {
    if (splitTerminalId) { setSplitTerminalId(undefined); return; }
    const id = String(nextTerminalSeqRef.current++);
    setTerminals((current) => [...current, id]);
    setSplitTerminalId(id);
  };

  const dirty = content !== savedContent && selectedPath !== undefined;

  const startSidebarResize = (event: ReactPointerEvent) => {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = sidebarWidth;
    const move = (moveEvent: PointerEvent) => {
      setSidebarWidth(Math.min(SIDEBAR_MAX_WIDTH, Math.max(SIDEBAR_MIN_WIDTH, startWidth + (moveEvent.clientX - startX))));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const startTerminalResize = (event: ReactPointerEvent) => {
    event.preventDefault();
    const startY = event.clientY;
    const startHeight = terminalHeight;
    const move = (moveEvent: PointerEvent) => {
      // Alça fica no TOPO do painel (como no VS Code): arrastar pra cima
      // aumenta a altura, então o delta entra invertido.
      setTerminalHeight(Math.min(TERMINAL_MAX_HEIGHT, Math.max(TERMINAL_MIN_HEIGHT, startHeight - (moveEvent.clientY - startY))));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const handleCreateFile = async (parentDir: string) => {
    const name = window.prompt("Nome do novo arquivo:");
    if (!name) return;
    try {
      await createFile(root, `${parentDir}/${name}`);
      bumpTree();
    } catch (createError) {
      setError(String(createError instanceof Error ? createError.message : createError));
    }
  };

  const handleCreateDirectory = async (parentDir: string) => {
    const name = window.prompt("Nome da nova pasta:");
    if (!name) return;
    try {
      await createDirectory(root, `${parentDir}/${name}`);
      bumpTree();
    } catch (createError) {
      setError(String(createError instanceof Error ? createError.message : createError));
    }
  };

  const handleRenameEntry = async (path: string) => {
    const currentName = path.split("/").pop() ?? "";
    const name = window.prompt("Novo nome:", currentName);
    if (!name || name === currentName) return;
    const destination = `${path.slice(0, path.length - currentName.length)}${name}`;
    try {
      await renameEntry(root, path, destination);
      if (selectedPath === path) setSelectedPath(destination);
      bumpTree();
    } catch (renameError) {
      setError(String(renameError instanceof Error ? renameError.message : renameError));
    }
  };

  const handleDeleteEntry = async (path: string, isDir: boolean) => {
    if (!window.confirm(`Excluir ${isDir ? "a pasta" : "o arquivo"} "${path.split("/").pop()}"? Essa ação não pode ser desfeita.`)) return;
    try {
      await deleteEntry(root, path);
      if (selectedPath === path) { setSelectedPath(undefined); setContent(""); setSavedContent(""); }
      bumpTree();
    } catch (deleteError) {
      setError(String(deleteError instanceof Error ? deleteError.message : deleteError));
    }
  };

  const handlePasteEntry = async (targetDir: string) => {
    if (!clipboard) return;
    const name = clipboard.path.split("/").pop() ?? "";
    const destination = `${targetDir}/${name}`;
    try {
      if (clipboard.mode === "copy") await copyEntry(root, clipboard.path, destination);
      else await renameEntry(root, clipboard.path, destination);
      setClipboard(undefined);
      bumpTree();
    } catch (pasteError) {
      setError(String(pasteError instanceof Error ? pasteError.message : pasteError));
    }
  };

  useEffect(() => {
    void codeServerInstalled().then(setCodeServerAvailable).catch(() => setCodeServerAvailable(false));
  }, []);

  useEffect(() => {
    // Encerra a instância code-server desta sessão (se estiver rodando) ao
    // desmontar o nó — evita processo loopback órfão (e o webview nativo
    // junto) depois que o nó da IDE é removido do canvas.
    return () => void codeServerEmbedClose(nodeId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nodeId]);

  // Visibilidade do webview embutido segue o modo ativo E o estado de
  // minimizado do nó, num único lugar — os handlers abaixo só mexem em
  // `ideMode`/`codeServerRunning`, nunca chamam show/hide diretamente.
  useEffect(() => {
    if (!codeServerRunning) return;
    void codeServerEmbedSetVisible(nodeId, ideMode === "codeserver" && !collapsed);
  }, [nodeId, ideMode, collapsed, codeServerRunning]);

  // Reancora o webview embutido a cada frame relevante enquanto ele está
  // ativo — lê o retângulo real do placeholder em vez de tentar prever cada
  // gesto que pode mover/redimensionar o nó (pan/zoom do canvas, arraste,
  // redimensionar o card, entrar/sair de tela cheia). Mesma disciplina do
  // `scheduleFit`/`ResizeObserver` de `TerminalPane`, adaptada pra um
  // webview nativo em vez de um `<canvas>` do xterm.
  useEffect(() => {
    if (ideMode !== "codeserver") return;
    let disposed = false;
    let frame = 0;
    let throttleTimer: number | undefined;
    let pendingBounds: EmbedBounds | null = null;
    let lastSent: EmbedBounds | null = null;

    const flush = () => {
      throttleTimer = undefined;
      const bounds = pendingBounds;
      pendingBounds = null;
      if (bounds) {
        lastSent = bounds;
        void codeServerEmbedBounds(nodeId, bounds);
      }
    };
    const requestUpdate = (bounds: EmbedBounds) => {
      pendingBounds = bounds;
      if (throttleTimer !== undefined) return;
      flush();
      throttleTimer = window.setTimeout(() => {
        if (pendingBounds) flush(); else throttleTimer = undefined;
      }, CODESERVER_BOUNDS_THROTTLE_MS);
    };
    const changed = (a: EmbedBounds, b: EmbedBounds) =>
      Math.abs(a.x - b.x) > 0.5 || Math.abs(a.y - b.y) > 0.5 || Math.abs(a.width - b.width) > 0.5 || Math.abs(a.height - b.height) > 0.5;

    const tick = () => {
      if (disposed) return;
      const host = codeServerHostRef.current;
      if (host) {
        const rect = host.getBoundingClientRect();
        const bounds = { x: rect.left, y: rect.top, width: rect.width, height: rect.height };
        setDebugBounds(bounds);
        if (bounds.width > 1 && bounds.height > 1 && (!lastSent || changed(lastSent, bounds))) requestUpdate(bounds);
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);

    return () => {
      disposed = true;
      cancelAnimationFrame(frame);
      if (throttleTimer !== undefined) window.clearTimeout(throttleTimer);
    };
  }, [ideMode, nodeId]);

  const currentBounds = (): EmbedBounds => {
    const rect = codeServerHostRef.current?.getBoundingClientRect();
    return rect ? { x: rect.left, y: rect.top, width: rect.width, height: rect.height } : { x: 0, y: 0, width: 800, height: 600 };
  };

  const activateCodeServer = async () => {
    setCodeServerBusy(true);
    setError(undefined);
    try {
      // `jailed: true` sempre pedido — em plataforma sem suporte a jail o
      // backend já cai pra rodar sem jail sozinho e devolve `jailed: false`
      // de verdade, refletindo o que rodou (não o que foi pedido). Se a
      // sessão já estiver rodando (voltando de "Editor leve"), o backend só
      // reancora e reexibe o webview existente, sem reiniciar o processo.
      await codeServerEmbedOpen(nodeId, root, true, currentBounds());
      setCodeServerRunning(true);
      setIdeMode("codeserver");
    } catch (openError) {
      setError(String(openError instanceof Error ? openError.message : openError));
    } finally {
      setCodeServerBusy(false);
    }
  };

  const stopCodeServer = async () => {
    await codeServerEmbedClose(nodeId);
    setCodeServerRunning(false);
    setIdeMode("monaco");
  };

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key === "s") {
        event.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [content, savedContent, selectedPath, root]);

  const openFolder = async () => {
    const selected = await invoke<string | null>("select_workspace_directory", { initialPath: root || undefined });
    if (selected) {
      // Uma sessão code-server já rodando aponta pro ROOT antigo — não dá
      // pra reancorar ela numa pasta nova sem reiniciar o processo (e a
      // senha muda a cada reinício), então encerra em vez de deixar o
      // webview mostrando a pasta errada em silêncio.
      if (codeServerRunning) await stopCodeServer();
      onRootChange(selected);
      setSelectedPath(undefined);
      setContent("");
      setSavedContent("");
      setError(undefined);
    }
  };

  const openFile = async (path: string) => {
    if (dirty && !window.confirm("Descartar alterações não salvas?")) return;
    setLoading(true);
    setError(undefined);
    setImageSrc(undefined);
    const mime = imageMimeForPath(path);
    try {
      if (mime) {
        const base64 = await readFileBase64(root, path);
        setSelectedPath(path);
        setImageSrc(`data:${mime};base64,${base64}`);
        setContent("");
        setSavedContent("");
        return;
      }
      const text = await readFile(root, path);
      setSelectedPath(path);
      setContent(text);
      setSavedContent(text);
    } catch (readError) {
      // Arquivo binário sem preview (ex.: .pyc) não é texto válido — avisa
      // em vez de deixar o erro cru do backend aparecer sem contexto.
      const message = String(readError instanceof Error ? readError.message : readError);
      setError(message.includes("valid UTF-8") ? `"${path.split("/").pop()}" não parece ser um arquivo de texto — não pode ser aberto na IDE.` : message);
    } finally {
      setLoading(false);
    }
  };

  const save = async () => {
    if (!selectedPath || content === savedContent) return;
    setSaving(true);
    try {
      await writeFile(root, selectedPath, content);
      setSavedContent(content);
    } catch (writeError) {
      setError(String(writeError instanceof Error ? writeError.message : writeError));
    } finally {
      setSaving(false);
    }
  };

  if (!root) return <div className="ide-workspace ide-workspace--empty"><button onClick={() => void openFolder()}>Abrir pasta</button></div>;

  const fileOps = {
    clipboard,
    onCreateFile: handleCreateFile,
    onCreateDirectory: handleCreateDirectory,
    onRename: (path: string) => void handleRenameEntry(path),
    onDelete: (path: string, isDir: boolean) => void handleDeleteEntry(path, isDir),
    onCopy: (path: string, isDir: boolean) => setClipboard({ path, isDir, mode: "copy" }),
    onCut: (path: string, isDir: boolean) => setClipboard({ path, isDir, mode: "cut" }),
    onPaste: (targetDir: string) => void handlePasteEntry(targetDir),
  };

  return (
    // `nodrag nowheel`: sem isto, um arraste dentro da IDE (inclusive nas
    // alças de redimensionar abaixo) é interpretado pelo React Flow como
    // arrastar o NÓ inteiro pelo canvas, igual `.terminal-pane` já precisa
    // do mesmo par de classes pelo mesmo motivo.
    <div className="ide-workspace nodrag nowheel" style={{ gridTemplateColumns: `${sidebarCollapsed ? SIDEBAR_COLLAPSED_WIDTH : sidebarWidth}px minmax(0, 1fr)` }}>
      <aside className="ide-sidebar" data-collapsed={sidebarCollapsed}>
        {sidebarCollapsed ? (
          <button className="ide-sidebar-expand" onClick={() => setSidebarCollapsed(false)} title="Expandir árvore de arquivos">▸</button>
        ) : (
          <>
            <div className="ide-sidebar-header">
              <span title={root}>{root.split("/").pop()}</span>
              <div className="ide-sidebar-header-actions">
                <button onClick={() => void handleCreateFile(root)} title="Novo arquivo na raiz">＋📄</button>
                <button onClick={() => void handleCreateDirectory(root)} title="Nova pasta na raiz">＋📁</button>
                <button onClick={() => void openFolder()} title="Trocar pasta">⋯</button>
                <button onClick={() => setSidebarCollapsed(true)} title="Minimizar árvore de arquivos">◂</button>
              </div>
            </div>
            <FileTree root={root} selectedPath={selectedPath} onSelectFile={(path) => void openFile(path)} refreshToken={treeRefresh} {...fileOps} />
          </>
        )}
      </aside>
      {!sidebarCollapsed && <div className="ide-sidebar-resizer" onPointerDown={startSidebarResize} />}
      <div className="ide-main" style={{ gridTemplateRows: `minmax(0, 1fr) ${terminalOpen ? `${terminalHeight}px` : "0px"}` }}>
        <div className="ide-editor-area">
          <div className="ide-editor-tab">
            <div className="ide-mode-switch" aria-label="Modo do editor">
              <button className={ideMode === "monaco" ? "is-active" : ""} onClick={() => setIdeMode("monaco")} title="Editor leve (Monaco), sempre disponível">Editor leve</button>
              <button
                className={ideMode === "codeserver" ? "is-active" : ""}
                disabled={codeServerBusy || (!codeServerRunning && codeServerAvailable !== true)}
                onClick={() => void activateCodeServer()}
                title={codeServerAvailable === false ? "code-server não está instalado (brew install code-server)" : "VS Code completo — extensões e serviços de linguagem reais"}
              >
                {codeServerBusy ? "Abrindo…" : "VS Code completo"}
              </button>
            </div>
            {codeServerRunning && <button className="ide-codeserver-stop" onClick={() => void stopCodeServer()} title="Encerrar o processo do VS Code completo desta sessão">Encerrar</button>}
            {ideMode === "monaco" && (selectedPath ? <><span>{selectedPath.split("/").pop()}{dirty ? " •" : ""}</span><button disabled={!dirty || saving} onClick={() => void save()}>{saving ? "Salvando…" : "Salvar"}</button></> : <span className="ide-empty">Selecione um arquivo</span>)}
            {ideMode === "monaco" && (
              <div className="ide-editor-controls">
                <button className="ide-wordwrap-toggle" data-active={wordWrap} onClick={() => setWordWrap((value) => !value)} title="Quebra de linha automática">⏎ Quebra</button>
                <div className="terminal-font-size" title="Tamanho da fonte do editor">
                  <button onClick={() => setEditorFontSize((value) => Math.max(9, value - 1))} aria-label="Diminuir fonte do editor">A−</button>
                  <button onClick={() => setEditorFontSize((value) => Math.min(24, value + 1))} aria-label="Aumentar fonte do editor">A+</button>
                </div>
              </div>
            )}
            <button className="ide-terminal-toggle" data-active={terminalOpen} onClick={() => setTerminalOpen((value) => !value)} title="Terminal integrado">⌗ Terminal</button>
          </div>
          {error && <div className="ide-notice" data-error="true">{error}</div>}
          {/* Sempre montado (nunca condicional) — evita o auto-placement de
              grid colocar o Editor na linha errada quando `.ide-notice` não
              renderiza: mesmo bug de `.terminal-pane`/`.history-panel` desta
              sessão (container com N linhas explícitas mas número de filhos
              reais variável). O Editor ficava na linha `auto` do meio (altura
              ~0), invisível mas "lá" — daí a aba com o nome do arquivo
              aparecer e o conteúdo abaixo ficar em branco. */}
          <div className="ide-editor-host" data-hidden={ideMode !== "monaco"}>
            {loading ? <p className="ide-empty">Carregando…</p>
              : imageSrc ? <div className="ide-image-preview"><img src={imageSrc} alt={selectedPath?.split("/").pop()} /></div>
              : selectedPath && <Editor
                height="100%"
                theme={theme === "dark" ? "vs-dark" : "vs"}
                language={languageForPath(selectedPath)}
                value={content}
                onChange={(value) => setContent(value ?? "")}
                options={{ minimap: { enabled: false }, fontSize: editorFontSize, automaticLayout: true, wordWrap: wordWrap ? "on" : "off" }}
              />}
          </div>
          {/* Nunca tem conteúdo visível próprio — um webview nativo (Tauri
              `Window::add_child`) é ancorado por cima na posição real deste
              elemento (ver o efeito de sincronização acima), pintado pelo SO
              acima de qualquer DOM. Sempre montado pelo mesmo motivo do
              `.ide-editor-host`: precisa de um retângulo mensurável mesmo
              antes/depois do modo "VS Code completo" estar ativo. */}
          <div ref={codeServerHostRef} className="ide-codeserver-host" data-hidden={ideMode !== "codeserver"}>
            {codeServerBusy ? "Abrindo o VS Code completo…" : "VS Code completo"}
            {debugBounds && <span className="ide-codeserver-debug">bounds enviados: x={Math.round(debugBounds.x)} y={Math.round(debugBounds.y)} w={Math.round(debugBounds.width)} h={Math.round(debugBounds.height)} · devicePixelRatio={window.devicePixelRatio}</span>}
          </div>
        </div>
        {/* Terminal integrado opcional (10.x) — reaproveita o mesmo
            `TerminalPane` dos agentes (provider "shell"), escopado na pasta
            aberta. Sem vínculo com sessão de agente nenhuma; ids derivados
            de `nodeId` pra nunca colidir com a recuperação de sessão de um
            nó "agent" de verdade. Suporta múltiplos terminais (abas) e um
            split opcional lado a lado, igual VS Code. */}
        {terminalOpen && <div className="ide-terminal-panel">
          <div className="ide-terminal-resizer" onPointerDown={startTerminalResize} />
          <div className="ide-terminal-tabs">
            {terminals.map((id) => (
              <div key={id} className="ide-terminal-tab" data-active={id === activeTerminalId} onClick={() => setActiveTerminalId(id)}>
                <span>Terminal {id}</span>
                {terminals.length > 1 && <button onClick={(event) => { event.stopPropagation(); closeTerminal(id); }} title="Fechar este terminal">×</button>}
              </div>
            ))}
            <button className="ide-terminal-add" onClick={addTerminal} title="Novo terminal">＋</button>
            <button className="ide-terminal-split" data-active={Boolean(splitTerminalId)} onClick={toggleSplit} title="Dividir: mostrar dois terminais lado a lado">⬒ Split</button>
          </div>
          <div className="ide-terminal-panes">
            {terminals.map((id) => (
              <div key={id} className="ide-terminal-pane-slot" data-visible={id === activeTerminalId || id === splitTerminalId}>
                <TerminalPane
                  nodeId={`${nodeId}-terminal-${id}`}
                  flowId="ide"
                  cwd={root}
                  initialProvider="shell"
                  completion={{ kind: "process_exit" }}
                  canvasZoom={1}
                />
              </div>
            ))}
          </div>
        </div>}
      </div>
    </div>
  );
}
