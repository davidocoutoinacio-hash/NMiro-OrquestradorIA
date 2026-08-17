# Plano de Desenvolvimento — Orquestrador local de agentes de IA em CLI

Documento de planejamento. Complementa a spec (`prompt-orquestrador-agentes-cli.md`), que continua
sendo a fonte de verdade sobre *o quê*. Aqui está o *em que ordem, por quê, e como saber que acabou*.

---

## 0. Premissas do plano

- **Time:** 1 desenvolvedor, em blocos de trabalho irregulares. Por isso as estimativas estão em
  **horas de foco**, não em semanas de calendário — some do jeito que sua agenda permitir.
- **Implementação assistida por Codex**, com você revisando. Cada tarefa foi dimensionada para caber
  em 1–3 prompts bem delimitados. Tarefa que não cabe nisso está grande demais e deve ser quebrada.
- **Estratégia central: risco antes de beleza.** Os três problemas que podem matar o projeto são
  técnicos e ficam nas primeiras 25 horas. Se algum deles se mostrar inviável, você descobre cedo,
  com pouco código jogado fora, em vez de depois de construir um canvas lindo.
- Total estimado do MVP: **168–220 h de foco**. Fatia inferior se os spikes correrem limpos.

---

## Fase 0 — Spikes de risco (12–20 h)

Objetivo: **provar ou refutar** as três hipóteses que sustentam o produto. Código descartável,
fora da arquitetura final, em `/spikes`. Nada de UI bonita aqui.

### S1 — PTY + injeção de prompt (5–8 h)
Script Rust que sobe um agente CLI real em PTY, streama a saída e injeta texto como se fosse
digitação humana.

**Provar:** funciona com pelo menos dois CLIs diferentes (ex.: Claude Code e Codex CLI);
o texto injetado chega íntegro (atenção a *bracketed paste* e a TUIs que reformatam input);
o processo morre limpo no kill.

**Refutado se:** o CLI escolhido rejeita input programático ou corrompe prompts multi-linha.
→ *Plano B:* usar apenas modo headless/one-shot, sem terminal interativo persistente. Muda o
produto (o terminal vira log de execução, não console vivo), mas não mata a ideia.

### S2 — Detecção de término (4–6 h)
Medir empiricamente as quatro estratégias da spec contra os CLIs reais.

**Entregável:** tabela em `docs/COMPLETION.md` com taxa de acerto de cada estratégia por CLI,
tempo médio de detecção e falsos positivos. **Esta tabela decide o modo padrão do produto.**

**Refutado se:** nenhuma estratégia passa de ~90% de acerto no modo interativo.
→ *Plano B:* headless vira o único modo suportado no MVP. Recomendo já entrar assumindo isso.

### S3 — Snapshot e diff sem contaminar o repo do usuário (3–6 h)
Repositório-sombra com `GIT_DIR` separado sobre um workspace real com git próprio.

**Provar:** commit e diff de snapshots sem tocar `HEAD`, índice, stash ou branches; performance
aceitável (< 500 ms) num repo de ~5k arquivos; `.gitignore` respeitado.

**Refutado se:** contaminação inevitável ou lentidão inaceitável.
→ *Plano B:* snapshots por cópia + diff próprio, com custo de espaço.

> **Portão de decisão G0:** só siga para a Fase 1 com S1, S2 e S3 concluídos e documentados.
> Se dois dos três caírem no plano B, reescreva a spec antes de continuar.

---

## Fase 1 — Fundação (18–24 h)

| # | Tarefa | h | Depende |
|---|---|---|---|
| 1.1 | Scaffold Tauri v2 + React + TS + Vite + Tailwind; build rodando nos 3 SOs que você usa | 3 | — |
| 1.2 | Tokens de design (cores, espaçamento, raios, sombras, tipografia) e 6 primitivos de UI | 4 | 1.1 |
| 1.3 | SQLite com `sqlx`, migrations, schema inicial (flows, nodes, edges, runs, steps, events) | 4 | 1.1 |
| 1.4 | Event log append-only + canal de eventos Tauri core→front, com tipos compartilhados | 4 | 1.3 |
| 1.5 | Camada de comandos Tauri tipada (um módulo, zero lógica de negócio na UI) | 3 | 1.4 |
| 1.6 | `ARCHITECTURE.md` e `DECISIONS.md` iniciais; regra ESLint que proíbe `fetch` na UI | 2 | 1.1 |

**DoD da fase:** app abre, escreve e lê do SQLite, emite e recebe eventos tipados, build limpo.

---

## Fase 2 — Terminal vivo (M1) (35–45 h)

| # | Tarefa | h |
|---|---|---|
| 2.1 | Módulo `pty/`: spawn com cwd/env/args, streaming de bytes, resize, kill | 6 |
| 2.2 | Componente xterm.js com fit, ANSI correto, scrollback e busca | 5 |
| 2.3 | Bind bidirecional PTY ↔ xterm via eventos (sem polling), com backpressure | 4 |
| 2.4 | Injeção de texto com fila e trava de escrita pendente (código do S1, agora arquitetado) | 4 |
| 2.5 | Persistência de transcript em arquivo + ponteiro no SQLite; **redaction de segredos na escrita** | 4 |
| 2.6 | Extrair `PtyManager` do Tauri com `EventSink` testável | 3 |
| 2.7 | Protocolo IPC local autenticado, versionado e limitado (`docs/PTY_DAEMON.md`) | 4 |
| 2.8 | Modo `--pty-daemon`: ownership de PTY, registry atômico e replay de transcript | 6 |
| 2.9 | Cliente Tauri: boot/attach/list/write/resize/kill/shutdown via daemon | 5 |
| 2.10 | Reconexão após restart, detecção de órfão por PID + start-time e escolhas de saída | 4 |
| 2.11 | Unix socket macOS/Linux + named pipe Windows, permissões e testes por plataforma | 3 |
| 2.12 | Vista Chat local sobre o PTY: mensagens, comandos e código em cards, composer ligado ao mesmo stdin e alternância para terminal bruto, sem chamadas de LLM | 4 |

**DoD:** você roda um agente CLI real dentro da janela do app e interage normalmente por 30 min sem
travar, perder bytes ou vazar memória. Depois fecha completamente o processo Tauri, confirma que o
daemon e o agente preservam o mesmo PID, reabre o app, recebe replay + stream ao vivo e continua a
digitar. `Sair e encerrar agentes` elimina daemon e filhos; crash do daemon classifica sobreviventes
como órfãos sem anexar nem matar um PID reciclado.

---

## Fase 3 — Canvas e inspector (M2) (38–46 h)

