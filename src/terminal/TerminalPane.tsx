import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef, useState } from "react";
import {
  attachPty,
  decodeBase64,
  killPty,
  resizePty,
  spawnPty,
  writePty,
  type PtyExitEvent,
  type PtyOutputEvent,
  type PtySession,
  providerFromProgram,
  type CompletionStrategyConfig,
  type Provider,
} from "./api";
import { segmentTerminalOutput, type TerminalPresentationBlock } from "./presentation";
import { renderMarkdown } from "./markdown";
import { usePersistentState } from "../hooks/usePersistentState";

const TERMINAL_FONT_MIN = 9;
const TERMINAL_FONT_MAX = 22;

type TerminalState = "idle" | "shell" | "starting" | "running" | "exited" | "orphaned" | "error";

const providerLabels: Record<Provider, string> = {
  shell: "Shell",
  codex: "Codex",
  claude: "Claude",
  gemini: "Gemini",
  aider: "Aider",
  grok: "Grok Build",
  kimi: "Kimi Code",
  opencode: "OpenCode",
  glm: "GLM via OpenCode",
  deepseek: "DeepSeek via OpenCode",
};

interface TerminalPaneProps {
  nodeId: string;
  flowId: string;
  cwd: string;
  initialProvider: Provider;
  initialSession?: PtySession;
  /** Allowlist de domínios do nó (7.1). Vazia = proxy local sem restrição —
      ver `proxy::DomainAllowlist::new` no core. Só tem efeito no momento do
      spawn: um agente já rodando não pode ter sua política de rede alterada
      sem reiniciar o processo. */
  allowedDomains?: string[];
  /** Nomes de variáveis de ambiente cujo valor mora no keychain do SO
      (7.2) — nunca o valor em si, que já não passa nem por aqui. */
  secretKeys?: string[];
  /** Globs graváveis (9.x) — vigiados pelo watcher de write-scope mesmo em
      terminais iniciados manualmente. Vazio/ausente cai no padrão do core
      (`**\/*`, sem restrição efetiva). */
  writableGlobs?: string[];
  /** Caminho de uma pasta vinculada com jail habilitado (9.x). Presente só
      quando o nó "folder" associado tem `jailEnabled: true` — ver
      `App.tsx`'s `displayNodes`. Só tem efeito no macOS hoje. */
  jailRoot?: string;
  /** Bundle resolvido de identidade/regra/artefato/contexto/pasta vinculados
      (9.x, `resolveAgentContextBundle` em `state/promptResolver.ts`) —
      `undefined` quando nada relevante está vinculado. Enviado automaticamente
      uma vez por sessão do agente, e reenviado (debounced) se mudar enquanto
      o agente já está rodando. */
  contextBundle?: string;
  completion: CompletionStrategyConfig;
  canvasZoom: number;
  onProviderChange?: (provider: Provider) => void;
  onTerminalStateChange?: (terminalId?: string, running?: boolean) => void;
  onCanvasZoom?: (direction: "in" | "out") => void;
  onActivityChange?: (activity: "working" | "question" | "finished" | undefined) => void;
  /** Cauda recente da tela já renderizada (algumas linhas), para um preview
      leve do terminal sem precisar de uma segunda instância do xterm.js —
      usado pelo painel flutuante ao passar o mouse no ícone minimizado. */
  onOutputPreview?: (text: string) => void;
  /** 9.x: último bloco de resposta do agente ("assistant"/"result"), disparado
      quando uma resposta é considerada concluída (mesma detecção do modo
      Chat). Usado por artefatos "Gerar via IA" e pelo relay entre terminais
      — ver `App.tsx`. */
  onAssistantReply?: (text: string) => void;
}