| # | Tarefa | h |
|---|---|---|
| 3.1 | React Flow: canvas sem limites artificiais, pan/zoom proporcional de 0,1%–1600% (estilo Miro), `Cmd/Ctrl+roda` sobre terminais, grid, snapping e undo/redo | 6 |
| 3.2 | Os 9 tipos-base da spec + Pasta + Unificador, com formas e cores distintas, em modo compacto e expandido | 8 |
| 3.3 | Três tipos de aresta (execução / supervisão / contexto) + legenda; quatro handles, linha/seta e editor de direção operacional | 6 |
| 3.3a | Ordem hierárquica das arestas de execução (`1..N`), rótulo visível, edição e validação estrutural no canvas | 2 |
| 3.3b | Unificador transitivo: um único vínculo inclui o componente no grupo; união entre Unificadores mescla os grupos sem duplicar arestas | 2 |
| 3.4 | Nó `agent` com terminal embutido; resize livre, dimensões persistidas e dois modos de expansão: card flutuante sobre o fluxo ou espaço livre mais próximo | 5 |
| 3.5 | Inspector flutuante: abrir/fechar, redimensionar, empilhar (pin), `Esc` e `Cmd+Enter` | 5 |
| 3.6 | Editores por tipo: identity, prompt (com `{{var}}` destacado), rule, artifact, context | 6 |
| 3.6a | Botão de gatilho em todo Prompt: manual, atraso, ordem hierárquica ou término de agente; configuração persistida | 2 |
| 3.7 | **Resolvedor de prompt**: identidade + regras + artefatos + contexto + prompt → texto final, com preview e estimativa de tokens | 5 |
| 3.7a | Play manual na aresta Prompt↔Agente: resolver contexto efetivo, bracketed paste no PTY ativo, feedback e evento auditável | 2 |
| 3.8 | Serialização do fluxo (JSON com `schemaVersion`), autosave, import/export | 4 |
| 3.9 | Múltiplos fluxos e terminais concorrentes; associação `flowId → nodeId → terminalId`, recuperação de órfãos e persistência de posição/tamanho | 6 |
| 3.10 | Registry de adaptadores CLI separado de backend/modelo; presets Codex, Claude, Gemini, Aider, Grok Build, Kimi Code, OpenCode e custom; GLM e DeepSeek via OpenCode | 5 |

**Estado em 2026-08-15:** 3.1–3.4, 3.3a, 3.3b, 3.7, 3.7a, 3.8, 3.9 e 3.10 estão
funcionais. A tarefa 3.5 iniciou com inspector sobreposto, redimensionável, cards fixáveis para
comparação, abas Editar/Histórico/Conexões, `Esc` e `Cmd/Ctrl+Enter`. 3.7/3.7a compartilham um
resolvedor único e já oferecem preview final, variáveis, tokens e play manual. O editor semântico
das arestas persiste direção e ordem e aponta duplicidades/lacunas. A matriz detalhada está em
`docs/REQUIREMENTS.md`.
3.8 já exporta/importa JSON por diálogo nativo, valida schema e referências no core e não concede
acesso genérico ao filesystem para a webview.
3.9 já possui catálogo persistente, criação/troca de fluxo, restauração do fluxo ativo e isolamento
das sessões por `flowId + nodeId`; renomear/excluir e a apresentação avançada do catálogo ficam
como ergonomia restante do M2.

**DoD:** você monta visualmente o fluxo completo do critério de aceite nº1 da spec e vê o prompt
final resolvido de cada agente antes de rodar qualquer coisa. Pode manter vários fluxos, abrir
vários terminais do mesmo ou de diferentes CLIs, afastar-se no canvas sem limite prático e
redimensionar livremente os componentes sem perder posição ou tamanho ao reabrir.
As arestas de execução exibem sentido e numeração persistentes, e o canvas aponta ordens inválidas
antes que o usuário tente iniciar o run.

> **Portão G1:** aqui vale parar e usar o app por alguns dias só como "terminal multi-agente
> manual", sem orquestração. É o teste mais barato de saber se a UI é agradável de verdade.

---

### Contrato das arestas de execução

- A ponta desenhada e a direção operacional são propriedades distintas. Uma aresta de execução
  persiste `direction: forward | reverse | bidirectional`, tomando `source → target` como
  `forward`. A UI deve tornar o sentido inequívoco com setas nas pontas correspondentes.
- Toda aresta de execução persiste `executionOrder`, inteiro positivo exibido sobre a linha.
  `1`, `2`, `3` representam a ordem global do fluxo no MVP; números duplicados ou lacunas
  bloqueiam Executar e mostram o problema diretamente nas arestas envolvidas.
- Supervisão e contexto não recebem `executionOrder`, pois não avançam o cursor sequencial.
- Alterar a geometria ou o lado do handle nunca muda direção nem ordem. Copiar uma aresta copia sua
  configuração, mas a validação exige renumerar antes da execução quando houver conflito.
- `bidirectional` pode formar ciclos. O editor sinaliza o ciclo, e o motor só permite executá-lo
  sob os orçamentos globais de passos/tempo; orçamento atingido pausa o run, sem abort silencioso.
- O Unificador não é uma etapa executável. Ele resolve um grupo lógico: cada componente precisa de
  apenas uma aresta até o Unificador; Unificadores conectados formam um único grupo transitivo.
  Antes de validar ou executar, o motor expande o grupo em associações efetivas e preserva as
  arestas originais para auditoria. Remover o único vínculo remove o componente do grupo.
- Todo Prompt persiste um gatilho: `manual`, `delay`, `hierarchy` ou `terminal_completion`.
  `delay` usa deadline derivado de `run.startedAt`, não um `sleep` em memória; `hierarchy` usa a
  ordem validada do fluxo; `terminal_completion` referencia um agente associado e dispara somente
  após evento de conclusão confirmado pela `CompletionStrategy`, correlacionado ao run e step.
  Silêncio isolado do terminal nunca é considerado conclusão. No MVP cada gatilho dispara no
  máximo uma vez por run; ambiguidades, agente sem sessão ou conclusão inconclusiva pausam o run.

## Fase 4 — Execução orquestrada (M3) (32–40 h)

| # | Tarefa | h |
|---|---|---|
| 4.1 | Máquina de estados em Rust, transições explícitas, cada transição emite evento | 6 |
| 4.2 | `CompletionStrategy` com as 4 variantes + selo de "término inferido" na UI | 6 |
| 4.3 | Executor sequencial: valida `executionOrder`, percorre `1..N`, respeita direção forward/reverse/bidirectional, resolve prompt, injeta e aguarda término | 8 |
| 4.3a | Validador do grafo: lacunas, ordens duplicadas, ciclos bidirecionais e destinos inalcançáveis; diagnóstico no canvas | 3 |
| 4.3b | Scheduler event-driven dos gatilhos de Prompt: deadline persistido, cursor hierárquico e evento de conclusão correlacionado por run/step/terminal | 4 |
| 4.4 | Orçamentos (passos, tempo de parede, correções) com pausa — nunca abort silencioso | 4 |
| 4.5 | Controles: Pausar, Assumir controle, Abortar, Reverter | 4 |
| 4.6 | Feedback visual de execução no canvas (halo, progresso na borda, contador de passo) | 3 |

**Estado em 2026-08-15:** 4.1 iniciou com a máquina de estados Rust, transições explícitas,
rejeição de saltos inválidos e gravação append-only antes de atualizar a projeção em memória.
4.2 possui os quatro detectores incrementais, configuração persistida por agente, indicador no
terminal e selo explícito de término inferido para IdleTimeout. O runtime que cria Runs, alimenta
os detectores e conduz as transições começou: `ActiveStepRuntime` aceita output/exit/FS/tick e o
`ActiveStepRegistry` roteia o formato real de `DaemonEvent` por `terminalId`, com ownership único e
conclusão idempotente. O executor sequencial da 4.3 criará/removerá esses passos e persistirá seus
eventos no Run. A etapa 4.3a agora possui compilador puro do grafo: ordena as arestas, respeita
`forward`/`reverse`/`bidirectional`, bloqueia ordem ausente, duplicada, lacunas e destinos
inalcançáveis, além de sinalizar ciclos sem ocultar o plano que será protegido por orçamento. A
base de 4.4 também está pronta: limites validados de passos, relógio e correções devolvem motivo
explícito de pausa antes de permitir que o run ultrapasse o orçamento. O agregado sequencial de
4.3 já une plano, cursor, orçamento e `ActiveStepRuntime`: impede dois passos simultâneos no mesmo
run, exige prompt resolvido não vazio e só avança após conclusão correlacionada por run/step. Runs
e Steps agora possuem ciclo persistente real no SQLite; cada criação, conclusão e mudança de
status grava seu evento causal na mesma transação. A próxima fatia liga esse agregado ao comando
Tauri, à escrita bracketed-paste no daemon e ao resolvedor de prompts da UI. **Integração
concluída nesta fatia:** o topo do canvas possui `Executar`; a UI prepara o texto resolvido e
recusa variável pendente/terminal ausente, o core recompila o plano e confere o destino antes de
gravar o Run, e o prompt é injetado no PTY com bracketed paste. O stream push do daemon alimenta
simultaneamente xterm e `ActiveStepRegistry`; conclusão confirmada persiste o Step e dispara a
próxima etapa, enquanto exit code não zero falha o Run. O core agora possui ticker de 250 ms
enquanto há Runs ativos. Também existe um `TriggerScheduler` puro para `manual`, `delay`,
`hierarchy` e `terminal_completion`: deadline é absoluto, hierarquia usa o cursor, conclusão exige
`agentId` correlacionado e cada Prompt dispara no máximo uma vez. O scheduler agora está conectado
ao lançamento: deadlines são persistidos como `prompt.trigger_scheduled`, o ticker inicia etapas
atrasadas, o cursor libera hierarquia e a conclusão registra o agente antes de avaliar dependências.
O clique global libera manualmente a primeira etapa; uma etapa manual posterior muda o Run para
`awaiting_human`. A garantia conjunta do `IdleTimeout` só fica completa quando o watcher `notify`
de 5.1 alimentar atividade real de filesystem. A próxima fatia é 4.5: pausar, retomar/assumir
controle e abortar de forma persistida. **4.5 avançou:** o topo exibe controles durante o Run.
Pausar congela detector e scheduler sem matar o agente; Assumir controle faz a mesma pausa e grava
`run.human_control_taken`; Retomar rearma o relógio de quietude e libera uma etapa manual pendente;
Abortar remove o runtime, encerra somente o PTY ativo e persiste Step falho + Run `aborted`. O
controle Reverter permanece para M5, pois depende de snapshots reais do repositório-sombra.
**4.6 concluída:** eventos `orq://run` projetam o estado diretamente no agente correspondente.
Cards abertos e ícones minimizados exibem halo por estado; execução pulsa, pausa/espera/falha têm
cores distintas, o cabeçalho mostra estado + `etapa/total` e uma barra na borda inferior materializa
o progresso. A UI não infere execução pela saída textual do CLI.
**5.1 concluída:** cada etapa inicia um watcher `notify` recursivo no `cwd` antes da injeção do
prompt e o encerra junto com a etapa. Eventos são agrupados após 300 ms de quietude, deduplicados e
classificados. A atividade real alimenta o `IdleTimeout`; lotes estruturados entram no event log e
são emitidos por push. Globs graváveis são editáveis por agente. Mudança observada dentro do `cwd`,
mas fora da allowlist, grava `security.write_scope_violation`, alerta e pausa o Run. A observação é
detectiva: caminhos fora do `cwd` exigem a sandbox de SO do M6.
**5.2 concluída:** o serviço `vcs::VcsService` extrai o spike S3 para um repositório-sombra
reutilizável, com `GIT_DIR` bare próprio por workspace sob `<dados-do-app>/shadow/<workspaceId>`
(identidade UUIDv5 estável derivada do caminho canônico). `snapshotBefore` roda imediatamente antes
da injeção do prompt e `snapshotAfter` só depois da conclusão do passo, aguardando o debounce do
watcher (350 ms) e parando a observação antes de congelar o estado. Cada snapshot é um commit
`--allow-empty` no repositório-sombra com trailers `orq-run`/`orq-step`/`orq-node`/`orq-verdict`
(quando houver veredito), nunca toca `HEAD`/índice/stash/branches do usuário e exclui `.git` do
workspace observado. Ambos os SHAs ficam em `steps.snapshot_before`/`snapshot_after`. Falha ao
criar qualquer um dos dois snapshots grava `vcs.snapshot_failed`, marca o passo como falho e pausa
o Run — nunca segue silenciosamente. Uma API de diff (`VcsService::diff`, `git diff --name-status`
estruturado) já existe para a 5.3, mas nenhuma UI de histórico foi construída ainda.

**DoD:** fluxo linear numerado de 3 etapas roda no sentido configurado, do início ao fim sem
intervenção; direção reversa é respeitada, ciclos bidirecionais ficam sob orçamento, e você consegue
interromper e assumir o teclado a qualquer momento.

---

## Fase 5 — Supervisão (M4) (26–34 h) — **o coração do produto**

| # | Tarefa | h |
|---|---|---|
| 5.1 | **Concluído:** watcher `notify`, debounce 300 ms, classificação, IdleTimeout e pausa por escopo | 5 |
| 5.2 | **Concluído:** snapshot antes/depois de cada passo (código do S3, arquitetado) | 4 |
| 5.3 | **Concluído:** montador de pacote de evidências: diff truncado por arquivo + N linhas do transcript + etapa do plano + saída dos comandos de verificação (5.4) | 7 |
| 5.4 | **Concluído:** runner de comandos determinísticos (`test`, `lint`, `build`) com captura de resultado | 4 |
| 5.5 | **Concluído:** chamada do supervisor em headless com contrato JSON estrito + validação por schema + 1 retentativa | 5 |
| 5.6 | **Concluído:** aplicação do veredito: injetar correção, avançar plano, escalar ao humano | 5 |
| 5.7 | **Concluído:** contador de correções por etapa e escalonamento forçado no limite | 3 |

**Risco principal:** o pacote de evidências estourar a janela de contexto. Trate truncamento como
requisito desde o primeiro dia, não como otimização — sumarize por arquivo quando o diff for grande.