export function TerminalPane({ nodeId, flowId, cwd, initialProvider, initialSession, allowedDomains, secretKeys, writableGlobs, jailRoot, contextBundle, completion, canvasZoom, onProviderChange, onTerminalStateChange, onCanvasZoom, onActivityChange, onOutputPreview, onAssistantReply }: TerminalPaneProps) {
  const hostRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal>();
  const fitRef = useRef<FitAddon>();
  const searchRef = useRef<SearchAddon>();
  const terminalIdRef = useRef<string | undefined>(initialSession?.terminalId);
  const resizeFrameRef = useRef<number>();
  const scheduleFitRef = useRef<() => void>();
  const qualityScaleRef = useRef(1);
  const referenceGridRef = useRef<{ width: number; height: number } | null>(null);
  // 9.x: pra distinguir uma queda normal de um binário incompatível com o
  // jail Seatbelt (ex.: CLIs baseadas em Node, ver `sandbox/mod.rs`) — só
  // interessa nos primeiros instantes após o spawn.
  const jailLaunchRef = useRef<{ active: boolean; at: number }>({ active: false, at: 0 });
  // 9.x: último bundle de contexto automático já enviado NESTA sessão do
  // agente (`undefined` = ainda não enviou, resetado a cada `launch()`).
  const sentContextRef = useRef<string | undefined>(undefined);
  const activityTimerRef = useRef<number>();
  const outputTailRef = useRef("");
  const activityCallbackRef = useRef(onActivityChange);
  const activityDecoderRef = useRef(new TextDecoder());
  activityCallbackRef.current = onActivityChange;
  const outputPreviewCallbackRef = useRef(onOutputPreview);
  outputPreviewCallbackRef.current = onOutputPreview;
  const assistantReplyCallbackRef = useRef(onAssistantReply);
  assistantReplyCallbackRef.current = onAssistantReply;
  // 9.x: espelha `presentationBlocks` (estado React, sujeito a closure
  // desatualizada dentro do listener de `pty://output` criado uma vez no
  // mount) pra sempre ler o último bloco "assistant" com valor atual — usado
  // pelo relay entre terminais (ver `onAssistantReply` abaixo).
  const latestPresentationBlocksRef = useRef<TerminalPresentationBlock[]>([]);
  const terminalStateCallbackRef = useRef(onTerminalStateChange);
  terminalStateCallbackRef.current = onTerminalStateChange;
  const lastSizeRef = useRef({ rows: 0, cols: 0 });
  const pendingPtyResizeRef = useRef<{ rows: number; cols: number } | null>(null);
  const ptyResizeThrottleRef = useRef<number>();
  const zoomFitDebounceRef = useRef<number>();
  // Tamanho de fonte (10.x) é preferência local persistida, não estado de
  // sessão — por isso vive fora de `TerminalPaneProps`, igual em qualquer
  // instância (agente ou terminal da IDE) que use este componente. Espelha
  // pra um ref porque o efeito de montagem (abaixo) só roda uma vez por
  // `initialSession` — `fontSizeRef.current` é o valor lido de dentro dele.
  const [fontSize, setFontSize] = usePersistentState("orq:terminalFontSize", 12);
  const fontSizeRef = useRef(fontSize);
  fontSizeRef.current = fontSize;
  const [state, setState] = useState<TerminalState>(initialSession?.state === "running" ? "running" : initialSession?.state === "orphaned" ? "orphaned" : "idle");
  const [pid, setPid] = useState<number | null>(initialSession?.pid ?? null);
  const [activeCwd, setActiveCwd] = useState(initialSession?.cwd ?? "");
  const [provider, setProvider] = useState<Provider>(() => initialSession?.providerId && initialSession.providerId !== "custom" ? initialSession.providerId : initialSession ? providerFromProgram(initialSession.program) : initialProvider);
  const [search, setSearch] = useState("");
  const [showSearch, setShowSearch] = useState(false);
  const [viewMode, setViewMode] = useState<"chat" | "terminal">("chat");
  const [chatInput, setChatInput] = useState("");
  const [presentationBlocks, setPresentationBlocks] = useState<TerminalPresentationBlock[]>([]);
  const [chatActivity, setChatActivity] = useState<"working" | "question" | "finished">("finished");
  const presentationTimerRef = useRef<number>();
  const refreshPresentationRef = useRef<() => void>();
  const chatScrollRef = useRef<HTMLDivElement>(null);
  const knownUserMessagesRef = useRef<string[]>([]);
  const directInputRef = useRef("");

  useEffect(() => {
    terminalStateCallbackRef.current?.(initialSession?.state === "running" ? initialSession.terminalId : undefined, initialSession?.state === "running");
  }, [initialSession?.state, initialSession?.terminalId]);

  useEffect(() => {
    if (!hostRef.current) return;
    const terminal = new Terminal({
      cursorBlink: true,
      convertEol: false,
      fontFamily: "SFMono-Regular, Menlo, Monaco, Consolas, monospace",
      fontSize: fontSizeRef.current,
      lineHeight: 1.15,
      letterSpacing: 0,
      scrollback: 5_000,
      theme: {
        background: "#1f211f",
        foreground: "#e9e5dc",
        cursor: "#e9a23b",
        selectionBackground: "#52655a",
      },
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    const searchAddon = new SearchAddon();
    terminal.loadAddon(searchAddon);
    terminal.open(hostRef.current);
    terminalRef.current = terminal;
    fitRef.current = fit;
    searchRef.current = searchAddon;
    referenceGridRef.current = null;

    const refreshPresentation = () => {
      const screen = readRenderedTerminal(terminal);
      const previewLines = screen.split("\n").map((line) => line.trimEnd()).filter(Boolean).slice(-6);
      outputPreviewCallbackRef.current?.(previewLines.join("\n"));
      const now = Date.now();
      const blocks = segmentTerminalOutput(screen, knownUserMessagesRef.current).map((segment, index) => ({
        id: `${nodeId}-${index}-${hashPresentationText(segment.text)}`,
        kind: segment.kind,
        text: segment.text,
        createdAt: now + index,
      })).slice(-100);
      latestPresentationBlocksRef.current = blocks;
      setPresentationBlocks(blocks);
    };
    refreshPresentationRef.current = refreshPresentation;

    // O redimensionamento visual (grade local do xterm) roda a cada frame e é
    // barato: puramente client-side. Já o resize real do PTY é caro — muda o
    // winsize do processo-filho via ioctl e, para CLIs com TUI própria, ainda
    // dispara um repaint completo do agente a cada chamada. Sem throttle,
    // arrastar o card gera uma chamada por frame (até 60/s) e o repaint do
    // filho não acompanha, o que se sente como um redimensionamento "travado"
    // em vez de fluido. `flushPtyResize` sempre envia o último tamanho
    // pendente; `requestPtyResize` dispara a borda de entrada imediatamente
    // (resposta rápida ao primeiro passo do arraste) e agenda uma borda de
    // saída que captura o tamanho final ao soltar ou pausar o arraste.
    const PTY_RESIZE_THROTTLE_MS = 120;
    const flushPtyResize = () => {
      ptyResizeThrottleRef.current = undefined;
      const pending = pendingPtyResizeRef.current;
      pendingPtyResizeRef.current = null;
      const terminalId = terminalIdRef.current;
      if (pending && terminalId) void resizePty(terminalId, pending.rows, pending.cols);
    };
    const requestPtyResize = (next: { rows: number; cols: number }) => {
      pendingPtyResizeRef.current = next;
      if (ptyResizeThrottleRef.current !== undefined) return;
      flushPtyResize();
      ptyResizeThrottleRef.current = window.setTimeout(() => {
        if (pendingPtyResizeRef.current) flushPtyResize();
        else ptyResizeThrottleRef.current = undefined;
      }, PTY_RESIZE_THROTTLE_MS);
    };

    const fitAndResize = () => {
      const host = hostRef.current;
      // <= 1, não <= 0: `.terminal-retainer--hidden` (nó minimizado/tela cheia)
      // ainda encolhe pra 1px enquanto escondido (nunca display:none, para não
      // perder o <canvas> do xterm.js) — um host "escondido" por esse caminho
      // passaria num teste só contra 0. `.terminal-surface--hidden` (alternância
      // Chat/PTY) não encolhe mais: as duas visões dividem a mesma célula do
      // grid o tempo todo, então o host mantém o tamanho real mesmo enquanto a
      // aba PTY não está visível — necessário para o fit acontecer de verdade
      // mesmo se o usuário nunca abrir essa aba (ver comentário em global.css).
      if (!host || host.clientWidth <= 1 || host.clientHeight <= 1) return;

      // Replica o comportamento de um terminal nativo, mas sem nunca "cortar"
      // texto já desenhado: a grade (colunas/linhas) e a fonte só mudam de
      // verdade quando o card cresce além do maior tamanho já visto para ele
      // (referência). Abaixo da referência, o card só encolhe visualmente —
      // um zoom out via transform, igual ao boost de nitidez abaixo — nunca
      // reduzindo colunas/linhas nem deixando conteúdo de apps de tela cheia
      // (ex.: a UI do Claude Code) truncado até o agente redesenhar pro novo
      // winsize. Ver pergunta ao usuário sobre corte de texto ao encolher.
      const qualityScale = qualityScaleRef.current;
      const nativeFontSize = fontSizeRef.current;
      const reference = referenceGridRef.current;
      const shouldRefit = !reference || host.clientWidth > reference.width + 0.5 || host.clientHeight > reference.height + 0.5;

      if (shouldRefit) {
        // xterm mede a célula com um canvas OffscreenCanvas isolado do DOM
        // (measureText no `fontSize` atual), então o resultado NÃO reflete o
        // `transform: scale()` do supersampling. Por isso fit() roda sempre
        // com o fontSize nativo (sem o boost de qualityScale) — o boost de
        // resolução pra nitidez é aplicado só depois, sem chamar fit() de
        // novo, então não altera colunas/linhas já corretas.
        if (Math.abs(Number(terminal.options.fontSize) - nativeFontSize) >= 0.5) {
          terminal.options.fontSize = nativeFontSize;
        }
        fit.fit();
        referenceGridRef.current = { width: host.clientWidth, height: host.clientHeight };
      }

      const ref = referenceGridRef.current!;
      const hostScale = Math.min(host.clientWidth / ref.width, host.clientHeight / ref.height, 1);
      const renderScale = qualityScale / hostScale;
      const xtermElement = host.querySelector<HTMLElement>(":scope > .xterm");
      if (xtermElement) {
        xtermElement.style.width = `${renderScale * 100}%`;
        xtermElement.style.height = `${renderScale * 100}%`;
        xtermElement.style.transform = `scale(${hostScale / qualityScale})`;
        xtermElement.style.transformOrigin = "top left";
      }
      const stableFontSize = Math.round(nativeFontSize * qualityScale * 2) / 2;
      if (Math.abs(Number(terminal.options.fontSize) - stableFontSize) >= 0.5) {
        terminal.options.fontSize = stableFontSize;
      }
      // Força um repaint completo a partir do buffer sempre que o layout é
      // recalculado (inclui o card sendo reparentado para/da tela cheia).
      // O buffer do xterm nunca perde o scrollback; é só a pintura que pode
      // ficar desatualizada quando o host muda de tamanho ou de posição no
      // DOM. Barato o bastante para chamar sempre, não só quando rows/cols
      // mudam.
      terminal.refresh(0, terminal.rows - 1);
      const next = { rows: terminal.rows, cols: terminal.cols };
      if (next.rows <= 0 || next.cols <= 0 || (next.rows === lastSizeRef.current.rows && next.cols === lastSizeRef.current.cols)) return;
      lastSizeRef.current = next;
      requestPtyResize(next);
    };

    const scheduleFit = () => {
      if (resizeFrameRef.current) cancelAnimationFrame(resizeFrameRef.current);
      resizeFrameRef.current = requestAnimationFrame(fitAndResize);
    };
    scheduleFitRef.current = scheduleFit;

    scheduleFit();

    const encoder = new TextEncoder();
    const input = terminal.onData((data) => {
      captureConfirmedTerminalInput(data, directInputRef, knownUserMessagesRef);
      const terminalId = terminalIdRef.current;
      if (terminalId) void writePty(terminalId, encoder.encode(data));
    });
    const captureCanvasInput = (event: Event) => {
      const detail = (event as CustomEvent<{ terminalId: string; text: string }>).detail;
      if (detail?.terminalId === terminalIdRef.current) {
        rememberUserMessage(knownUserMessagesRef.current, detail.text);
      }
    };
    window.addEventListener("orq:terminal-input", captureCanvasInput);
    const observer = new ResizeObserver(scheduleFit);
    observer.observe(hostRef.current);

    let disposed = false;
    let unlisten: UnlistenFn[] = [];
    void Promise.all([
      listen<PtyOutputEvent>("pty://output", ({ payload }) => {
        if (payload.terminalId === terminalIdRef.current) {
          const output = decodeBase64(payload.dataBase64);
          terminal.write(output, () => {
            if (presentationTimerRef.current) window.clearTimeout(presentationTimerRef.current);
            presentationTimerRef.current = window.setTimeout(refreshPresentation, 180);
          });
          const text = activityDecoderRef.current.decode(output, { stream: true });
          outputTailRef.current = `${outputTailRef.current}${text}`.slice(-4_000);
          setChatActivity("working");
          activityCallbackRef.current?.("working");
          if (activityTimerRef.current) window.clearTimeout(activityTimerRef.current);
          activityTimerRef.current = window.setTimeout(() => {
            const nextActivity = looksLikeQuestion(outputTailRef.current) ? "question" : "finished";
            setChatActivity(nextActivity);
            activityCallbackRef.current?.(nextActivity);
            // Relay entre terminais (9.x): dispara com o último bloco do
            // agente exatamente quando a resposta é considerada concluída —
            // mesma detecção usada pela presença do modo Chat.
            if (nextActivity === "finished") {
              const lastAssistantBlock = [...latestPresentationBlocksRef.current].reverse().find((block) => block.kind === "assistant" || block.kind === "result");
              if (lastAssistantBlock?.text.trim()) assistantReplyCallbackRef.current?.(lastAssistantBlock.text);
            }
          }, 1_200);
        }
      }),
      listen<PtyExitEvent>("pty://exit", ({ payload }) => {
        if (payload.terminalId === terminalIdRef.current) {
          const jail = jailLaunchRef.current;
          if (jail.active && payload.exitCode !== 0 && Date.now() - jail.at < 2_500) {
            terminal.writeln(`\r\n\x1b[91m[o jail bloqueou este agente ao iniciar — exit ${payload.exitCode}. Alguns binários (ex.: CLIs baseadas em Node) ainda não são compatíveis com o jail; desative o jail nesta pasta ou reporte o binário.]\x1b[0m`);
          } else {
            terminal.writeln(`\r\n\x1b[90m[process exited: ${payload.exitCode}]\x1b[0m`);
          }
          jailLaunchRef.current = { active: false, at: 0 };
          terminalIdRef.current = undefined;
          setState("exited");
          setPid(null);
          terminalStateCallbackRef.current?.(undefined, false);
          activityCallbackRef.current?.("finished");
          setChatActivity("finished");
        }
      }),
    ]).then((listeners) => {
      if (disposed) listeners.forEach((stop) => stop());
      else {
        unlisten = listeners;
        if (initialSession?.state === "running") {
          void attachPty(initialSession.terminalId);
        } else if (!initialSession) {
          // Nó recém-criado: sobe um shell puro imediatamente, antes de
          // "Iniciar", pra sempre haver uma linha de comando disponível
          // (permite `cd` pra pasta de trabalho antes do agente subir).
          void launch(cwd, "shell");
        }
      }
    });

    return () => {
      disposed = true;
      window.removeEventListener("orq:terminal-input", captureCanvasInput);
      observer.disconnect();
      scheduleFitRef.current = undefined;
      refreshPresentationRef.current = undefined;
      if (resizeFrameRef.current) cancelAnimationFrame(resizeFrameRef.current);
      if (activityTimerRef.current) window.clearTimeout(activityTimerRef.current);
      if (presentationTimerRef.current) window.clearTimeout(presentationTimerRef.current);
      if (ptyResizeThrottleRef.current) window.clearTimeout(ptyResizeThrottleRef.current);
      pendingPtyResizeRef.current = null;
      input.dispose();
      unlisten.forEach((stop) => stop());
      terminal.dispose();
    };
  }, [initialSession]);

  useEffect(() => {
    // React Flow amplia a viewport por transform. O supersampling aumenta a
    // superfície real do xterm e a reduz de volta ao tamanho lógico, evitando
    // interpolação borrada quando o usuário aproxima o canvas.
    qualityScaleRef.current = Math.min(4, Math.max(1, canvasZoom));
    // Um gesto de pinça/scroll de dois dedos dispara dezenas de eventos de
    // zoom por segundo; `useViewport()` reflete cada um deles, e cada
    // terminal RODANDO refaria fit()+refresh() do xterm a cada tick — multiplicado
    // pelo número de agentes ativos, isso é real o suficiente para travar a
    // interação. A nitidez do supersampling pode ficar meio frame atrás do
    // gesto sem problema; por isso só refaz o fit quando o zoom PARA de
    // mudar por um instante, em vez de a cada tick.
    if (zoomFitDebounceRef.current) window.clearTimeout(zoomFitDebounceRef.current);
    zoomFitDebounceRef.current = window.setTimeout(() => {
      zoomFitDebounceRef.current = undefined;
      scheduleFitRef.current?.();
    }, 120);
    return () => {
      if (zoomFitDebounceRef.current) window.clearTimeout(zoomFitDebounceRef.current);
    };
  }, [canvasZoom]);

  useEffect(() => {
    if (viewMode === "chat") chatScrollRef.current?.scrollTo({ top: chatScrollRef.current.scrollHeight });
  }, [presentationBlocks, viewMode]);

  // Tamanho de fonte ajustável (10.x): a grade de referência foi calculada
  // pro fontSize antigo — invalida pra forçar um `fit()` de verdade no novo
  // tamanho na próxima vez que `scheduleFit` rodar, em vez de só escalar
  // visualmente o que já estava lá (o que deixaria colunas/linhas erradas
  // pro novo fontSize).
  useEffect(() => {
    referenceGridRef.current = null;
    scheduleFitRef.current?.();
  }, [fontSize]);

  // 9.x: contexto vinculado (identidade/regra/artefato/contexto/pasta) muda
  // enquanto o agente já está rodando — reenvia (debounced) em vez de deixar
  // o agente trabalhar com um contexto desatualizado em silêncio. O envio
  // inicial (uma vez por sessão) acontece dentro de `launch()`; este efeito
  // só cobre drift depois disso (`sentContextRef.current` já definido).
  useEffect(() => {
    if (state !== "running" || !contextBundle) return;
    if (sentContextRef.current === undefined || sentContextRef.current === contextBundle) return;
    const terminalId = terminalIdRef.current;
    if (!terminalId) return;
    const nextBundle = contextBundle;
    const timeout = window.setTimeout(() => {
      sentContextRef.current = nextBundle;
      void sendContextBundle(terminalId, nextBundle);
    }, 1_500);
    return () => window.clearTimeout(timeout);
  }, [contextBundle, state]);

  async function sendContextBundle(terminalId: string, bundle: string) {
    const block: TerminalPresentationBlock = { id: crypto.randomUUID(), kind: "system", text: bundle, createdAt: Date.now() };
    rememberUserMessage(knownUserMessagesRef.current, bundle);
    setPresentationBlocks((current) => [...current, block].slice(-100));
    const encoder = new TextEncoder();
    await writePty(terminalId, encoder.encode(`\x1b[200~${bundle}\x1b[201~`));
    await new Promise((resolve) => window.setTimeout(resolve, 80));
    await writePty(terminalId, encoder.encode("\r"));
  }

  async function launch(targetCwd: string, providerOverride?: Provider) {
    const terminal = terminalRef.current;
    if (!terminal) return;
    const launchProvider = providerOverride ?? provider;
    const isShellOnly = launchProvider === "shell";
    setState("starting");
    outputTailRef.current = "";
    setPresentationBlocks([]);
    sentContextRef.current = undefined;
    activityCallbackRef.current?.("working");
    terminal.clear();
    const terminalId = crypto.randomUUID();
    terminalIdRef.current = terminalId;
    try {
      // Jail (9.x) só se aplica ao processo do agente de verdade — o shell
      // pré-"Iniciar" precisa poder navegar livremente pra achar a pasta
      // certa antes do agente subir.
      const jailedThisLaunch = !isShellOnly && Boolean(jailRoot);
      const spawned = await spawnPty(terminalId, nodeId, flowId, launchProvider, targetCwd, terminal.rows, terminal.cols, allowedDomains, secretKeys, writableGlobs, isShellOnly ? undefined : jailRoot);
      jailLaunchRef.current = { active: jailedThisLaunch, at: Date.now() };
      setPid(spawned.pid);
      setActiveCwd(targetCwd);
      setState(isShellOnly ? "shell" : "running");
      // O shell pré-"Iniciar" não conta como o agente rodando (não deve
      // habilitar execução orquestrada nem o modo Chat) — só o processo do
      // agente de verdade reporta `running: true` pro nó no canvas.
      terminalStateCallbackRef.current?.(isShellOnly ? undefined : terminalId, !isShellOnly);
      terminal.focus();
      // Contexto automático (9.x): uma vez por sessão do agente de verdade,
      // igual um system prompt — não repete a cada comando (a maioria dos
      // CLIs de agente mantém memória de conversa própria depois disso).
      if (!isShellOnly && contextBundle) {
        sentContextRef.current = contextBundle;
        void sendContextBundle(terminalId, contextBundle);
      }
    } catch (error) {
      terminalIdRef.current = undefined;
      setState("error");
      terminalStateCallbackRef.current?.(undefined, false);
      terminal.writeln(`\x1b[31m${String(error)}\x1b[0m`);
    }
  }

  async function start() {
    if (state === "starting" || state === "running") return;
    if (state === "shell" && terminalIdRef.current) {
      // Mesmo padrão de `restartInConfiguredCwd`: encerra o processo atual
      // (aqui, o shell pré-"Iniciar") e zera o ref antes de relançar, pra
      // qualquer evento tardio da sessão anterior ser ignorado com segurança.
      await killPty(terminalIdRef.current);
      terminalIdRef.current = undefined;
      terminalStateCallbackRef.current?.(undefined, false);
    }
    await launch(cwd);
  }

  async function restartInConfiguredCwd() {
    const terminalId = terminalIdRef.current;
    if (terminalId) await killPty(terminalId);
    // Um processo vivo não pode ter seu cwd alterado externamente. O novo ID
    // também faz o evento tardio da sessão anterior ser ignorado com segurança.
    terminalIdRef.current = undefined;
    terminalStateCallbackRef.current?.(undefined, false);
    await launch(cwd);
  }

  async function stop() {
    const terminalId = terminalIdRef.current;
    if (terminalId) await killPty(terminalId);
  }

  async function sendChatMessage() {
    const terminalId = terminalIdRef.current;
    const text = chatInput.trim();
    if (!terminalId || !text) return;
    const userBlock: TerminalPresentationBlock = { id: crypto.randomUUID(), kind: "user", text, createdAt: Date.now() };
    rememberUserMessage(knownUserMessagesRef.current, text);
    setPresentationBlocks((current) => [...current, userBlock].slice(-100));
    setChatInput("");
    const encoder = new TextEncoder();
    await writePty(terminalId, encoder.encode(`\x1b[200~${text}\x1b[201~`));
    window.setTimeout(() => void writePty(terminalId, encoder.encode("\r")), 80);
  }

  return (
    <div className="terminal-pane nodrag nowheel" onKeyDown={(event) => event.stopPropagation()} onWheel={(event) => { if (event.metaKey || event.ctrlKey) { event.preventDefault(); event.stopPropagation(); onCanvasZoom?.(event.deltaY < 0 ? "in" : "out"); } }}>
      <div className="terminal-toolbar">
        <div className="terminal-toolbar-status">
          <span className={`terminal-state terminal-state--${state}`} title={`Estado: ${state}`}>{state}</span>
          <span className="terminal-pid">{pid ? `PID ${pid}` : "PTY local"}</span>
          <span className={`terminal-completion-strategy${completion.kind === "idle_timeout" ? " terminal-completion-strategy--inferred" : ""}`} title={completion.kind === "process_exit" ? "ProcessExit: o exit code do processo é a fonte de verdade (recomendado para modo headless)." : completion.kind === "sentinel" ? "Sentinel: aguarda um marcador único contendo o ID do passo." : completion.kind === "prompt_regex" ? "PromptRegex: infere que a interface voltou ao prompt configurado." : "IdleTimeout: término inferido somente após quietude conjunta do terminal e filesystem."}>{completion.kind === "process_exit" ? "ProcessExit" : completion.kind === "sentinel" ? "Sentinel" : completion.kind === "prompt_regex" ? "PromptRegex" : "Idle · inferido"}</span>
        </div>
        <div className="terminal-toolbar-actions">
          <div className="terminal-view-switch" aria-label="Visualização do agente">
            <button className={viewMode === "chat" ? "is-active" : ""} onClick={() => { setViewMode("chat"); window.requestAnimationFrame(() => refreshPresentationRef.current?.()); }} title="Conversa organizada">Chat</button>
            <button className={viewMode === "terminal" ? "is-active" : ""} onClick={() => { setViewMode("terminal"); window.requestAnimationFrame(() => scheduleFitRef.current?.()); }} title="Terminal original">PTY</button>
          </div>
          <select style={{ width: `${providerLabels[provider].length + 3}ch` }} value={provider} onChange={(event) => { const next = event.target.value as Provider; setProvider(next); onProviderChange?.(next); }} disabled={state === "running" || state === "starting"} title="CLI executado no PTY">
            <option value="shell">Shell</option>
            <option value="codex">Codex</option>
            <option value="claude">Claude</option>
            <option value="gemini">Gemini</option>
            <option value="aider">Aider</option>
            <option value="grok">Grok Build</option>
            <option value="kimi">Kimi Code</option>
            <option value="opencode">OpenCode</option>
            <option value="glm">GLM via OpenCode</option>
            <option value="deepseek">DeepSeek via OpenCode</option>
          </select>
          {state === "running" ? (
            <>
              {differentPath(activeCwd, cwd) && <button className="terminal-cwd-restart" onClick={() => void restartInConfiguredCwd()} title={`Sessão atual: ${activeCwd || "desconhecida"}\nPasta configurada: ${cwd}`}>Reiniciar na pasta</button>}
              <button onClick={() => void stop()}>Encerrar</button>
            </>
          ) : state === "orphaned" ? (
            <button disabled title="O descritor PTY foi perdido; esta sessão não pode receber entrada">Registro</button>
          ) : (
            <button onClick={() => void start()} disabled={state === "starting"}>Iniciar</button>
          )}
          <div className="terminal-font-size" title="Tamanho da fonte do terminal">
            <button onClick={() => setFontSize((value) => Math.max(TERMINAL_FONT_MIN, value - 1))} disabled={fontSize <= TERMINAL_FONT_MIN} aria-label="Diminuir fonte">A−</button>
            <button onClick={() => setFontSize((value) => Math.min(TERMINAL_FONT_MAX, value + 1))} disabled={fontSize >= TERMINAL_FONT_MAX} aria-label="Aumentar fonte">A+</button>
          </div>
          <button className="terminal-search-toggle" onClick={() => setShowSearch((visible) => !visible)} title="Buscar no scrollback"><span className="terminal-search-icon">⌕</span><span className="terminal-search-label">Buscar</span></button>
        </div>
      </div>
      {showSearch && (
        <form className="terminal-search" onSubmit={(event) => { event.preventDefault(); searchRef.current?.findNext(search); }}>
          <input style={{ width: `${Math.min(36, Math.max(18, search.length + 3))}ch` }} value={search} onChange={(event) => { const value = event.target.value; setSearch(value); if (value) searchRef.current?.findNext(value, { incremental: true }); else searchRef.current?.clearDecorations(); }} onKeyDown={(event) => { if (event.key === "Escape") { searchRef.current?.clearDecorations(); setShowSearch(false); } }} placeholder="Buscar no terminal" autoFocus />
        </form>
      )}
      <div className={`terminal-chat${viewMode === "chat" ? "" : " terminal-surface--hidden"}`}>
        <div ref={chatScrollRef} className="terminal-chat-scroll">
          {presentationBlocks.length === 0 ? (
            <div className="terminal-chat-empty"><span>✦</span><strong>Conversa pronta</strong><small>Inicie o agente ou escreva abaixo. O PTY original continua ativo nos bastidores.</small></div>
          ) : presentationBlocks.map((block, index) => (
            <TerminalChatBlock key={block.id} block={block} providerLabel={providerLabels[provider]} active={chatActivity === "working" && index === presentationBlocks.length - 1} />
          ))}
        </div>
        <div className={`terminal-chat-presence terminal-chat-presence--${chatActivity}`}>
          <span aria-hidden="true">{chatActivity === "working" ? "✦" : chatActivity === "question" ? "?" : "✓"}</span>
          {chatActivity === "working" ? `${providerLabels[provider]} está trabalhando` : chatActivity === "question" ? `${providerLabels[provider]} aguarda sua resposta` : "Pronto para a próxima mensagem"}
        </div>
        <form className="terminal-chat-composer" onSubmit={(event) => { event.preventDefault(); void sendChatMessage(); }}>
          <textarea value={chatInput} onChange={(event) => setChatInput(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); void sendChatMessage(); } }} placeholder={state === "running" ? `Mensagem para ${providerLabels[provider]}…` : "Inicie o agente para conversar"} disabled={state !== "running"} rows={1} />
          <button type="submit" disabled={state !== "running" || !chatInput.trim()} title="Enviar ao terminal original">↑</button>
        </form>
      </div>
      <div ref={hostRef} className={`terminal-host${viewMode === "terminal" ? "" : " terminal-surface--hidden"}`} />
    </div>
  );
}