**Estado em 2026-08-15:** `evidence::build_evidence_package` monta run/step/nó/prompt do passo,
diff truncado por arquivo (`VcsService::diff_evidence`: `--name-status` + `--numstat` + patch
individual por arquivo, com `omitted_files` além de um teto e cada patch cortado em N linhas com
marcador explícito) e a cauda do transcript (busca a partir do fim do arquivo, sem carregar tudo em
memória, ajustada para não cortar uma linha ao meio). Resolve sozinho `cwd`/`nodeId`/SHAs a partir
do `stepId`; snapshot ou `cwd` ausentes viram um diff vazio com `diffNote` explicando o motivo, em
vez de erro — o pacote também serve para explicar por que um passo pausou. `verification` é
preenchido de verdade pela 5.4 (`verification::run_verification_commands`): roda cada comando
configurado em sequência (nunca em paralelo), dentro do `cwd` do nó, via shell (`sh -c`/`cmd /C`),
com timeout individual (120 s padrão) que mata e marca o comando sem travar os demais, e cauda
truncada de stdout/stderr (4 KB padrão) igual à política do transcript. Falha ao iniciar um comando
vira um resultado com a mensagem de erro, nunca aborta a lista. Exposto como comando Tauri
`get_step_evidence` (agora recebendo `verificationCommands`) para inspeção manual. Os limites de
truncamento (20 arquivos, 60 linhas de patch por arquivo, 8 KB de transcript, 120 s/4 KB por comando
de verificação) são um ponto de partida documentado em ADR, não medição final.
**5.5 concluída:** `supervisor::call_supervisor` roda um CLI já autenticado fora do PTY interativo
(mesmo tipo de adaptador do agente, em modo não-interativo/headless), entrega o prompt por stdin e
exige de volta um único objeto JSON. O contrato é o próprio tipo Rust — `SupervisorVerdict` é um
enum com tag `verdict` (`approve`/`request_changes`/`escalate`) e campos obrigatórios por variante
(`correctionInstructions` só existe se `request_changes`, `escalationReason` só se `escalate`), então
`serde` já rejeita qualquer JSON fora do contrato sem precisar de um validador de schema externo.
Uma resposta inválida ganha exatamente uma retentativa, com o erro anexado ao prompt; falhar de novo
é `SupervisorError::InvalidVerdict`, nunca uma aprovação assumida. `supervisor::build_prompt` monta o
prompt a partir do `EvidencePackage` (5.3/5.4) serializado mais as instruções fixas do contrato.
Exposto como comando Tauri `call_step_supervisor` (monta evidência + chama o supervisor em um único
passo) para inspeção manual; persistir o veredito, decidir avançar/corrigir/escalar e contar
correções por passo é a 5.6.
**5.6 concluída:** `OrchestrationService::finish_step` liga o laço inteiro. Um passo bem-sucedido só
consulta o supervisor quando o `PreparedStep` correspondente traz `supervisor` configurado
(`program`/`args`/`verificationCommands`, novo campo opcional — sem ele a aprovação continua
implícita, o comportamento anterior à 5.6). O veredito é sempre persistido primeiro
(`steps.supervisor_verdict_json`, `status` `passed`/`needs_fix`) e logado
(`supervisor.verdict_recorded`) antes de qualquer decisão. `approve` reaproveita o avanço de cursor
e o lançamento do próximo passo já existentes. `request_changes` verifica o orçamento de correções
da 4.4 (`RunBudget.maxCorrections`); sob orçamento, relança o mesmo leg — sem avançar o plano — com
um prompt construído a partir da instrução do supervisor mais o prompt original do nó como contexto;
orçamento esgotado vira escalonamento forçado. `escalate` (explícito ou forçado) grava
`supervisor.escalated` e põe o run em `awaiting_human`. Uma falha da própria chamada ao supervisor
(timeout, veredito inválido mesmo após a retentativa da 5.5) nunca vira aprovação silenciosa: grava
`supervisor.call_failed` e pausa o run, a mesma política já usada para falha de snapshot. A troca de
`step_index` de `cursor + 1` para um contador de lançamentos do run (`ADR-025`) evita colisão de
índice tanto nessas correções quanto num caso de aresta `Loop` que já existia sem teste. Decisões
completas em `docs/DECISIONS.md` (ADR-024 a ADR-026).
**5.7 concluída:** o orçamento de correções da 4.4 (`RunBudget.maxCorrections`) que a 5.6 ligou é
global ao run — soma correções de qualquer etapa. A 5.7 acrescenta um segundo contador, independente
e por `edge_id` (`ManagedRun.step_corrections`), para o caso que o global não cobre: uma etapa
específica presa numa mesma tarefa, mesmo que o run como um todo ainda tenha orçamento sobrando.
`apply_correction` checa o limite por etapa antes do global — mesmo número configurado
(`RunBudget.maxCorrections`, sem novo campo/API) — e escala com uma mensagem que diz qual dos dois
orçamentos estourou (`"limite de correções desta etapa atingido (N/max)"` vs. `"limite de correções
do run atingido"`). O contador de uma etapa zera quando ela é aprovada, para que uma volta seguinte
de `Loop` pelo mesmo leg comece do zero. O evento `supervisor.correction_requested` passou a levar
`edgeId`, `stepCorrectionCount` e `stepCorrectionLimit`; `supervisor.escalated` passou a levar
`edgeId`. Decisão registrada em `docs/DECISIONS.md` (ADR-027); a UI que preenche `supervisor` por
passo (ADR-024) e a UX de retomada de um run `awaiting_human` (nota nas Pendências) ficam como
próximas fatias — a Fase 5 está com todas as tarefas da tabela concluídas.

**DoD:** o critério de aceite nº4 da spec passa: `request_changes` gera prompt novo automaticamente,
e após 3 correções o run pausa sozinho.

---

## Fase 6 — Histórico e catálogo (M5) (20–26 h)

| # | Tarefa | h |
|---|---|---|
| 6.1 | **Concluído:** commits-sombra por passo, com trailers de run/step/node/agente e índice dos arquivos/pastas alterados | 4 |
| 6.2 | **Concluído:** botão global **Histórico** no topo: timeline consolidada, filtros por fluxo/run/agente/data/arquivo e acesso aos diffs | 5 |
| 6.2a | **Concluído:** aba **Histórico** do inspector: mesma timeline filtrada pelo agente/componente selecionado, com arquivo, pasta, data e hora | 3 |
| 6.3 | **Concluído:** diff viewer lado a lado, navegável entre snapshots | 6 |
| 6.4 | **Concluído:** step detail: prompt enviado, transcript, evidências vistas, veredito com justificativa | 4 |
| 6.5 | **Concluído:** catálogo de tarefas: tabela filtrável de runs com agentes, arquivos, tempo, custo estimado | 5 |
| 6.6 | **Concluído:** reverter workspace para snapshot de qualquer passo, com confirmação | 3 |