function TerminalChatBlock({ block, providerLabel, active }: { block: TerminalPresentationBlock; providerLabel: string; active: boolean }) {
  const label = block.kind === "user" ? "Você" : block.kind === "tool" ? "Executou" : block.kind === "result" ? "Resultado" : block.kind === "question" ? `${providerLabel} perguntou` : block.kind === "reasoning" ? (active ? "Pensando" : "Pensamento") : block.kind === "code" ? "Código" : block.kind === "system" ? "Sistema" : `${providerLabel} respondeu`;
  const icon = block.kind === "user" ? "V" : block.kind === "tool" ? "▶" : block.kind === "result" ? "✓" : block.kind === "question" ? "?" : block.kind === "reasoning" ? "✦" : block.kind === "code" ? "{ }" : block.kind === "system" ? "!" : "✦";
  const time = new Date(block.createdAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const isCollapsible = block.kind === "tool" || block.kind === "reasoning" || block.kind === "result";
  const lines = block.text.split("\n").filter(Boolean);
  const title = lines[0] || label;

  if (isCollapsible) {
    return (
      <details className={`terminal-chat-event terminal-chat-event--${block.kind}`} open={active}>
        <summary><span className="terminal-chat-event-icon" aria-hidden="true">{icon}</span><strong>{title}</strong><small>{lines.length > 1 ? `${lines.length} linhas` : label}</small><time>{time}</time><span className="terminal-chat-chevron">⌄</span></summary>
        {lines.length > 1 && <pre>{lines.slice(1).join("\n")}</pre>}
      </details>
    );
  }

  // "code" já vem do classificador (presentation.ts) como diff/saída literal
  // — se não tiver cerca de markdown própria, mantém verbatim em vez de
  // arriscar o parser de listas interpretar `- linha removida` de um diff
  // como item de lista. Prosa normal (assistant/user/question/system) ganha
  // o tratamento completo de markdown.
  const renderBody = block.kind === "code" && !/```|~~~/.test(block.text)
    ? <pre>{block.text}</pre>
    : <div className="md-body">{renderMarkdown(block.text, block.id)}</div>;

  return (
    <article className={`terminal-chat-block terminal-chat-block--${block.kind}`}>
      <header><span className="terminal-chat-role"><i aria-hidden="true">{icon}</i>{label}</span><time>{time}</time></header>
      {renderBody}
      <button className="terminal-copy-block" onClick={() => void navigator.clipboard.writeText(block.text)} title="Copiar conteúdo">Copiar</button>
      {block.kind === "question" && <button className="terminal-answer-question" onClick={(event) => event.currentTarget.closest(".terminal-chat")?.querySelector<HTMLTextAreaElement>(".terminal-chat-composer textarea")?.focus()}>Responder</button>}
    </article>
  );
}

function looksLikeQuestion(output: string) {
  const plain = output
    .replace(/\x1b\][^\x07]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, "");
  const tail = plain.split(/\r?\n/).map((line) => line.trim()).filter(Boolean).slice(-3).join(" ");
  return /[?？]\s*$/.test(tail) || /\b(confirm|continue|approve|permission|allow|yes\/?no|choose|select|confirma|continuar|aprovar|permiss[aã]o|permitir|escolha|selecione)\b[^.!]*$/i.test(tail);
}

function differentPath(left: string, right: string) {
  const normalize = (value: string) => value.trim().replace(/\/+$/, "");
  return Boolean(normalize(right)) && normalize(left) !== normalize(right);
}

/** Lê a tela que o xterm já normalizou. Linhas quebradas pela largura do PTY
 * são reunidas antes de chegar à apresentação em cards. */
function readRenderedTerminal(terminal: Terminal) {
  const buffer = terminal.buffer.active;
  const lines: string[] = [];
  for (let index = 0; index < buffer.length; index += 1) {
    const line = buffer.getLine(index);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && lines.length) lines[lines.length - 1] += text;
    else lines.push(text);
  }
  return lines.join("\n");
}

function hashPresentationText(text: string) {
  let hash = 2166136261;
  for (let index = 0; index < text.length; index += 1) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return (hash >>> 0).toString(36);
}

function rememberUserMessage(messages: string[], text: string) {
  const clean = text.trim();
  if (!clean || messages.includes(clean)) return;
  messages.push(clean);
  if (messages.length > 100) messages.splice(0, messages.length - 100);
}

function captureConfirmedTerminalInput(data: string, pending: { current: string }, known: { current: string[] }) {
  const withoutPasteMarkers = data.replace(/\x1b\[200~/g, "").replace(/\x1b\[201~/g, "");
  for (const character of withoutPasteMarkers) {
    if (character === "\r") {
      rememberUserMessage(known.current, pending.current);
      pending.current = "";
    } else if (character === "\x7f" || character === "\b") {
      pending.current = pending.current.slice(0, -1);
    } else if (character === "\n" || character === "\t" || character >= " ") {
      pending.current += character;
    }
  }
  // Sequências de navegação/controle não são texto do usuário.
  pending.current = pending.current.replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "").slice(-20_000);
}