**Estado em 2026-08-15:** commit-sombra por passo com trailers `runId`/`stepId`/`nodeId`/rótulo do
agente/veredito já existe desde a 5.2 (`VcsService::snapshot_before`/`snapshot_after`), e o diff
estruturado entre dois SHAs (`VcsService::diff`) desde a 5.3. A 6.1 fecha a lacuna que faltava para
qualquer tela de histórico começar a consumir isso: consultas para *listar* passos, não só ler um
por vez. `Store::list_run_steps` devolve os passos de um run na ordem do plano (`step_index`);
`Store::list_node_steps` devolve os passos de um agente do mais recente para o mais antigo,
atravessando runs diferentes, ordenado por `rowid` porque `step_index` só é comparável dentro do
mesmo run. Nenhuma das duas grava um novo timestamp: data/hora continuam vindo do evento persistido
(`step.started`/`step.completed`), como já dizia o contrato de atribuição do histórico abaixo, não
de uma coluna nova em `steps`. Exposto como comandos Tauri `list_run_steps`/`list_node_steps` e um
terceiro, `get_step_diff`, que devolve o índice completo (não truncado, ao contrário de
`get_step_evidence`) de arquivos alterados via `VcsService::diff` entre os dois snapshots do passo —
`[]`, nunca erro, quando um dos dois SHAs ainda não foi gravado. Os três ainda não têm consumidor na
UI, no mesmo padrão que `get_step_evidence`/`call_step_supervisor` já seguiam antes de ligados a
algo visível.
**6.2 concluída:** o botão **Histórico** do topo (antes desabilitado, placeholder desde o M2) abre
`HistoryPanel`, um painel modal com a timeline consolidada. Nova consulta `Store::
list_history_entries` (comando Tauri `list_history_entries`) traz todos os passos de todos os
fluxos, mais recente primeiro, já com nome do fluxo e status/horário do run — as consultas da 6.1
não atravessam fluxos sozinhas. Filtro por fluxo/agente/status é feito na UI sobre a lista já
carregada; filtro por data compara o dia de `runStartedAt` (granularidade por run, não por passo,
mesma razão do ADR-028); filtro por arquivo busca sob demanda (`get_step_diff`, com cache em
memória) só nos passos que já passaram pelos outros filtros, com debounce de 260 ms e teto de 200
passos por busca — decisão registrada no `ADR-029`, já que nenhuma das duas alternativas
(pré-computar o índice de todo o histórico, ou parametrizar filtro no SQL) se justificava para o
volume de uma instalação local. Selecionar uma linha mostra prompt completo, veredito do supervisor
(quando houver, decodificado do mesmo `SupervisorVerdict` da 5.5/5.6) e a lista de arquivos
alterados. Suite Rust: 92 → 93 testes; frontend verificado por `tsc -b` e `vite build` limpos — sem
verificação interativa em navegador real neste ambiente (sem display/extensão Chrome disponível),
então a interação em runtime (abrir o painel, aplicar filtros, ver diffs de verdade) ainda não foi
exercitada manualmente.
**6.2a concluída:** a aba Histórico do inspector (antes um texto fixo "No M5...") virou
`NodeHistoryTab`: a mesma consulta `list_history_entries` do botão global (6.2), filtrada no
cliente por `nodeId` — nenhum dado novo fabricado, nenhuma segunda fonte de verdade. Cada linha
mostra etapa, fluxo, data/hora (do run, mesma granularidade do ADR-029) e status; clicar expande
inline o prompt completo, o veredito do supervisor (se houver) e a lista de arquivos alterados com
sua pasta (`get_step_diff`, 6.1, buscado sob demanda e cacheado por `stepId`). Um botão "Abrir
histórico completo" leva ao `HistoryPanel` inteiro (6.2) já com este agente pré-selecionado, para
quando filtro por fluxo/status/data ou o diff completo fizerem falta — `HistoryPanel` ganhou
`initialNodeId` para isso. `App.tsx` trocou o antigo `historyOpen: boolean` por `historyRequest:
{ nodeId? } | undefined`, compartilhado entre o botão do topo e cada inspector aberto. Decisão de
reusar `list_history_entries` em vez do `list_node_steps` que a 6.1 previa para esta aba registrada
no `ADR-030` — `list_node_steps` continua existindo, testada, só não é o que esta tela acabou
consumindo. Sem mudança no core Rust: suite Rust permanece em 93 testes; frontend verificado por
`tsc -b`/`vite build` limpos, mesma ressalva de teste interativo do 6.2.
**6.3 concluída:** `VcsService::file_patch` (novo) devolve o patch completo — não truncado, ao
contrário do resumo de `diff_evidence` (5.3) — de um único arquivo entre dois SHAs, exposto como
comando Tauri `get_file_patch` com um teto de segurança de 4.000 linhas (`FILE_PATCH_MAX_LINES`,
bem maior que o da 5.3, porque quem olha a tela quer o arquivo inteiro). `DiffViewer` (novo,
`src/history/`) busca esse patch e usa `parseUnifiedDiff` (novo, `src/history/diffParser.ts`) para
reorganizar os hunks em duas colunas alinhadas — sem recalcular o diff no cliente, só reformatando
o que o `git diff --unified=3` do core já produziu; blocos consecutivos de linhas removidas/
adicionadas são pareados posicionalmente, o mesmo princípio de visualizadores split simples, sem
realce intra-linha. Navegação ←/→ percorre os arquivos alterados do passo (a lista já vinha de
`get_step_diff`, 6.1). Integrado ao `HistoryPanel` (6.2): selecionar um passo já seleciona seu
primeiro arquivo automaticamente, e a lista de arquivos vira clicável para trocar de arquivo.
`NodeHistoryTab` (6.2a) não ganhou o viewer — largura insuficiente no card do inspector — mas seu
botão "Abrir histórico completo" agora leva a essa experiência completa. Suite Rust: 93 → 95 testes
(`file_patch` cobrindo patch completo sem truncar e respeitando o teto de linhas); parser de diff
verificado manualmente contra quatro casos (modificação pareada, arquivo novo, arquivo removido,
marcador de fim de arquivo sem nova linha) antes de entrar no código — este projeto não tem test
runner de frontend configurado (nenhuma dependência de teste em `package.json`), então a verificação
ficou nesse script descartável mais `tsc -b`/`vite build` limpos, sem suite automatizada permanente
para TypeScript. Decisão de parsear um diff unificado em vez de buscar conteúdo bruto dos dois lados
e diferenciar no cliente registrada no `ADR-031`.
**6.4 concluída:** o veredito do supervisor agora vem com a evidência que o fundamentou, congelada,
não reconstruída. Migração `0003` acrescenta `steps.supervisor_evidence_json`; `record_supervisor_
verdict` (5.6) passou a receber e persistir o `EvidencePackage` (5.3/5.4) serializado no mesmo
instante do veredito — nunca reconstruído depois, porque re-rodar comandos de verificação poderia
produzir um resultado diferente do que realmente fundamentou a decisão (`ADR-032`). `evaluate_step`
devolve o pacote junto do veredito para isso. Exposto em `StepRecord`/`HistoryEntry`, sem comando
Tauri novo. `HistoryPanel` ganhou abas no painel de detalhe — Resumo (conteúdo anterior), Evidências
e Transcript. A aba Evidências (`EvidenceView`, novo) mostra o diff truncado que o supervisor viu de
fato (distinto do diff completo do `DiffViewer`/6.3, que busca ao vivo), os comandos de verificação
com exit code e saída, e a cauda do transcript vista na hora. A aba Transcript (`TranscriptView`,
novo) busca sob demanda uma cauda bem mais generosa (200 KB, `get_step_transcript`, novo comando
Tauri) que a do pacote de evidências (8 KB) — aqui é para um humano ler, não para caber no contexto
do supervisor. `NodeHistoryTab` não ganhou as abas — mesmo raciocínio de espaço da 6.3, seu botão
para o histórico completo já cobre isso. Suite Rust: 95 → 96 testes (`record_supervisor_verdict`
congelando o veredito e a evidência juntos, recuperáveis tanto por `get_step` quanto por
`list_history_entries`); frontend verificado por `tsc -b`/`vite build` limpos, mesma ressalva de
teste interativo das fatias anteriores.
**6.5 concluída:** `HistoryPanel` ganhou um segundo modo (Timeline/Catálogo, alternado no cabeçalho).
`RunCatalog` (novo, `src/history/`) agrupa os mesmos `HistoryEntry` da 6.2 por `runId`, no cliente —
nenhuma consulta nova no core, mesmo raciocínio da 6.2a (`ADR-030`/`ADR-033`). Cada linha do catálogo
mostra fluxo, status do run, quando começou, agentes distintos que participaram, número de passos,
tempo total (soma de `durationMs` dos passos) e uma estimativa de tokens (mesma heurística de ~4
caracteres por token já usada no preview do inspector, somada sobre os prompts enviados). Não é
custo em dinheiro: cada CLI de agente tem seu próprio provedor/tabela de preços que este app não
enxerga (autenticação pertence ao CLI, ADR-006) — rotulado "Tokens (estimado)", não "custo", para não
fabricar uma cifra que o produto não pode saber. "Arquivos" não virou coluna: contá-los exigiria um
`git diff` por passo de cada run listado, caro para uma tabela (`ADR-033`); clicar numa linha do
catálogo volta para a Timeline já filtrada por aquele run, onde os arquivos de cada passo continuam
disponíveis via `DiffViewer` (6.3). Sem mudança no core Rust — suite permanece em 96 testes; frontend
verificado por `tsc -b`/`vite build` limpos, mesma ressalva de teste interativo das fatias anteriores.
**6.6 concluída — Fase 6 completa.** `VcsService::revert_to_snapshot` (novo) reverte o work-tree de
um nó para um SHA de snapshot-sombra exato: `reset --hard` no repositório-sombra, que também remove
arquivos criados depois do alvo (algo que um `checkout -- .` sozinho não faria), sem jamais tocar
`.git` do workspace do usuário (não é rastreado pelo repositório-sombra) nem seu HEAD/índice reais —
só o `--git-dir` sombra é resetado. Antes de sobrescrever qualquer coisa, sempre cria um snapshot de
segurança do estado atual (`--allow-empty`, mesmo padrão dos snapshots de passo): nenhum revert é
uma via de mão única, reverter para o `safetySha` desfaz o revert. Exposto como comando Tauri
`revert_workspace_to_sha`, recebendo o SHA alvo diretamente (não um `stepId` + fase) para o mesmo
comando cobrir tanto reverter para `snapshotBefore`/`snapshotAfter` de um passo quanto desfazer um
revert anterior. `RevertControls` (novo) entra na aba Resumo do `HistoryPanel`: dois botões (antes/
depois deste passo) com o mesmo padrão de confirmação de dois cliques já usado por "Sair e encerrar
agentes" em `App.tsx` — sem diálogo nativo do navegador — e um aviso explícito para conferir que
nenhum agente está rodando naquele workspace antes de confirmar, já que o comando não detecta isso
sozinho (`ADR-034`). Suite Rust: 96 → 99 testes, com atenção extra à segurança: restaura conteúdo e
remove arquivo criado depois do alvo, nunca toca `.git` do workspace mesmo com um `.git` falso
plantado no teste, e reverter para o `safetySha` restaura exatamente o estado anterior ao primeiro
revert. Frontend verificado por `tsc -b`/`vite build` limpos, mesma ressalva de teste interativo das
fatias anteriores — a operação não foi exercitada manualmente contra um workspace real.

**DoD:** critérios de aceite 6 e 7 da spec passam. Você consegue explicar para outra pessoa por que
o supervisor tomou determinada decisão, só olhando a tela. No inspector de um agente é possível
ver todos os passos atribuídos a ele e abrir cada alteração por arquivo; no botão global do topo é
possível navegar pelo histórico completo sem precisar selecionar um nó.

### Contrato de atribuição do histórico

- O Git-sombra registra o estado observado do workspace antes e depois de cada `Step`; o trailer do
  commit contém `runId`, `stepId`, `nodeId`, nome do agente e estratégia de conclusão.
- SQLite guarda horário, duração, prompt, eventos e vínculo agente↔passo. Git guarda conteúdo e
  diffs. As duas projeções são ligadas pelos mesmos IDs; nenhuma tela interpreta logs soltos.
- Arquivo e pasta são derivados do diff entre os dois SHAs. Data/hora vêm do evento persistido,
  não do mtime, que pode mudar por ferramentas externas.
- No executor sequencial do MVP, mudanças entre os snapshots do passo são atribuídas ao agente
  ativo. Se humano ou múltiplos agentes escreverem simultaneamente no mesmo workspace, a UI usa
  **“observado durante o passo”**, não afirma autoria criptográfica. Atribuição forte concorrente
  exige worktrees isoladas ou serialização de escrita por workspace.

---

## Fase 7 — Segurança (M6) (16–22 h)

| # | Tarefa | h |
|---|---|---|
| 7.1 | **Concluído:** proxy local com allowlist de domínios por nó; bloqueios registrados e pausam o run | 6 |
| 7.2 | **Concluído:** segredos no keychain do SO (`keyring`), injeção em runtime, nunca em JSON | 4 |
| 7.3 | **Concluído:** redaction de segredos em transcript, log e evidências (testes de regressão obrigatórios) | 4 |
| 7.4 | **Concluído (5.1):** escopo de escrita por agente (globs) com alerta e pausa ao violar | 4 |
| 7.5 | **Concluído:** `SECURITY.md` honesto: o que cada camada garante e o que exige sandbox de SO | 3 |

**Estado em 2026-08-16:** 7.3 já estava parcialmente pronta desde uma fatia anterior —
`security::redact`/`StreamingRedactor` (regex para `api_key=`/`Authorization: Bearer`/`sk-ant-`/`sk-`/`AIza`,
resistente a segredo cortado entre dois chunks do PTY) já protegia o transcript persistido em
`daemon::sessions::stream_output`. A lacuna real era `verification::run_one`: `stdout_tail`/
`stderr_tail` de comandos de verificação (`npm test`, `cargo build`, etc.) iam crus para
`CommandOutcome` — que vira o pacote de evidências (prompt do supervisor) e a aba Evidências do
Histórico — sem passar pelo redactor. Agora passam. Novo teste de regressão confirma que um comando
que ecoa `API_KEY=`/`Authorization: Bearer` não vaza em nenhum dos dois. 7.4 já estava coberta desde
a 5.1 (watcher classifica fora do `writable_globs`, grava `security.write_scope_violation` e pausa o
run) — só não tinha essa referência cruzada registrada aqui.
**7.1 concluída:** `proxy::ProxyService` (novo módulo) abre um listener HTTP/HTTPS local dedicado por
`terminal_id` — não um proxy compartilhado — porque só assim um bloqueio é atribuível a um nó sem
precisar inspecionar de qual processo veio a conexão. Deliberadamente **não** faz MITM/decifra TLS:
para `CONNECT` (o caminho comum, toda chamada HTTPS de um CLI de agente), só o `Host` da própria
linha `CONNECT` é olhado antes de abrir o túnel — o conteúdo nunca é interceptado, então não precisa
gerar/confiar num certificado raiz local. Fora da allowlist: `403` para HTTP, ou a conexão `CONNECT`
nunca chega a ser tunelada para HTTPS. Allowlist vazia = sem restrição (mesmo padrão "opt-in, não
opt-out" do `writable_globs`) — bloquear tudo por padrão quebraria todo agente na primeira chamada à
API do próprio provedor. `commands::spawn_pty` abre o proxy **antes** do processo nascer e injeta
`HTTP_PROXY`/`HTTPS_PROXY`/variantes minúsculas no `env` do filho — cobre todo terminal, orquestrado
ou iniciado manualmente pelo botão "Iniciar", ao contrário do watcher (5.1), que só liga durante um
passo orquestrado; a política de rede é propriedade do processo, não de um passo. Bloqueio dispara
`OrchestrationService::handle_domain_blocked` (mesmo desenho de `handle_filesystem_batch`): grava
`security.domain_blocked`, emite `orq://security`, e pausa o run ativo daquele terminal quando existe
um. Proxy é encerrado em todo caminho de fim do terminal (`kill_pty`, `terminate_node_sessions`, saída
natural do processo via `DaemonEvent::Exited`). Allowlist por nó exposta no inspector (novo campo
`allowedDomains`, mesmo padrão textarea do `writableGlobs`, vazio = sem restrição). Suite Rust: 100 →
106 testes — 5 cobrindo o proxy (túnel `CONNECT` permitido de ponta a ponta, bloqueio com evento,
allowlist vazia, coringa de subdomínio, substituição de listener ao reiniciar) e 1 de regressão para
a redação da 7.3. Frontend verificado por `tsc -b`/`vite build` limpos, mesma ressalva de teste
interativo das fatias anteriores.
**7.2 concluída:** novo módulo `secrets` embrulha a crate `keyring` (Keychain no macOS, Credential
Manager no Windows, Secret Service no Linux, escolhidos via feature por `cfg(target_os)` no
`Cargo.toml`). Só três funções: `set_secret`/`delete_secret`/`resolve_secret` — a última
`pub(crate)`, nunca exposta como comando Tauri, porque o valor só deve sair do keychain dentro de
`commands::spawn_pty`, nunca de volta para o frontend. O contrato "nunca em JSON" é literal: o
layout do canvas (`allowed_domains`/`writable_globs` já seguem o mesmo padrão) só grava o *nome* da
variável de ambiente em `secretKeys`; o valor nunca atravessa `serde_json`/SQLite. `spawn_pty`
resolve cada nome configurado direto do keychain e injeta no `env` do processo-filho, no mesmo ponto
em que já injeta `HTTP_PROXY` da 7.1 — uma chave sem valor salvo é ignorada, não falha o spawn.
Inspector ganhou uma seção "Segredos": adicionar chama `set_node_secret` imediatamente (não fica em
estado local esperando o botão Salvar geral, para o valor não sobreviver mais tempo que o
necessário na memória do processo do frontend); a lista mostra só os *nomes* configurados, nunca um
valor. Suite Rust: 106 → 108 testes — cobrem o contrato que não depende de um keychain real
respondendo (chave vazia rejeitada antes de tocar o backend; o mesmo par nó+chave sempre mapeia
para a mesma conta), não o keychain de verdade, que exigiria desbloqueio interativo indisponível em
CI. Frontend verificado por `tsc -b`/`vite build` limpos, mesma ressalva de teste interativo — em
particular, o fluxo de "gravar no Keychain do macOS de verdade e reiniciar o agente com a variável
presente" não foi exercitado manualmente neste ambiente.
**7.5 concluída — Fase 7 completa.** `docs/SECURITY.md` reescrito de placeholder futuro ("será
expandido em M6") para descrição presente e honesta de cada camada implementada nesta fase — proxy
de domínio, keychain, redação, escopo de escrita — sempre pareada com o que especificamente ela
**não** garante, incluindo a lacuna explícita de sandbox de processo de SO, ainda fora de escopo.

**DoD:** critérios 8 e 9 da spec passam. Com o Wi-Fi desligado, a UI funciona inteira.

---

## Fase 8 — Acabamento (M7) (16–22 h)

| # | Tarefa |
|---|---|
| 8.1 | **Concluído:** paleta de comandos (⌘/Ctrl K) |
| 8.2 | **Concluído:** tema escuro real |
| 8.3 | **Concluído:** animações do inspector |
| 8.4 | **Concluído (fases anteriores):** estados vazios com orientação |
| 8.5 | **Concluído:** atalhos, com painel de descoberta (`?`) |
| 8.6 | **Concluído:** onboarding de 60 segundos |
| 8.7 | **Concluído:** empacotamento e instalador |

**Estado em 2026-08-16:** 8.4 já estava coberta pelas fases de Histórico/Canvas — timeline, catálogo,
conexões do inspector e o canvas vazio já tinham mensagem + CTA (ex.: "Nenhuma execução ainda / Rode
um fluxo para começar", botão "Adicionar agente" no canvas vazio); só faltava esta referência cruzada
registrada aqui, nenhum código novo necessário.
**8.7 concluída:** `npm run desktop:build` (`tauri build`) produz `Orquestrador IA.app` e
`Orquestrador IA_0.1.0_aarch64.dmg` sem configuração adicional — build release limpo em ~1m40s neste
ambiente (macOS/aarch64, com Xcode Command Line Tools já presentes). Instalador não assinado/
notarizado (fora de escopo sem uma Apple Developer ID); suficiente para "monta e roda" local.
**8.1/8.5/8.6 concluídas:** três componentes novos, autocontidos (`src/CommandPalette.tsx`,
`src/ShortcutsHelp.tsx`, `src/Onboarding.tsx`), sem estado novo no core — tudo client-side. A paleta
(⌘/Ctrl K) reusa as mesmas funções que os botões da topbar já chamam (`addNode`, `startRun`,
`importFlow`, `exportFlow`, abrir Histórico/atalhos/introdução): nenhuma ação nova, um segundo
caminho mais rápido até elas, com busca fuzzy simples por substring. Atalhos ganharam um painel de
descoberta (tecla `?`, ou botão redondo "?" na topbar) listando tudo que já existia disperso pelo
código (copiar/colar/duplicar, Delete, Esc, pan/zoom) mais os dois novos. Onboarding é 4 passos
curtos, mostrado uma vez (persistido em `localStorage`, não no core — é estado do dispositivo, não do
fluxo), reaberto a qualquer momento pela paleta de comandos. Frontend verificado por `tsc -b`/
`vite build` limpos, mesma ressalva de teste interativo das fatias anteriores.
**8.2 concluída — Fase 8 completa, planejamento completo.** Tema escuro real via tokens CSS: `:root`
define ~39 variáveis (superfície em camadas, texto em camadas, borda em camadas, acento, sucesso/
erro) com os valores claros atuais, e `:root[data-theme="dark"]` redefine as mesmas variáveis — 162
usos de `var(--...)` substituindo hex cru pelo arquivo. Deliberadamente fora do escopo do token: todo
`.terminal-*` (o terminal é sempre escuro, por design, contraste proposital com o shell claro — ver
direção visual no topo deste documento) e as cores por tipo de nó (`identity`/`prompt`/`condition`/
etc.), que são categóricas, não de superfície. Preferência persistida em `localStorage["orq.theme"]`
(mesmo raciocínio do onboarding — estado de dispositivo, não de fluxo, ver `ADR-037`), com fallback
para `prefers-color-scheme` na primeira vez. Alternável pelo botão "☀/☾" na topbar ou pela paleta de
comandos. Suite Rust inalterada (108 testes, mudança só de frontend); `tsc -b`/`vite build` limpos.

**DoD:** um dev que nunca viu o app monta e roda o primeiro fluxo sem você explicar nada.

---

## Fase 9 — Dinâmica de canvas e automação entre agentes

Pedido do usuário depois da Fase 8 (não estava no escopo original): os objetos de contexto no canvas
(identidade/regra/artefato/contexto/pasta) e os mecanismos de automação (supervisor/condição) estavam
desconectados de como o uso real acontece — terminal morto até "Iniciar", pasta vinculada sem
isolamento de verdade, contexto só chegando ao agente via um nó de prompt disparado manualmente, e
nenhuma forma de dois agentes reagirem um ao outro automaticamente. Plano completo em
`/Users/dev/.claude/plans/sleepy-moseying-sunset.md`.

| # | Tarefa |
|---|---|
| 9.1 | **Concluído:** shell sempre ativo antes de "Iniciar" |
| 9.2 | **Concluído:** jail real via Seatbelt (macOS) + watcher de fallback em terminais manuais |
| 9.3 | **Concluído:** contexto vinculado enviado automaticamente ao agente |
| 9.4 | **Concluído:** artefato gerado via IA do terminal |
| 9.5 | **Concluído:** papel de supervisor explícito na aresta |
| 9.6 | **Concluído:** relay reativo entre terminais |

**Estado em 2026-08-16 — Fase 9 completa.** **9.1:** `TerminalPane.tsx` sobe um shell puro
(`provider: "shell"`) assim que o nó monta, antes de qualquer clique em "Iniciar" — novo estado
`"shell"` (distinto de `"running"`, não conta como agente rodando pra fins de execução orquestrada);
"Iniciar" encerra esse shell e relança com o provider real no mesmo card. **9.2:** módulo novo
`src-tauri/src/sandbox/` gera um perfil Seatbelt (SBPL) por spawn quando um nó "pasta" vinculado tem o
checkbox "Jail" habilitado — nega tudo por padrão, libera leitura só do necessário pro binário rodar e
escrita só da pasta + um tmpdir de sessão. Validado empiricamente nesta sessão via `sandbox-exec`
direto + `log show` confirmando `deny(1)` real a nível de kernel fora da pasta — não é código
derivado do `ai-jail` do Fabio Akita (GPL-3.0, trazido pelo usuário como referência): reimplementação
própria, mais simples, sem o loop de PTY dele (que colidiria com `daemon/sessions.rs`). Limitação
documentada em `docs/SECURITY.md`: CLIs baseadas em Node (`codex`) ainda travam sob o perfil — por
isso é opt-in por pasta, nunca padrão. Fora do macOS, `orchestrator::start_manual_watcher` estende o
watcher de write-scope (antes só cobria runs orquestrados) pra também vigiar terminais manuais
(detectar + encerrar, sem reverter — não há snapshot-sombra prévio pra um terminal manual). **9.3:**
`resolveAgentContextBundle` (`state/promptResolver.ts`) resolve o mesmo bundle de contexto vinculado
que `resolvePrompt` já usava, mas sem depender de um nó de prompt; `TerminalPane.tsx` envia
automaticamente uma vez por sessão do agente (logo após o processo real subir, nunca no shell
pré-"Iniciar"), e reenvia (debounced 1.5s) se o contexto mudar com o agente já rodando. **9.4:** botão
"Gerar via IA" no inspector de artefato (`NodeInspector.tsx`) envia uma instrução pro agente vinculado
e rodando; versão simples (resposta aparece no terminal dele pra colar manualmente) — captura
automática (`onAssistantReply`) foi construída de qualquer forma pra servir de base pro relay (9.6).
**9.5:** aresta de supervisão ganhou `supervisorRole` (`"source"`/`"target"`, escolhido no menu da
aresta) — antes disso a supervisão era puramente cosmética: `classifyEdge` só coloria a linha,
`SupervisorStepConfig` (já implementado no backend desde a Fase 5) nunca era populado a partir de dados
reais da UI. `App.tsx`'s `startRun` agora resolve o agente supervisor via `resolveSupervisorAgent` e
monta o `SupervisorStepConfig` de verdade. **9.6:** novo tipo de aresta `"relay"` (nunca inferido por
tipo de nó, sempre escolhido explicitamente), com instrução livre + direção; dispara automaticamente
via o mesmo canal `onAssistantReply` sempre que o agente emissor termina uma resposta (detecção de
"atividade concluída" já existente do modo Chat), escrevendo a instrução + a resposta capturada
diretamente no terminal do agente receptor. Corte de circuito simples (máx. 8 disparos/60s por sessão
de canvas) contra um loop A↔B de relays cruzados. Suíte Rust: 113 testes (5 novos em `sandbox::`), 0
falhas; `tsc -b`/`vite build` limpos em cada fase. Teste manual (jail com agente real, execução
orquestrada com supervisor, relay entre dois agentes) ainda pendente do usuário — não visualmente
verificável nesta sessão.

---

## Testes

| Tipo | Onde | O que cobre |
|---|---|---|
| Unitário Rust | `orchestrator/`, `vcs/`, `security/` | transições de estado, truncamento, redaction, allowlist |
| Integração | `pty/` + `watcher/` | um CLI fake determinístico que imprime marcadores e edita arquivos |
| Contrato | veredito do supervisor | JSON Schema + fixtures de saída malformada |
| E2E Playwright | 1 fluxo completo | montar fluxo → executar → correção → pausa → histórico |

**Crie cedo um "agente falso"**: um script que simula um CLI de IA (imprime, demora, edita arquivos,
às vezes erra). Sem ele, cada teste custa tokens e leva minutos. Isso paga por si já na Fase 4.

---

## Riscos, em ordem de gravidade

| Risco | Impacto | Mitigação |
|---|---|---|
| Detecção de término não confiável | Mata o laço automático | S2 na Fase 0; headless como padrão |
| Loop de correção degradando o código | Queima tokens e piora o repo | Limite rígido + snapshot revertível + verificação por testes |
| Contexto estourado no pacote de evidências | Supervisor cego ou caro | Truncamento e sumarização desde 5.3 |
| CLIs mudando de interface | Quebra a integração | Camada `provider` isolada, uma implementação por CLI |
| Escopo inflando (é muita coisa) | Projeto nunca termina | Nada fora dos critérios de aceite entra antes do MVP fechar |
| Solo + tempo fragmentado | Perda de contexto entre sessões | `DECISIONS.md` atualizado ao fim de cada sessão; tarefas de 1–3 h |

---

## Sequência de trabalho recomendada com o Codex

1. Um prompt por tarefa da tabela, com o número e o DoD colados junto.
2. Ao fim de cada fase, peça um relatório: feito, pendente, decisões tomadas sozinho, como testar.
3. Revise você mesmo tudo que envolva PTY, timing, concorrência e redaction — é onde o modelo mais
   escreve código plausível e errado.
4. Commit por tarefa. `DECISIONS.md` atualizado antes de fechar a sessão.

---

## Resumo de esforço

| Fase | h |
|---|---|
| 0 — Spikes | 12–20 |
| 1 — Fundação | 18–24 |
| 2 — Terminal + daemon | 35–45 |
| 3 — Canvas | 40–50 |
| 4 — Execução | 24–30 |
| 5 — Supervisão | 26–34 |
| 6 — Histórico | 20–26 |
| 7 — Segurança | 16–22 |
| 8 — Acabamento | 16–22 |
| **Total** | **207–273** |

Corte de emergência, se precisar de algo demonstrável rápido: Fases 0 → 1 → 2 → 3 → 4 → 5 entregam
o produto de verdade em ~130–170 h. Histórico e segurança podem virar v1.1 — **desde que** o
snapshot revertível da 5.2 fique de pé, porque sem ele um agente errado destrói trabalho sem volta.
