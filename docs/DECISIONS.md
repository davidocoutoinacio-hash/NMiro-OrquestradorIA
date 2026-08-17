# Registro de decisoes

## ADR-028 — Pasta de trabalho exige novo PTY

**Status:** aceito — 2026-08-15

O diretório de trabalho é aplicado no `spawn` do PTY; não há uma forma segura de alterar externamente
o `cwd` de um processo já iniciado. Ao editar o agente ou vinculá-lo a um componente Pasta, a interface
sinaliza a divergência e oferece **Reiniciar na pasta**. A ação recria somente o PTY pertencente ao nó,
sem procurar ou sinalizar processos externos. O motor de execução resolve o `cwd` efetivo a partir da
Pasta vinculada, em vez de consultar apenas o valor bruto persistido no agente.

## ADR-001 — Core Rust proprio, LangGraph como referencia

**Status:** aceito — 2026-08-15

LangGraph sera apoio conceitual para grafo de estados, checkpoint, interrupcao e retomada. Nao sera
dependencia de runtime. Um processo Python adicional aumentaria a superficie de empacotamento e
criaria um caminho potencial para chamadas de rede fora dos agentes CLI. O core Rust implementara
uma maquina pequena, explicita e orientada a eventos.

## ADR-002 — Fase 0 antes da interface

**Status:** aceito — 2026-08-15

O repositorio comeca pelos spikes S1, S2 e S3 definidos em `Plano.md`. O scaffold Tauri completo
so avanca depois do portao G0, porque PTY, deteccao de termino e snapshots sao riscos existenciais.

## ADR-003 — Headless como padrao

**Status:** aceito — 2026-08-15

`ProcessExit` sera o padrao recomendado. PTY interativo continua necessario para controle humano,
mas automacao nao dependera da aparencia instavel do prompt de cada CLI. `IdleTimeout` exige tambem
quietude do watcher e sempre marca o termino como inferido.

## ADR-004 — Repositorio-sombra com Git CLI no spike

**Status:** aceito para o spike — 2026-08-15

S3 usara inicialmente o Git CLI com `--git-dir` e `--work-tree`, o mecanismo que precisa ser
validado. A implementacao final encapsulara `gix` ou `git2`; a escolha sera feita com dados de
corretude e desempenho do spike, evitando incorporar cedo uma biblioteca grande.

## ADR-005 — Workspace do produto separado do checkout LangGraph

**Status:** aceito — 2026-08-15

`langgraph/` e material de referencia e permanece um repositorio aninhado ignorado. O produto vive
na raiz, com historico proprio. Nenhum codigo do LangGraph sera copiado sem necessidade e revisao
de licenca.

## ADR-006 — Autenticacao pertence ao CLI do provedor

**Status:** aceito — 2026-08-15

O orquestrador inicia o comando oficial de autenticacao no PTY e reutiliza a sessao persistida pelo
proprio CLI. Ele nao implementa OAuth do provedor nem captura tokens. Segredos configurados pelo
usuario fora do CLI serao referenciados pelo keychain e injetados somente no processo-filho.

## ADR-007 — Baseline visual funcional antes dos componentes finais

**Status:** aceito — 2026-08-15

A Fundacao usa canvas quente, grid de pontos e estado vazio funcional. O icone gerado e temporario
e sera revisado no M7. Controles cujo caminho critico ainda nao existe permanecem desabilitados.

## ADR-008 — Event log protegido pelo SQLite

**Status:** aceito — 2026-08-15

`events` e append-only por triggers de banco, alem das restricoes da API Rust. A sequencia por run
e atribuida dentro do proprio `INSERT`. Isso reduz a possibilidade de auditoria ser alterada por um
bug futuro e evita a corrida obvia de `SELECT MAX` seguido por um `INSERT` separado.

## ADR-009 — IDs de terminal definidos antes do spawn

**Status:** aceito — 2026-08-15

A UI gera um UUID e o envia no pedido de spawn. Assim ela consegue filtrar eventos desde o primeiro
byte, sem uma corrida entre a saida inicial do shell e a resposta do comando Tauri. O core rejeita
IDs vazios ou duplicados. O UUID nao concede autoridade; comandos continuam validados pelo manager.

## ADR-010 — Daemon local possui os PTYs

**Status:** aceito — 2026-08-15

Reconexao real apos restart do processo desktop exige que outro processo preserve o descritor
mestre do PTY. O produto adicionara um modo headless no mesmo binario (`--pty-daemon`), acessado por
Unix socket no macOS/Linux e named pipe no Windows. Fechar ou reiniciar a UI nao mata agentes;
shutdown explicito pode encerra-los. O IPC e autenticado, limitado e versionado. Detalhes e testes
de aceite estao em `docs/PTY_DAEMON.md`.

O trabalho pertence a Fase 2/M1, expandindo a antiga tarefa 2.6. O M3 consumira uma abstracao de
terminal ja resiliente e nao sera responsavel por manter processos vivos. O cutover sera atomico do
ponto de vista da UI: o manager in-process continua funcional ate cliente e daemon cobrirem
spawn/write/resize/kill/attach; nenhum controle aponta para uma implementacao parcial.

## ADR-011 — Adaptador CLI e backend de modelo sao conceitos separados

**Status:** aceito — 2026-08-15

O produto nao usara `provider` como sinonimo de executavel. Um no escolhe um adaptador CLI e pode
escolher/configurar separadamente o backend/modelo oferecido por esse CLI. Grok Build (`grok`),
Kimi Code (`kimi`) e OpenCode (`opencode`) entram como presets. GLM/Z.AI entra como backend de uma
ferramenta oficialmente compativel, inicialmente OpenCode, pois nao ha um unico "GLM CLI" oficial.
Nao existe limite de sessoes por preset; cada `nodeId` tem sua propria sessao.

## ADR-012 — Canvas ilimitado e geometria persistida

**Status:** aceito — 2026-08-15

O canvas nao restringe coordenadas de nos e oferece zoom amplo, seguindo o modelo espacial do Miro.
Nos e terminais podem ser redimensionados livremente, respeitando somente tamanhos minimos de uso.
Viewport, posicao e dimensoes serao persistidos com o fluxo no M2.

## ADR-013 — Inspector edita o documento; histórico apenas projeta o event log

**Status:** aceito — 2026-08-15

O inspector flutuante e uma camada sobre o canvas e pode manter cards fixados lado a lado. Editar e
Conexoes operam diretamente sobre nos/arestas do documento persistido. Historico nunca mantem uma
lista paralela no front: enquanto runs/steps do M5 nao existem, a aba informa honestamente essa
ausencia; depois ela sera uma projecao do event log append-only. `Esc` fecha, `Cmd/Ctrl+Enter` salva
e nenhum modal bloqueia o canvas.

## ADR-014 — Arquivos de fluxo passam por comandos dedicados do core

**Status:** aceito — 2026-08-15

Importar/exportar nao concede plugin de filesystem nem caminhos arbitrarios ao front. O core usa
dialogo nativo via `rfd` e comandos estreitos. Importacao limita o arquivo a 10 MiB, aceita somente
`schemaVersion: 1`, valida IDs unicos, tipos, providers, geometria finita, modos de expansao e
referencias das arestas antes de uma persistencia transacional. Cancelar nao altera o fluxo; a UI
bloqueia substituicao enquanto houver PTY ativo para nao produzir sessoes sem no correspondente.

## ADR-015 — Trocar de fluxo nao encerra terminais

**Status:** aceito — 2026-08-15

`active_flow_id` e persistido no SQLite, enquanto o daemon continua dono de todos os PTYs. A UI
salva antes da troca, recarrega a projecao selecionada e filtra sessoes pelo `flowId` exato. Voltar
ao fluxo reanexa o mesmo terminal/PID. Criar fluxo usa UUID; importar remapeia IDs de nodes, edges e
`afterAgentId`, pois IDs continuam globais no schema normalizado. Essa remocao de colisao preserva
isolamento sem exigir uma migracao prematura para chaves compostas.

## ADR-016 — Repositorio-sombra usa o diretorio de dados do app, nao `~/.orq`

**Status:** aceito — 2026-08-15

O prompt de continuidade sugeria `~/.orq/shadow/<workspaceId>` como raiz do repositorio-sombra. O
produto ja possui uma raiz de dados por SO via `dirs::data_dir()` (`daemon::default_data_dir`,
usada pelo `orq.db`, transcripts e socket/token do daemon). Introduzir `~/.orq` criaria uma segunda
raiz de dados sem motivo, divergindo de macOS/Linux/Windows e do padrao ja testado no daemon. `vcs`
usa `<data_dir>/shadow/<workspaceId>`, mesma raiz do restante do app, com `workspaceId` sendo um
UUIDv5 estavel derivado do caminho canonico do workspace (namespace fixo do produto), evitando
problemas de espacos/acentos no nome do diretorio e preservando o mesmo id entre execucoes.

## ADR-017 — Snapshot-sombra e Git CLI empacotado em `vcs::VcsService`

**Status:** aceito — 2026-08-15

A etapa 5.2 extrai o spike `spikes/shadow_probe.rs` para `src-tauri/src/vcs/mod.rs`, mantendo Git
CLI (nao `gix`/`git2`) por ora: a pendencia de escolha de biblioteca permanece aberta, mas o Git CLI
ja esta validado pelo spike e pelos novos testes de integracao, e trocar de biblioteca no meio da
5.2 aumentaria o risco sem necessidade. Cada snapshot roda `git --git-dir <sombra> --work-tree
<workspace> add -A` seguido de `commit --allow-empty` com trailers estruturados
(`orq-run`/`orq-step`/`orq-node`/`orq-verdict`), sempre com `GIT_DIR`/`GIT_WORK_TREE`/
`GIT_INDEX_FILE` removidos do ambiente do processo filho para nunca herdar contexto ambiente. `.git`
do workspace observado e excluido explicitamente do snapshot via pathspec `:(exclude)`, alem da
exclusao nativa do Git para diretorios `.git`. `--allow-empty` evita que um passo sem mudancas vire
falha de snapshot. Chamadas concorrentes para o mesmo workspace sao serializadas por um
`tokio::sync::Mutex` interno por `workspaceId`, guardando o unico indice do `GIT_DIR` sombra
daquele workspace. Uma API de diff (`VcsService::diff`, baseada em `git diff --name-status`) fica
pronta para a etapa 5.3, sem nenhuma superficie de UI nova nesta fatia.

## ADR-018 — `snapshotAfter` aguarda a janela de debounce do watcher antes de congelar o estado

**Status:** aceito — 2026-08-15

`ActiveStepRuntime`/`ActiveStepRegistry` removem o passo do registro assim que detectam conclusao,
mas o watcher `notify` da 5.1 ainda pode ter um lote de eventos em debounce (300 ms) quando isso
acontece. Para evitar congelar um estado de disco potencialmente incompleto, `finish_step` aguarda
`WATCHER_STABILIZE_MS` (350 ms, a janela de debounce mais uma margem) antes de parar o watcher e
disparar `VcsService::snapshot_after`. Isso atrasa levemente a transicao entre passos mas garante
que o snapshot reflita o lote final de escrita observado pelo watcher, e nao apenas o instante exato
da deteccao de termino (ex.: `ProcessExit` disparando antes de o SO liberar a ultima escrita para o
`notify`).

## ADR-019 — Falha de snapshot pausa o Run com evento explicito, sem novo estado de Step

**Status:** aceito — 2026-08-15

Snapshot antes ou depois de um passo pode falhar (workspace removido, git indisponivel, permissao).
Em vez de criar um novo status de `Step`, a falha reaproveita `status = 'failed'`, grava
`vcs.snapshot_failed` (com `stepId`, `phase` e o erro) e pausa o Run via `set_run_status(...,
"paused")`, marcando `ManagedRun.paused = true` para o ticker nao tentar avancar um Run que a UI
ainda nao viu pausar. Isso segue o mesmo contrato ja usado para falha de injecao de prompt
(`daemon.write`) e para violacao de escopo do watcher: nunca abortar silenciosamente, sempre deixar
um evento causal e um Run pausavel/retomavel pelo humano.

## ADR-020 — Limites iniciais de truncamento do pacote de evidencias

**Status:** aceito, sujeito a revisao — 2026-08-15

A 5.3 precisa de um numero concreto desde o primeiro dia (Plano.md trata truncamento como requisito,
nao otimizacao), mas nenhum supervisor real ainda consumiu um pacote para calibrar por dados. Os
`EvidenceLimits` padrao sao: 20 arquivos por diff (excedentes entram so em `omitted_files`, sem
custo de processo por arquivo), 60 linhas de patch unificado por arquivo (com marcador explicito de
corte) e 8 KB de cauda de transcript (lido por `seek` a partir do fim, sem carregar o arquivo
inteiro). Esses tres numeros cobrem um pacote de poucas dezenas de KB no pior caso comum, uma ordem
de grandeza abaixo de janelas de contexto de LLM tipicas, com folga para o restante do prompt do
supervisor. Ficam como constantes nomeadas e configuraveis por chamada (`EvidenceLimits`), nao
hardcoded, exatamente para serem recalibradas quando a 5.5 rodar contra um supervisor real.

## ADR-021 — Runner de verificacao usa shell do SO, sequencial, sem persistencia de comandos

**Status:** aceito — 2026-08-15

A 5.4 precisa rodar comandos arbitrarios (`npm test`, `cargo build`, etc.) configurados pelo
usuario, o que exige um shell (`sh -c` no Unix, `cmd /C` no Windows) para suportar `&&`, pipes e
variaveis como o usuario normalmente escreveria. Isso e uma superficie de execucao de comando
arbitrario por natureza — nao introduz um risco novo em relacao ao PTY do proprio agente, que ja
executa CLIs arbitrarios; a diferenca e que aqui a lista de comandos vem de configuracao do
usuario/supervisor, nao de um agente de IA. Comandos rodam em sequencia, nunca em paralelo, para
que builds/tests com efeitos colaterais (ex.: build antes de test) respeitem a ordem configurada e
para que a saida de um nunca se misture com a de outro. Cada comando tem timeout individual (120 s
padrao); estourar o limite mata o processo e produz um `CommandOutcome` explicito em vez de travar
o runner. `run_verification_commands` recebe a lista pronta do chamador — a 5.4 nao adiciona
persistencia nem UI para configurar quais comandos rodar por no/passo, porque o formato exigido so
fica claro quando a 5.5 definir o contrato do supervisor; o comando Tauri `get_step_evidence` aceita
`verificationCommands` ad-hoc para inspecao manual enquanto isso.

## ADR-022 — Contrato do veredito e o proprio tipo Rust, sem validador de schema externo

**Status:** aceito — 2026-08-15

A 5.5 pede "validacao por schema" para a resposta do supervisor. Em vez de adicionar uma
dependencia de JSON Schema (nenhuma existe no projeto hoje; `serde`/`serde_json` ja bastam para
tudo que foi construido ate aqui), `SupervisorVerdict` e um enum internamente tagueado
(`#[serde(tag = "verdict")]`) com uma variante de dados por veredito: `Approve { summary }`,
`RequestChanges { summary, correctionInstructions }`, `Escalate { summary, escalationReason }`.
`serde` ja rejeita deserializacao se `verdict` nao for um dos tres valores conhecidos, ou se faltar
um campo obrigatorio daquela variante especifica — exatamente a garantia que um validador de schema
externo daria, sem nova dependencia e com o compilador Rust reforcando o mesmo contrato do lado de
quem consome o veredito (nao ha como ler `correctionInstructions` de um `Approve` sem o compilador
acusar). Reavaliar apenas se um contrato futuro precisar de validacoes que `serde` nao expressa bem
(ex.: regex em campo, minimo/maximo numerico) — nao e o caso do veredito atual.

## ADR-023 — Supervisor chamado fora do PTY interativo, prompt por stdin, uma retentativa

**Status:** aceito — 2026-08-15

O supervisor precisa de uma resposta estruturada (JSON), o que colide com o PTY interativo: ANSI,
prompts de shell e bracketed paste (M1) existem para uma interface humana, nao para capturar uma
saida maquina-legivel de forma confiavel. `supervisor::call_supervisor` roda o CLI como processo
comum (`std::process::Command`, fora do daemon de PTY), escreve o prompt inteiro no stdin e le
stdout ate o processo terminar ou estourar o timeout (180 s padrao) — o mesmo padrao de
spawn+drenagem em threads+`try_wait()` em loop ja usado pela 5.4, reaproveitado aqui porque resolve
o mesmo problema (um pipe cheio trava o filho se ninguem le do outro lado enquanto se espera um
timeout). A leitura tenta primeiro o stdout inteiro como JSON; se um CLI "conversar" antes/depois do
objeto (banners, texto solto), um varredor consciente de strings/escapes localiza o primeiro objeto
`{...}` balanceado, em vez do recorte ingenuo por primeiro/ultimo `{`/`}` que quebraria com `}`
dentro de uma string do proprio veredito (ex.: um trecho de codigo citado no `summary`). Resposta
invalida ganha exatamente uma retentativa (o numero exigido pela 5.5), com o erro de parse e a
saida anterior anexados ao prompt; falhar de novo e `SupervisorError::InvalidVerdict`, nunca uma
aprovacao presumida. A escolha de programa/args e do chamador (mesmo modelo de `SpawnPtyRequest` do
M1) — a 5.5 nao adiciona um novo registry de adaptadores CLI para o supervisor.

## ADR-024 — Configuracao do supervisor viaja no `PreparedStep`, opcional

**Status:** aceito — 2026-08-15

Pendencia deixada pela 5.5: onde `program`/`args`/`verification_commands` do supervisor sao
configurados por passo. A 5.6 resolve reaproveitando exatamente o mecanismo que ja existe para
`completion`/`trigger`: um novo campo `supervisor: Option<SupervisorStepConfig>` em `PreparedStep`,
preenchido pelo chamador de `start_execution_run` junto com o resto do passo preparado, em vez de um
schema persistido novo ou um campo no no Supervisor/Comando do canvas. `#[serde(default)]` faz
`None` o padrao: um passo sem supervisor configurado mantem a aprovacao implicita de antes da 5.6,
entao nenhum fluxo existente muda de comportamento so por a 5.6 ter sido ligada. Isso adia — nao
resolve — a decisao de UI sobre *como* um humano associa um no Supervisor/Comando a um passo; so
formaliza o formato que essa futura tela vai preencher. Reavaliar se o mesmo supervisor precisar
revisar varios passos com config identica (hoje cada `PreparedStep` repete a config inteira).

## ADR-025 — `step_index` conta lancamentos do run, nao posicao no plano

**Status:** aceito — 2026-08-15

`steps.step_index` e `UNIQUE (run_id, step_index)` (migracao 0001). Ate a 5.6, todo lancamento de
passo usava `cursor + 1` como indice — correto enquanto cada lancamento avancava o cursor em
exatamente um. A 5.6 introduz um segundo caso: correcao (`request_changes`) relanca o mesmo leg
*sem* avancar o cursor, para que `next_leg()` mire o leg certo de novo. Repetir `cursor + 1" nesse
caso colidiria com o `step_index` do passo original — a mesma colisao latente ja existia, sem teste
que a exercitasse, para aresta `Loop` (o cursor volta a 0 a cada ciclo). A correcao e um contador
proprio em `ManagedRun` (`steps_launched`), incrementado a cada `launch_leg` e usado como
`step_index`, independente de cursor/leg. Para o caso comum (sem `Loop`, sem correcao) o numero
gerado e identico ao anterior; a mudanca so muda o valor observado nesses dois casos, que antes
violariam a constraint UNIQUE — bug latente e nunca exercitado para `Loop`, e o que a 5.6 teria
introduzido de novo para correcao se o indice continuasse preso ao cursor.

## ADR-026 — Aplicar o veredito nao dirige `AgentExecutionState` alem de `Supervising`

**Status:** aceito — 2026-08-15

`state_machine.rs` (4.1) ja define `Approved | NeedsFix | Escalated | AwaitingHuman` como estados
formais alcancaveis a partir de `Supervising`, com testes cobrindo a transicao completa. Na pratica
`ActiveStepRuntime` — dono da instancia de `AgentStateMachine` — e removido do
`ActiveStepRegistry` no instante em que a conclusao e produzida (`registry.rs::handle_daemon_event`/
`tick`), entao nenhuma instancia sobrevive ate o veredito do supervisor chegar. Reconstruir uma
instancia em `Supervising` exigiria manter o runtime vivo por todo o tempo da chamada headless ao
supervisor (potencialmente minutos, ADR-023) dentro do registry hoje dedicado a passos com PTY
ativo, ou serializar/repetir a sequencia de transicoes anteriores — nenhuma das duas com beneficio
sobre o que ja existe. A 5.6 aplica o veredito do mesmo jeito que pause/resume/abort ja fazem desde
a 4.5: `steps.status` (`passed`/`needs_fix`) e `runs.status` (`running`/`awaiting_human`/`paused`)
mais eventos especificos (`supervisor.verdict_recorded`, `supervisor.correction_requested`,
`supervisor.escalated`, `supervisor.call_failed`) no event log, sem instanciar `AgentStateMachine`.
Os estados formais continuam validos como documentacao do contrato e cobertos por seus proprios
testes; religar a maquina de fato exige decidir primeiro por quanto tempo um passo "concluido mas
ainda sob supervisao" deve ocupar o registry, o que nao faz parte do escopo da 5.6.

## ADR-027 — Contador de correcoes por etapa e um segundo orcamento, independente do orcamento global

**Status:** aceito — 2026-08-15

A 5.6 ligou `RunBudget.maxCorrections` (4.4, `BudgetTracker::before_correction`/`record_correction`)
como um teto *global*: soma toda correcao de qualquer etapa do run. Isso nao cobre o que a tabela da
Fase 5 pede para a 5.7 — "contador de correcoes por etapa" — porque um run com muitas etapas
diferentes, cada uma pedindo uma ou duas correcoes saudaveis, esgotaria esse orcamento global e
escalaria mesmo sem nenhuma etapa individual estar de fato presa. Os dois problemas sao distintos:
o global protege o custo/tempo agregado do run; o por-etapa protege contra um agente especifico
girando em torno da mesma tarefa. A 5.7 acrescenta `ManagedRun.step_corrections: HashMap<edge_id,
u32>`, um segundo contador checado *antes* do global em `apply_correction` — o sinal mais especifico
primeiro, com uma mensagem de escalonamento que diz qual dos dois estourou. Reaproveita o mesmo
`RunBudget.maxCorrections` como teto por etapa, em vez de introduzir um novo campo/API: nao ha hoje
UI que configure isso, e o unico valor usado em qualquer lugar do projeto (testes, front) ja e 3 —
inventar um segundo numero sem um caso de uso concreto que os diferencie seria complexidade
antecipada. `step_corrections` vive na mesma camada efemera do `ManagedRun` (perdida num restart,
igual ao resto do estado de execucao em memoria — M5 ainda nao cobre retomada apos crash) e e zerada
quando aquela etapa e aprovada, para uma volta seguinte de `Loop` pelo mesmo leg comecar do zero.
Reavaliar se um caso real pedir tetos diferentes por etapa vs. run — nesse momento `RunBudget` ganha
um campo novo e `ManagedRun.budget` (guardado desde a 5.7 exatamente para ler o teto configurado,
que `BudgetTracker` nao expunha) ja fornece o lugar certo para lê-lo.

## Pendencias de decisao

- escolher `gix` ou `git2` apos S3 (ADR-017 mantem Git CLI por ora; reavaliar quando o pacote de
  evidencias da 5.3 tiver requisitos de performance mais claros);
- decidir se modo interativo entra no MVP apos os resultados S1/S2 por CLI;
- recalibrar os limites do ADR-020/ADR-023 com pacotes de evidencias e respostas de supervisor reais
  assim que houver um supervisor de verdade em uso continuo (a 5.6 ja liga o laco completo, falta
  volume real de execucoes);
- desenhar a tela/no que preenche `SupervisorStepConfig` (ADR-024) por passo — a 5.6 entrega o
  contrato do lado do core, sem consumidor na UI ainda, no mesmo padrao que `call_step_supervisor`
  (5.5) e `get_step_evidence` (5.3/5.4) ja seguiam;
- decidir a UX de retomada de um run `awaiting_human` apos escalonamento (5.6): hoje `resume_execution_run`
  reusa a elegibilidade normal do gatilho, que para gatilhos ja disparados (delay/hierarquia/
  terminal_completion, cada um dispara no maximo uma vez por run) nao relanca o passo escalado
  sozinho — so um comando futuro dedicado (ou abortar o run) resolve isso.
- validar `HistoryPanel`/`NodeHistoryTab`/`DiffViewer`/`EvidenceView`/`TranscriptView`/`RunCatalog`/
  `RevertControls` (6.2 a 6.6, toda a Fase 6) interagindo de verdade num navegador/no app Tauri —
  este ambiente não tinha display/extensão Chrome disponível, então a verificação ficou em
  `tsc -b`/`vite build` limpos, revisão manual do código e (para o revert, 6.6) testes Rust
  dedicados de segurança, não em uso real da tela contra um workspace de verdade;
- pré-computar/persistir contagem de arquivos por run se um catálogo com essa coluna se mostrar
  necessário (ADR-033 explica por que a 6.5 não fez isso ao vivo); ganhar telemetria real de uso por
  provedor se/quando fizer sentido, para substituir a estimativa de tokens por prompt por algo mais
  próximo de custo real (mesmo ADR);
- dar a `OrchestrationService` uma API de "este workspace está em uso agora" se o aviso textual do
  revert (6.6, `ADR-034`) se mostrar insuficiente para evitar reverter por baixo de um agente ativo.
- considerar realce intra-linha (palavra a palavra) no `DiffViewer` (6.3) se a comparação por linha
  inteira se mostrar insuficiente para diffs de linhas longas com pequenas mudanças no meio; e dar
  ao `parseUnifiedDiff` uma suite de verdade se/quando o projeto adotar um test runner de frontend
  (hoje verificado manualmente, ADR-031).

## ADR-029 — Timeline global de histórico usa granularidade de data por run, e filtro de arquivo é sob demanda

**Status:** aceito — 2026-08-15

A 6.2 precisa de uma consulta que atravesse fluxos (nem `list_run_steps` nem `list_node_steps` da
6.1 fazem isso) e de filtros por fluxo/run/agente/data/arquivo. Duas simplificações deliberadas,
ambas para não introduzir complexidade sem um caso de uso real que a exija ainda:
primeiro, o filtro de data compara `runStartedAt` (coluna real, sem JOIN em `events.payload_json`),
não um horário por passo — o ADR-028 já previa juntar contra o evento `step.started` quando "a
6.2/6.2a precisarem exibir data/hora de fato"; na prática, granularidade por run já basta para
"quando isso rodou" numa timeline, e correlacionar contra JSON de evento por linha teria custo real
(parse por linha, ou `json_extract` do SQLite) sem benefício visível ainda — revisitar se o produto
precisar localizar um passo por horário exato, não só por dia. Segundo, filtro por arquivo não busca
no SQL (não há índice de arquivos alterados persistido — cada diff é `git diff` sob demanda,
ADR-004/017) nem pré-computa diffs de todo o histórico no load: `HistoryPanel` só chama
`get_step_diff` para os passos que já passaram pelos outros filtros, com debounce de 260 ms, cache
em memória por `stepId` (`useRef`, mesmo padrão de `runTotals` em `App.tsx`) e teto de 200 passos por
busca. Aceitável para o volume de uma instalação local; se isso se mostrar lento com históricos
grandes, a próxima opção é um índice de arquivos por passo persistido no SQLite ao gravar o
`snapshot_after` (não antes: precisa do diff real, que só existe depois dos dois SHAs).

## ADR-028 — Consultas de listagem para historico usam `rowid`/`step_index`, sem coluna de timestamp nova

**Status:** aceito — 2026-08-15

A 6.1 precisa listar passos por run (ordem do plano) e por no/agente (mais recente primeiro,
atravessando runs). `steps` nao tem coluna de horario proprio — so `runs.started_at`/`finished_at`
e `events.occurred_at` tem. O contrato de atribuicao do historico (Fase 6 do Plano, escrito antes da
6.1) ja e explicito sobre isso: "Data/hora vem do evento persistido, nao do mtime" — e por extensao,
nao de uma coluna nova que duplicaria o que `events` ja guarda com precisao maior (o evento
`step.started` tem `occurredAt`; adicionar outra fonte de verdade para o mesmo instante e como o
`mtime` que o proprio contrato rejeita, só que dentro do SQLite em vez do filesystem). Por isso
`list_run_steps` ordena por `step_index` (unico e comparavel dentro de um run, e ja e a ordem do
plano) e `list_node_steps` por `rowid` (o proxy de ordem de insercao que SQLite ja mantem de graca
em qualquer tabela sem `WITHOUT ROWID`, mesmo com chave primaria `TEXT`) — nenhuma migracao nova.
Quando a 6.2/6.2a precisarem exibir data/hora de fato, a tela junta o `stepId` contra o evento
`step.started` correlacionado, do mesmo jeito que o contrato ja manda. Reavaliar apenas se a ordem
por `rowid` se mostrar insuficiente (ex.: precisar reordenar apos algum tipo de migracao de dados
que preserve `step_index` mas não a ordem de insercao original — nao e o caso de nenhuma operacao
que o produto faz hoje).

## ADR-030 — Aba Histórico do inspector reusa `list_history_entries`, não `list_node_steps`

**Status:** aceito — 2026-08-15

O comentário da 6.1 sobre `Store::list_node_steps` previa que ela seria "a base da aba Histórico do
inspector (6.2a)". Na prática, quando a 6.2a chegou, `list_history_entries` (6.2) já existia e trazia
nome do fluxo e status/horário do run junto — exatamente o que a 6.2a também precisa exibir
("arquivo, pasta, data e hora", igual à timeline global). Usar `list_node_steps` teria exigido uma
segunda consulta (ou uma nova, para achatar run/fluxo) só para reconstruir o que
`list_history_entries` já devolve pronto. `NodeHistoryTab` busca `list_history_entries()` e filtra
por `nodeId` no cliente, o mesmo padrão de filtro client-side do `HistoryPanel` (ADR-029) — troca uma
consulta mais estreita mas incompleta por uma mais larga mas já correlacionada. `list_run_steps`/
`list_node_steps` continuam existindo e testadas: não é retrabalho descartado, é uma consulta que
ficou pronta antes do consumidor certo aparecer, e que ainda serve para qualquer necessidade futura
de ordem estrita dentro de um único run ou passo cru sem o contexto de fluxo. `HistoryPanel` ganhou
a prop `initialNodeId` para a mesma timeline abrir pré-filtrada quando a aba do inspector pede o
histórico completo — nenhuma segunda implementação de filtro por agente. Reavaliar apenas se o
volume total de `list_history_entries` (hoje sem paginação, ADR-029) crescer a ponto de uma consulta
já filtrada por `nodeId` no SQL valer a pena — não é o caso com o volume de uma instalação local.

## ADR-031 — Diff viewer lado a lado parseia o patch unificado do git, em vez de diferenciar dois arquivos no cliente

**Status:** aceito — 2026-08-15

A 6.3 precisa de um diff lado a lado (duas colunas alinhadas). Duas formas óbvias de chegar lá:
(a) buscar o conteúdo completo dos dois lados (`git show <sha>:<path>` antes/depois) e rodar um
algoritmo de diff (tipo Myers) no cliente para alinhar as colunas; ou (b) pedir ao git o patch
unificado que ele já sabe calcular (`git diff --unified=3`, o mesmo formato que `diff_evidence`/
`get_step_diff` já usam desde a 5.3/6.1) e só reformatar isso em duas colunas. A 6.3 escolhe (b):
`VcsService::file_patch` (novo) devolve o patch de um arquivo já pronto — sem truncar como o resumo
do supervisor, só com um teto de segurança de 4.000 linhas contra um arquivo patologicamente grande
— e `parseUnifiedDiff` (`src/history/diffParser.ts`, novo) lê os hunks (`@@ -a,b +c,d @@`) e pareia
blocos consecutivos de linhas `-`/`+` posicionalmente: a linha removida `k` fica na mesma linha da
tela que a linha adicionada `k`, até o maior dos dois blocos, preenchendo o lado mais curto com uma
célula vazia. É a técnica de visualizadores split simples (sem realce intra-linha — comparar
palavra a palavra dentro da linha fica para uma iteração futura se fizer falta) e evita duas coisas:
uma segunda implementação de diff (o git já resolve isso bem, reaproveitado desde a 5.2/5.3) e uma
nova chamada por arquivo para buscar conteúdo bruto de cada lado (o patch unificado já contém tudo
que a view precisa). Sem dependência nova (nenhuma lib de diff no `package.json`); o parser foi
verificado manualmente contra quatro casos antes de entrar no código (modificação pareada, arquivo
novo, arquivo removido, marcador `\ No newline at end of file`) num script descartável, já que o
projeto não tem test runner de frontend configurado — reavaliar se/quando um for adotado, para dar
ao parser uma suite de verdade em vez de checagem manual pontual.

## ADR-032 — Pacote de evidências fica congelado junto do veredito, nunca reconstruído depois

**Status:** aceito — 2026-08-15

A 6.4 pede "evidências vistas" no step detail — o que o supervisor efetivamente usou para decidir,
não uma aproximação. O comando `get_step_evidence` (5.3/5.4) já existia para inspeção manual, e seria
tentador reusá-lo ao vivo na tela: chamar `build_evidence_package` de novo com o `stepId` e mostrar o
resultado. O problema é que isso não é a mesma evidência. `verification::run_verification_commands`
executa de verdade os comandos configurados (`test`/`lint`/`build`) contra o `cwd` do nó; rodar de
novo depois pode dar exit code diferente (teste flaky, dependência mudou, arquivo modificado por outra
sessão) — a tela mostraria uma evidência que nunca existiu no momento da decisão, quebrando a garantia
central da Fase 6 ("explicar por que o supervisor tomou determinada decisão"). A correção: `evaluate_
step` (5.6, `service.rs`) já monta o `EvidencePackage` antes de chamar `supervisor::call_supervisor` —
a 6.4 só muda `evaluate_step` para devolver esse pacote junto do veredito (antes descartado depois de
montar o prompt), e `record_supervisor_verdict` passa a persistir os dois juntos, na mesma transação,
em `steps.supervisor_evidence_json` (migração `0003`). Nenhuma reconstrução, nenhuma nova chamada aos
comandos de verificação depois do fato. `get_step_evidence`/`call_step_supervisor` continuam existindo
para inspeção manual/depuração — não são o que a 6.4 usa para explicar um veredito passado. Reavaliar
o tamanho da coluna apenas se pacotes de evidência muito grandes (diffs enormes) se tornarem um custo
de armazenamento real — hoje os mesmos limites de truncamento da 5.3 (ADR-020) já mantêm isso pequeno.

## ADR-033 — Catálogo de runs agrega `HistoryEntry` no cliente; "arquivos" e "custo" não viram consultas novas

**Status:** aceito — 2026-08-15

A 6.5 pede um catálogo de runs com agentes, arquivos, tempo e custo estimado. Como a 6.2a (`ADR-030`)
já estabeleceu, `list_history_entries` (6.2) já entrega todo passo de todo run, com fluxo e status/
horário do run — o suficiente para agregar por `runId` inteiramente no cliente (`RunCatalog`, novo):
agentes distintos, contagem de passos, soma de `durationMs`. Nenhum comando novo, nenhuma consulta
SQL nova. Duas colunas do enunciado mereceram uma decisão explícita em vez de implementação direta:

**Arquivos.** Contá-los por run exigiria um `git diff` por passo (`VcsService::diff`, já usado por
`get_step_diff`/6.1) — para uma *lista* de runs, isso é potencialmente uma chamada de processo `git`
por passo de cada run exibido, um custo que cresce com o histórico total, não com o que o usuário
está olhando. A 6.5 não adiciona essa coluna: clicar numa linha do catálogo leva de volta à Timeline
(6.2) já filtrada por aquele run, onde os arquivos de cada passo já são navegáveis via `DiffViewer`
(6.3), que busca sob demanda. Reavaliar só se um catálogo com contagem de arquivos por linha se
mostrar necessário o bastante para justificar pré-computar e persistir esse número (ex.: ao gravar
`snapshot_after`, na mesma linha de raciocínio do `ADR-032` sobre congelar em vez de recalcular).

**Custo estimado.** Este app não tem visibilidade sobre o custo real de um agente: cada CLI usa sua
própria autenticação e provedor (ADR-006), e o app nunca vê uma resposta de API de LLM diretamente
— só interage com processos PTY/headless externos. Uma cifra em dinheiro seria fabricada sem base.
A coluna usa a mesma estimativa de tokens já exibida no preview do inspector (`state/promptResolver.
ts`, ~4 caracteres por token), somada sobre os prompts enviados de cada passo do run, e é rotulada
"Tokens (estimado)" — nunca "custo" ou um valor em moeda. Conta só o prompt de entrada, não a saída
do agente (o transcript): o tamanho completo de um transcript não está prontamente disponível sem
ler cada arquivo por inteiro, e a proporção entrada/saída varia demais entre CLIs para uma estimativa
melhor valer o custo de implementação agora. Reavaliar se/quando o produto ganhar alguma telemetria
real de uso por provedor.

## ADR-034 — Revert usa `reset --hard` com snapshot de segurança automático; sem detecção de run ativo

**Status:** aceito — 2026-08-15

A 6.6 pede reverter o workspace para qualquer snapshot, com confirmação. Duas decisões de segurança
deliberadas.

**Nunca uma via de mão única.** `VcsService::revert_to_snapshot` sempre cria um commit
`--allow-empty` do estado atual (mesmo padrão dos snapshots de passo) *antes* de sobrescrever
qualquer coisa, e devolve esse `safetySha` para o chamador. Reverter para ele desfaz o revert. Isso
é o que torna aceitável não pedir uma segunda confirmação "tem certeza mesmo" mais elaborada: o pior
caso de um revert não é perda de dados, é só mais um SHA no histórico-sombra a limpar mentalmente.

**`reset --hard`, não `checkout -- .`.** Um `checkout <sha> -- .` só atualiza caminhos presentes na
árvore alvo; não remove arquivos criados depois do snapshot. Para o work-tree bater exatamente com o
alvo — inclusive removendo esses arquivos — o comando precisa ser `reset --hard <sha>` no
repositório-sombra. Isso é seguro apesar do nome assustador: `.git` do workspace do usuário nunca é
rastreado pelo repositório-sombra (`INTERNAL_EXCLUDES`, ADR-004/005/016/017), então não há nada ali
para o `reset --hard` gerenciar; HEAD/índice resetados são os do `--git-dir` sombra, nunca os do
repositório real. Testado explicitamente: um `.git/HEAD` falso plantado no workspace de teste
sobrevive ao revert sem alteração.

**Sem detecção automática de run ativo.** O comando não verifica se algum agente está com PTY ativo
naquele mesmo workspace antes de reverter — construir essa checagem exigiria uma nova consulta de
introspecção em `OrchestrationService` (hoje sem API pública para "este `cwd` está em uso agora") só
para este caso, e um agente escrevendo no mesmo momento em que os arquivos são trocados por baixo
dele é um cenário que os controles Pausar/Abortar já existentes cobrem melhor (parar o agente antes
de reverter, não impedir o revert). Em vez disso, a UI (`RevertControls`) exige confirmação explícita
de dois cliques (mesmo padrão do botão "Sair e encerrar agentes") com um aviso direto pedindo para
conferir que nada está rodando ali. Reavaliar se um caso real mostrar que o aviso não é suficiente —
nesse momento, uma API "workspace em uso" em `OrchestrationService` é o próximo passo natural.

## Diario de validacao — 2026-08-15

- PTY real preservou entrada com acentos e varias linhas contra o agente falso.
- Detector incremental de sentinel e detector conjunto de idle passaram nos testes unitarios.
- Codex headless passou uma execucao minima por `ProcessExit`.
- Claude foi bloqueado pelo budget de teste e Gemini pela autenticacao; nao contam como segundo CLI.
- Snapshot isolado preservou o repositorio observado, mas 882 ms ainda excede a meta do plano.
- O workspace gerenciado recusou criar `.git`; commits ficam bloqueados por permissao externa, nao
  por decisao do projeto.
- O primeiro teste manual revelou que aguardar a thread bloqueada em `stdin` causava deadlock apos
  o filho sair. `ProcessExit` agora encerra o probe sem aguardar threads de entrada; o reteste
  manual retornou corretamente ao shell.
- Uma segunda medicao de snapshot marcou 880 ms e preservou novamente o repo observado.
- O benchmark representativo de 5 mil arquivos mediu baseline de 3.261 ms e snapshot incremental
  de 98 ms. A meta de 500 ms passa para snapshots por passo; o baseline sera uma etapa explicita de
  preparacao do workspace, com progresso na UI.
- O kill de um filho bloqueado foi validado com timeout de 250 ms e exit code nao zero.
- Claude realizou OAuth dentro do PTY e reutilizou a sessao no modo headless, sem o orquestrador
  acessar credenciais. Com Codex e Claude validados, G0 abre para a Fundacao; as 20 repeticoes por
  CLI permanecem requisito de conclusao de M1, mas nao bloqueiam codigo local sem rede.
- O scaffold Tauri v2 + React 18 + TypeScript + Vite + React Flow compilou e abriu a janela nativa
  no macOS. A capability inicial concede apenas `core:default` e nenhuma permissao HTTP.
- O reteste manual confirmou build Vite, `cargo check`, testes dos spikes e inicializacao Tauri. O
  processo encerrou sem erro depois do fechamento da janela.
- A integracao persistente criou `orq.db` no diretorio de dados do app; uma consulta independente
  confirmou `journal_mode=wal`, eventos `system.initialized`/`ui.ready` e payload JSON valido.
- Testes do store confirmaram sequencia monotonicamente crescente e rejeicao de delete no event log.
- A primeira fatia do M1 conectou React Flow, xterm.js e `portable-pty` com streaming por evento,
  teclado, resize, PID, exit code e kill de todas as sessoes ao destruir a janela.
- A validacao manual confirmou o PTY dentro do no. O `cwd` agora e sempre explicito e validado pelo
  core; a UI oferece Shell, Codex, Claude e Gemini, todos executados pelo binario oficial no PTY.
- O teste visual confirmou Codex interativo e autenticado dentro do xterm. Ele tambem revelou que
  `tauri dev` inicia o processo Rust em `src-tauri`; a descoberta de workspace agora sobe a arvore
  procurando `Plano.md` + `package.json`, com teste de regressao, e seleciona a raiz do produto.
- Transcripts sao arquivos por terminal sob o diretorio de dados do app. A copia persistida usa
  redaction incremental com 512 bytes retidos para cobrir segredos partidos entre reads; eventos
  `pty.spawned` e `pty.exited` registram ponteiro, PID e resultado no log append-only.
- O plano incorporou o daemon nas tarefas 2.6–2.11 e elevou M1 para 35–45 h. O primeiro incremento
  implementou protocolo IPC v1 com framing de 4 bytes, limite de 1 MiB e tipos de
  ping/list/spawn/attach/write/resize/kill/shutdown; nove testes do core passaram.
- O modo `--pty-daemon` agora executa um servidor Unix real. Testes encontraram que sockets aceitos
  herdavam o modo nonblocking do listener; o stream agora volta explicitamente a blocking antes do
  handshake. Token incorreto e rejeitado, ping/shutdown funcionam e socket/token foram verificados
  como `0600` no macOS. A suite do core passou com 11 testes.
- O teste manual confirmou dois pings consecutivos, shutdown limpo e reinicio em background do
  daemon (PID observado: 82176). O daemon ainda nao recebe PTYs da UI; essa afirmacao permanece
  explicita ate spawn/write/resize/kill migrarem para IPC.
- O ownership de PTY migrou integralmente para o daemon: o Tauri delega
  spawn/write/resize/kill, assina eventos por IPC e nao encerra mais agentes ao desmontar a janela.
- `list_sessions` + `attach` agora restauram no canvas as sessoes vivas com o mesmo terminalId/PID
  e reproduzem o ring buffer antes de continuar o stream. O registry duravel e a classificacao de
  orfaos continuam pendentes.
- A suite real de daemon encontrou uma corrida entre a aparicao do arquivo do socket e a primeira
  conexao. O teste agora considera o daemon pronto somente apos handshake autenticado + ping; os
  12 testes do core e os 2 testes dos spikes passaram.
- O daemon agora grava `pty-sessions.json` por `fsync` + rename, com permissao `0600`, sem ambiente
  nem entrada do usuario. Registros `running` de uma instancia anterior reaparecem como `orphaned`
  e ficam bloqueados para entrada/kill; reconexao nao e prometida sem o descritor mestre do PTY.
- `providerId` passou a ser persistido separadamente do executavel, distinguindo, por exemplo,
  OpenCode comum de OpenCode configurado para GLM. O registry e a UI de orfaos elevaram a suite do
  core para 13 testes.
- O primeiro incremento do M2 persiste no SQLite o viewport e a geometria exata dos nos, com
  debounce de 350 ms e JSON `schemaVersion: 1`; a tabela normalizada `nodes` e atualizada na mesma
  transacao. Sessoes agora carregam `flowId + nodeId`, evitando associacao ambigua entre varios
  terminais do mesmo provedor.
- O toolbar do terminal passou a usar container queries: em largura estreita os controles quebram
  para duas linhas, e o xterm recalcula rows/cols no proximo frame sem cortar o layout.
- Componentes selecionados podem ser excluidos por `Delete`/`Backspace`, botao no cabecalho ou menu
  de contexto. A exclusao solicita ao daemon o encerramento de sessoes ligadas ao `nodeId` antes do
  autosave, enquanto teclas dentro do xterm nao propagam para o canvas.
- `Sair e encerrar agentes` usa confirmacao em dois cliques no proprio toolbar e executa shutdown
  fora da thread da UI; o app encerra mesmo se o daemon fechar o socket antes do ACK final.
- Nos selecionados suportam copiar/colar interno (`Cmd/Ctrl+C` e `Cmd/Ctrl+V`) e duplicar
  (`Cmd/Ctrl+D` ou menu de contexto). A copia preserva configuracao e geometria, recebe novo
  `nodeId` e nasce sem compartilhar o PTY da origem.
- Sessoes anteriores a introducao de `nodeId` causavam nos `restored-*` duplicados a cada abertura.
  A migracao associa essas sessoes aos nos originais pela ordem de criacao, remove sinteticos ja
  salvos e deixa o autosave limpar o documento. Sessoes novas usam associacao exata e nao dependem
  dessa heuristica.
- O nome do agente e editavel diretamente no cabecalho e participa do autosave do fluxo.
- O M2 agora possui paleta para os nove tipos de no. `kind` e `content` fazem parte do JSON
  versionado e da tabela normalizada, portanto identity/prompt/rule/artifact/context/supervisor/
  gate/command preservam identidade ao reabrir e ao copiar/colar. O terminal continua exclusivo
  do tipo `agent`.
- Redimensionamento e recolhimento passaram a ser capacidades comuns dos nove tipos de no. Ao
  minimizar, o canvas persiste o tamanho expandido e mostra somente o simbolo do componente em
  56x56; ao expandir, restaura as dimensoes anteriores. Nos textuais usam a area interna rolavel
  para manter todo o conteudo acessivel sem escapar ou ser cortado pelo card.
- Nos de agente usam o simbolo do provedor selecionado tanto expandidos quanto minimizados. Os SVGs
  sao importados por submodulo para evitar carregar a biblioteca visual inteira; origem, licenca e
  limites de marca ficam registrados em `docs/THIRD_PARTY_ASSETS.md`.
- As associacoes exibidas nos componentes sao derivadas das arestas persistidas, nunca copiadas
  para o texto do no. Um agente ligado aparece como `(nome)` antes do componente; varios agentes
  viram um indicador compacto cujo tooltip lista todos. Nos minimizados usam tooltip visual com o
  nome do proprio componente e continuam expansivos por duplo clique.
- `folder` e um tipo distinto de `context`: guarda um caminho de trabalho editavel e, quando ligado
  diretamente a um agente, fornece o `cwd` para a proxima sessao PTY desse agente. Uma pasta pode
  alimentar varios agentes. Alterar a ligacao nao move processos ja iniciados; eles precisam ser
  encerrados e iniciados novamente para preservar a semantica real do sistema operacional.
- Arestas sao classificadas no momento da conexao e persistidas como `execution`, `supervision` ou
  `context`. Ligacoes que envolvem supervisor sao de supervisao; identidade, prompt, regra,
  artefato, contexto e pasta produzem injecao de contexto; as demais representam execucao. A UI
  diferencia linha solida, tracejada animada e pontilhada e mantem a legenda visivel no canvas.
- Finalidade e direcao visual da aresta sao independentes. O menu de contexto permite corrigir a
  finalidade e alternar linha/seta; duplo clique alterna a seta rapidamente. Os quatro lados de
  todos os nos aceitam conexoes e os handles escolhidos fazem parte do documento persistido.
- Arestas de execucao persistem tambem o sentido operacional (`forward`, `reverse` ou
  `bidirectional`) e uma ordem inteira positiva. Novas arestas recebem o proximo numero; ordens
  duplicadas, ausentes ou com lacunas ganham alerta visual antes da execucao.
- Expandir um no recolhido salva sua posicao como ancora e procura uma area proxima sem colisao.
  Recolher restaura exatamente essa ancora, inclusive depois de salvar e reabrir o
  fluxo. O deslocamento durante a expansao e temporario e nao empurra silenciosamente outros nos.
- A busca de espaco para expansao nao usa saltos do tamanho do card. Ela centraliza o card sobre o
  icone recolhido, calcula candidatos tangentes as bordas dos vizinhos com 24 px de respiro e
  escolhe o candidato livre de menor distancia euclidiana. Assim ocupa o espaco mais proximo.
- O planejamento separa a ponta puramente visual da semantica de execucao. Arestas de execucao
  terao `direction: forward | reverse | bidirectional` e `executionOrder` inteiro positivo. No MVP
  a ordem e global e estritamente sequencial: duplicatas e lacunas bloqueiam o run. Ciclos criados
  por ida e volta exigem orcamento de execucao e pausam ao atingir o limite.
- `unifier` e um hub logico e nao uma etapa do executor. Um unico vinculo inclui o componente em
  todas as associacoes do grupo; cadeias de Unificadores mesclam grupos transitivamente. A UI
  deriva agentes e pastas efetivos por travessia dos Unificadores, mantendo somente as arestas
  explicitas no documento para evitar uma explosao de ligacoes persistidas.
- O conteudo interno de nos tipados usa uma classe explicita; seletores por `div` filho sao
  proibidos porque tambem atingem a estrutura injetada pelo `NodeResizer`. Todos os tipos exibem
  handles de resize ao selecionar. Um agente associado aparece apos o nome entre parenteses;
  multiplos agentes aparecem pelos icones dos provedores, com o nome individual em tooltip. O
  tooltip do componente minimizado inclui seu nome e todos os agentes efetivamente associados.
- A aresta direta Prompt-Agente oferece play manual quando o prompt tem conteudo e o PTY esta
  ativo. O pacote concatena identidade, regras, artefatos, contexto, pasta e prompt associados
  direta ou transitivamente por Unificador; envia uma unica escrita com bracketed paste + Enter e
  persiste `prompt.manual_sent` no event log com o texto resolvido. Isso e uma acao manual imediata,
  nao cria um Run nem substitui a maquina de estados do M3.
- Cada Prompt possui configuracao persistida de gatilho (`manual`, `delay`, `hierarchy` ou
  `terminal_completion`) acessivel no proprio card. O M2 apenas configura e sinaliza o modo; a
  execucao automatica pertence ao scheduler event-driven do M3. Termino de outro agente depende
  de evento correlacionado e da CompletionStrategy, nunca apenas de texto, prompt visual ou idle.
- Cards tipados usam cabecalho responsivo com vinculos quebraveis, botoes de 28 px, icone de 36 px
  e cores funcionais por tipo. Paineis de configuracao sao popovers externos ao card para nao
  roubar a area do conteudo nem serem deformados pelo resize. Prompt novo nasce com 170 px de
  altura; os demais tipos textuais com 140 px, mantendo resize livre acima do minimo ergonomico.
- Componentes recolhidos possuem dois modos de abertura persistidos. `floating` expande na propria
  ancora com z-index alto e nao move nenhum vizinho; `spatial` procura o espaco vazio mais proximo.
  Duplo clique usa `floating`; o menu de contexto oferece ambos. Minimizar sempre restaura a mesma
  ancora 56x56. O zoom do canvas e proporcional para todos os elementos e vai de 0,1% a 1600%, sem
  alterar tamanho, posicao ou modo armazenados no documento.
- Xterm dimensiona a fonte pelos dois eixos para preservar uma grade util alvo de 80x24 dentro do
  card, com passos de meio pixel e um unico ajuste por frame. Nao ha `refresh` forcado nem padding
  variavel no host, evitando realimentacao do ResizeObserver e o piscar durante o arraste. Zoom
  escala terminal e resultado tipografico juntos. Cabecalho, icone, nome, botoes e toolbar usam
  unidades de container com limites min/max. O minimo real do agente caiu para 140x110 e dos
  cards tipados para 88x64. Roda simples sobre xterm preserva scrollback; `Cmd/Ctrl+roda` controla
  o zoom do canvas mesmo com o cursor sobre o terminal.
- O registro consolidado em `docs/REQUIREMENTS.md` passa a separar requisitos entregues, parciais
  e planejados. A primeira fatia do inspector abre ao selecionar um no, permite cards fixados lado
  a lado, resize horizontal, abas Editar/Historico/Conexoes, `Esc` e `Cmd/Ctrl+Enter`. Build do
  front passou; os 14 testes Rust passaram quando executados com permissao para sockets Unix.
- Preview e play manual de Prompt usam `state/promptResolver.ts` como fonte unica. O resolvedor
  percorre associacoes diretas e transitivas via Unificador, ordena identidade, regra, artefato,
  contexto, pasta e prompt, detecta `{{variaveis}}` e estima tokens de modo explicitamente
  aproximado. O inspector permite preencher valores apenas para o preview; valores persistentes
  e de runtime pertencem ao contrato de contexto do M3. Build e os 14 testes Rust passaram.
- Importacao/exportacao JSON foi ligada a dialogos nativos sem ampliar capabilities da webview.
  Build passou e a suite agora possui 17 testes Rust, incluindo schema desconhecido, documento
  valido e aresta referenciando no inexistente.
- Multiplos fluxos ganharam catalogo persistente, criacao, seletor e restauracao do ultimo ativo.
  Trocar nao mata agentes de outros fluxos; a associacao do spawn deixou de usar `default` fixo.
  Build passou e a suite Rust chegou a 18 testes, incluindo criacao/listagem/preferencia ativa.
- Inspector lateral agora abre minimizado por padrao e pode ser restaurado sem perder o estado do
  card. Sessoes orfas ganharam `DismissOrphan`, separado de kill: excluir remove o registry de modo
  atomico e nunca sinaliza o PID registrado. O teste de persistencia confirma que nao reaparecem.
- O registry de CLI do M2 agora inclui Aider pelo executavel `aider`; por nao haver asset verificado
  na colecao adotada, ele usa o glifo local `Ai`. Direcao e ordem das arestas foram reconciliadas
  como entregues na matriz de requisitos.
- O M3 inicia com uma maquina de estados Rust pura e testavel. Uma transicao e preparada e validada,
  persistida como `agent.state.transitioned` e so entao aplicada em memoria. Estados terminais nao
  possuem saidas implicitas e saltos como `idle -> executing` sao rejeitados.
- `CompletionStrategy` foi portada do spike para o core do produto. Sentinel e PromptRegex mantem
  buffer incremental limitado a 64 KiB; Sentinel ignora marcadores de outros passos. ProcessExit
  preserva o exit code, e IdleTimeout exige quietude conjunta de terminal e filesystem e sempre
  produz `inferred: true`. A configuracao pertence ao no e fica visivel no terminal e inspector.
- O requisito de historico estilo GitHub foi unificado ao M5 em duas entradas para a mesma
  projecao: aba Histórico do inspector filtrada pelo agente e botão global no topo. SQLite fornece
  identidade/tempo/causalidade e o Git-sombra fornece SHAs/diffs. No MVP sequencial, o intervalo do
  Step permite atribuição operacional; sob escrita concorrente, a linguagem obrigatória é
  “observado durante o passo”, salvo quando worktrees isoladas garantirem autoria forte.
- A ponte de conclusao do M3 usa um registro indexado por `terminalId`, com ownership exclusivo de
  passo. Ela consome diretamente `DaemonEvent::Output/Exited`, recebe atividade de filesystem e
  ticks, e produz `StepCompletion` correlacionado por run/step/node/terminal. Eventos de outras
  sessoes sao ignorados e o passo concluido e removido, garantindo idempotencia.
- O compilador de execucao do M3 e puro e deterministico: considera apenas arestas `execution`,
  exige uma sequencia unica e contigua `1..N`, materializa o sentido efetivo de arestas reversas e
  escolhe de forma estavel uma orientacao conectada para arestas bidirecionais. Duplicidades,
  lacunas e destinos inalcançaveis bloqueiam o Run; ciclos produzem aviso e so podem prosseguir
  com orçamento global valido. O rastreador de orçamento verifica tempo, passos e correcoes antes
  da proxima acao e retorna uma razao estruturada de pausa, nunca um abort silencioso.
- O executor sequencial mantém um único passo ativo por Run. O destino efetivo vem do plano já
  orientado, prompt vazio é rejeitado e o cursor só avança quando `StepCompletion` coincide com
  `runId` e `stepId` ativos. `runs`, `steps` e `events` são atualizados transacionalmente: os
  eventos `run.started`, `step.started`, `step.completed` e `run.status_changed` nunca ficam
  separados da projeção que descrevem. Duração e término inferido são campos estruturados do Step.
- A fronteira de execução recebe da UI um pacote preparado por aresta (`edgeId`, `nodeId`, terminal,
  transcript, prompt final e CompletionStrategy). Isso mantém resolução de identidade/regras/
  artefatos no resolvedor local existente e não introduz chamada de LLM no app. O core não confia
  no pacote: recompila o CanvasLayout e exige que `nodeId` seja o destino operacional materializado.
  Só então persiste e escreve uma única sequência bracketed-paste no daemon. O mesmo stream push
  enviado ao xterm é roteado ao registro do orquestrador, sem polling e sem segundo leitor do PTY.
- Gatilhos são avaliados por estado correlacionado, não por timers descartáveis: `delay` materializa
  `runStartedAt + delayMs`, `hierarchy` compara o cursor validado e `terminal_completion` consulta o
  conjunto de agentes cuja conclusão foi confirmada. `manual` nunca fica elegível automaticamente
  e todo Prompt possui flag de disparo único por Run. O ticker de 250 ms existe somente enquanto há
  Runs ativos e alimenta detectores temporais no core; ele não substitui o watcher de filesystem.
- O clique em `Executar` conta como liberação humana da primeira etapa `manual`. Isso preserva o
  fluxo simples padrão sem transformar toda etapa manual posterior em automática: ao alcançar
  outra, o Run entra em `awaiting_human`. Delay/hierarquia/conclusão podem iniciar sem Step aberto;
  o ticker reavalia seu estado e só cria/persiste o Step quando a condição fica pronta. Cada
  configuração materializada é registrada por `prompt.trigger_scheduled`, incluindo deadline.
- Pausar é uma ação do orquestrador, não um sinal ao processo: eventos e ticks do terminal ativo
  são ignorados até Retomar. A retomada redefine os dois relógios do IdleTimeout para evitar uma
  conclusão falsa baseada no período pausado. Assumir controle usa essa mesma barreira e adiciona
  `run.human_control_taken`; o PTY continua interativo para o humano. Abortar remove ownership do
  detector, tenta encerrar somente o PTY da etapa ativa e fecha Step/Run de forma auditável.
- Feedback visual é uma projeção de `orq://run`, nunca heurística sobre ANSI ou texto do terminal.
  O agente ativo recebe `runId`, status, índice e total; isso dirige halo, pulso, badge e barra de
  borda. O ícone minimizado usa as mesmas classes e inclui estado/etapa no tooltip, mantendo a
  informação legível no zoom-out sem montar uma segunda fonte de estado.
- O watcher da etapa nasce antes da injeção do prompt e termina na conclusão/aborto. `notify`
  observa recursivamente apenas o `cwd`; um worker consolida após 300 ms, deduplica e emite lote
  estruturado. A atividade rearma o relógio FS do IdleTimeout. Globs graváveis são persistidos por
  agente; violação dentro da raiz gera evento e pausa. Observar/bloquear fora da raiz pertence à
  sandbox de SO do M6.
- A etapa 5.2 extraiu o spike de repositório-sombra para `vcs::VcsService`, um serviço reutilizável
  com `GIT_DIR` bare por workspace sob a mesma raiz de dados do app (`ADR-016`) e identidade
  UUIDv5 estável por caminho canônico. `snapshotBefore` roda imediatamente antes da injeção do
  prompt em `launch_next`; `snapshotAfter` roda em `finish_step`, depois de aguardar
  `WATCHER_STABILIZE_MS` (`ADR-018`) e de parar o watcher. Cada snapshot é um commit
  `--allow-empty` com trailers `orq-run`/`orq-step`/`orq-node`/`orq-verdict` (`ADR-017`); os SHAs
  ficam em `steps.snapshot_before`/`snapshot_after`, adicionados à tabela `steps` desde a migração
  inicial. Falha em qualquer um dos dois snapshots grava `vcs.snapshot_failed`, marca o passo como
  falho e pausa o Run (`ADR-019`), nunca prossegue silenciosamente. `VcsService::diff` já existe
  como base de `git diff --name-status` estruturado para a 5.3, sem nenhuma tela nova. A suite Rust
  chegou a 59 testes: 7 novos cobrem repositório do usuário intacto, criação/modificação/remoção de
  arquivo entre snapshots, ausência de `.git` no workspace, caminhos com espaços/acentos,
  serialização de 8 snapshots concorrentes no mesmo workspace e o erro descritivo de uma falha de
  snapshot. O caminho completo de "falha de snapshot pausa o Run" dentro do `OrchestrationService`
  não tem teste automatizado de ponta a ponta nesta fatia: isso exigiria tornar `service.rs`
  genérico sobre `tauri::Runtime` para usar `tauri::test::mock_builder`, o que nenhum teste do
  projeto faz hoje; a cobertura ficou no nível do `VcsService` (que produz o erro) mais leitura de
  código do `fail_snapshot`, e o roteiro de teste manual abaixo cobre o caminho completo.
- O zoom do React Flow rasteriza a superfície já renderizada do xterm. Para manter nitidez ao
  aproximar sem mudar linhas/colunas, o terminal usa supersampling proporcional ao zoom (limitado
  a 4×), amplia sua superfície interna e aplica a escala inversa no tamanho lógico. O teto é uma
  proteção explícita de GPU/memória; zoom extremo não ganha buffers ilimitados.
- O tamanho do card não escala mais a fonte do xterm para forçar uma grade fixa de 80×24. O modelo
  agora segue terminais nativos: fonte-base lógica de 12 px, cards maiores mostram mais linhas e
  colunas, e somente cards pequenos reduzem a fonte para tentar preservar ao menos 40×12. O zoom
  do canvas continua escalando o conjunto visualmente e o supersampling preserva sua nitidez.
- O balão de presença do agente minimizado é deliberadamente informativo: bytes novos mostram
  engrenagem; após 1,2 s de quietude, uma cauda ANSI sanitizada escolhe `?` para perguntas e `…`
  para término/espera. Essa heurística nunca produz `StepCompletion`; decisões de execução seguem
  exclusivamente ProcessExit, Sentinel, PromptRegex ou IdleTimeout conjunto com filesystem.
- A injeção em TUIs separa bracketed paste e confirmação: o conteúdo termina em `ESC[201~`, espera
  80 ms e somente então envia `CR`. Enviar o Enter no mesmo frame fazia Claude Code tratá-lo como
  parte da colagem e deixar o prompt apenas digitado. No executor automático, o runtime de
  conclusão é registrado entre a colagem e o Enter para não perder respostas imediatas.
- O nó `condition` é uma ponte de execução, não um avaliador textual. Sua entrada de contexto deve
  vir do agente observado e sua saída para o agente receptor é uma aresta `execution`. Ao compilar,
  o core substitui a origem estrutural Condição pela origem operacional (agente observado),
  preservando a continuidade numerada. O scheduler só libera a instrução da Condição quando recebe
  `StepCompletion` correlacionado daquele agente; o balão visual de atividade não participa disso.
- Como CLIs interativos não encerram o processo após responder, uma etapa ProcessExit observada por
  Condição usa IdleTimeout conjunto de terminal+filesystem (2,5 s) como fallback explícito e fica
  marcada como inferida no histórico. A direção `loop` na última aresta reinicia o cursor e rearma
  os gatilhos; o orçamento global continua sendo verificado antes de cada iteração e encerra o loop
  com pausa, evitando repetição infinita.
- Dois ajustes de legibilidade/fluidez no `TerminalPane`: (1) o piso de fonte usado para caber uma
  grade em cards pequenos era `Math.max(3, ...)` — 3 px é ilegível. Passou para um piso legível de
  10 px; abaixo do card conseguir mostrar a grade confortável de 40×12 nesse piso, quem encolhe é a
  grade (menos colunas/linhas via `fit.fit()`), nunca a fonte. (2) O resize real do PTY (`resizePty`)
  disparava a cada frame do arraste do `NodeResizer` (até ~60/s); como o CLI filho repinta a própria
  TUI a cada winsize novo, isso competia com o arraste e parecia travado. Passou a ter throttle
  local (borda de entrada imediata + borda de saída de 120 ms) enquanto a grade visual do xterm
  continua atualizando a cada frame, sem round-trip ao backend.
- Achada e corrigida a causa raiz de UI de agentes (Claude Code etc.) aparecendo sobreposta,
  cortada ou com a tela em branco ao aproximar o canvas: `CharSizeService` do xterm mede a célula
  com um `OffscreenCanvas` isolado do DOM (`measureText` no `fontSize` corrente), então essa medida
  nunca reflete o `transform: scale()` do supersampling aplicado ao elemento `.xterm`. O
  `TerminalPane` chamava `fit.fit()` já com o `fontSize` inflado por `qualityScale` (até 4×), então
  cada célula media 4× o tamanho que realmente ocupa na tela e `fit()` calculava colunas/linhas bem
  menores do que o card exibe visualmente. O agente dentro do PTY recebe esse winsize errado e
  posiciona sua própria UI (barras fixas, "Jump to bottom") relativa a uma grade que não bate com o
  que o xterm mostra — a fonte raiz de toda a distorção reportada, mais evidente quanto maior o
  zoom do canvas (`qualityScale = canvasZoom`, até o teto de 4×). A correção separa as duas
  preocupações: `fit()` roda sempre com o `fontSize` visual real (sem o fator de supersampling),
  fixando colunas/linhas corretas; o boost de resolução para nitidez é aplicado só depois, sem
  chamar `fit()` de novo, então nunca mais desalinha a grade que o agente vê da grade que o usuário
  vê.
- A etapa 5.3 acrescentou ao `vcs::VcsService` um `diff_evidence` que combina `--name-status` +
  `--numstat` + um `git diff` individual por arquivo (até `max_files`), cada patch truncado em
  `max_patch_lines_per_file` linhas com marcador explícito; arquivos além do teto só entram em
  `omitted_files`, sem gerar processo git extra. `evidence::build_evidence_package` consome isso,
  soma a etapa do plano (via novos `Store::get_step`/`get_node_label`/`get_node_cwd`) e a cauda do
  transcript (novo helper com `seek` a partir do fim do arquivo, sem carregar tudo em memória, e
  ajuste para não abrir com uma linha cortada ao meio — o conteúdo em disco já vem redigido pelo
  `StreamingRedactor` da 2.5, então esta leitura não redige de novo). Snapshot ou `cwd` ausentes
  nunca viram erro: o pacote degrada para diff vazio com `diffNote` explicando o motivo, porque
  também serve para explicar por que um passo pausou. `verification` (saída de comandos de
  verificação) fica definido e vazio até a 5.4 existir. Exposto como comando Tauri
  `get_step_evidence` só para inspeção manual; nenhuma UI o consome ainda, e a 5.5 vai chamar
  `evidence::build_evidence_package` diretamente. A suite Rust chegou a 67 testes, incluindo diff
  truncado por contagem de arquivos e por linhas de patch, contagem de linhas via `--numstat`,
  pacote completo com Store real (SQLite em arquivo, sem mocks) mais VCS real, e degradação
  graciosa sem snapshot.
- A etapa 5.4 acrescentou `verification::run_verification_commands`, que agora preenche de verdade
  o campo `verification` do pacote de evidências. Cada comando roda via shell do SO (`sh -c`/`cmd
  /C`) dentro do `cwd` do nó, em sequência (nunca em paralelo), com stdout/stderr drenados em
  threads dedicadas enquanto um `try_wait()` em loop de 30 ms observa um timeout individual — sem
  isso, um pipe cheio travaria o processo-filho e o `try_wait()` nunca veria o timeout expirar.
  Estourar o timeout mata o processo e produz um `CommandOutcome` com `exitCode: null` e o motivo
  explícito em `stderrTail`, nunca trava o runner nem aborta os comandos seguintes; falha ao iniciar
  um comando (binário inexistente, por exemplo) segue a mesma política. Saída truncada usa a mesma
  regra de cauda-sem-linha-cortada do transcript da 5.3. `CommandOutcome` ganhou o campo `label`
  (só existia `command`, o texto bruto do shell) para o chamador identificar qual comando configurado
  gerou qual resultado sem depender da ordem posicional. `evidence::build_evidence_package` ganhou o
  parâmetro `verification_commands`; lista vazia (o padrão hoje, sem persistência/UI para configurar
  comandos por nó) preserva o comportamento anterior sem custo. O comando Tauri `get_step_evidence`
  passou a aceitar `verificationCommands` ad-hoc. A suite Rust chegou a 76 testes, incluindo ordem
  determinística com captura de exit code/stdout/stderr, execução no `cwd` correto, timeout matando
  o comando sem travar os demais, spawn malsucedido não interrompendo a lista, truncamento mantendo
  só a cauda, workspace inexistente e lista vazia retornando imediatamente.
- A visualização principal do agente pode assumir formato de chat sem introduzir um segundo agente
  nem uma transformação por LLM. A camada `terminal/presentation.ts` apenas remove sequências de
  controle de uma cópia dos bytes já recebidos, elimina repaints adjacentes óbvios e classifica
  blocos para apresentação. O xterm continua montado, recebe todos os bytes originais e pode ser
  aberto pelo modo `PTY`; o composer do Chat escreve no mesmo stdin com bracketed paste + Enter.
  Consequentemente o recurso não consome tokens adicionais, não altera o comportamento do CLI e
  nunca substitui o transcript bruto como fonte de auditoria. TUIs que não se deixem representar
  com fidelidade devem ser usadas pelo modo PTY.
- A primeira tentativa de formar cards diretamente dos chunks ANSI falhou com TUIs de tela cheia:
  movimentos horizontais/verticais do cursor são instruções de sobrescrita, portanto simplesmente
  removê-los cola palavras e mistura repaints intermediários. O Chat passou a ler o buffer que o
  próprio xterm já renderizou e normalizou, reunindo linhas marcadas como `isWrapped`, e só então
  segmenta `❯` (usuário), `●` (resposta), `✻` (atividade), ferramentas, código e alertas. A fonte
  auditável continua sendo o transcript bruto; o buffer renderizado serve exclusivamente à UI.
- O isolamento de ciclo de vida entre o ORQ e terminais externos é baseado em ownership, nunca em
  nome de processo: somente o `ChildKiller` obtido no spawn entra no registro e somente esse registro
  é percorrido por kill/shutdown. Sessões órfãs não são sinalizadas. Para Claude, o filho recebe
  `DISABLE_AUTOUPDATER=1` para não substituir o binário global enquanto outra instância o utiliza;
  a variável não altera o ambiente pai. Credenciais continuam sob responsabilidade do CLI, e dois
  processos apontando para o mesmo workspace ainda compartilham arquivos — esse conflito lógico
  requer worktree/cópia isolada, não pode ser resolvido por separação de PTY.
- Linhas de prompt renderizadas por uma TUI não provam entrada humana: Codex e outros provedores
  exibem sugestões como `Summarize recent commits` usando o mesmo marcador visual do campo de
  entrada. Por isso o Chat só rotula `Você` quando o texto coincide com uma entrada observada e
  confirmada por Enter no `terminal.onData`, enviada pelo composer ou registrada pela injeção do
  orquestrador. Placeholders visuais nunca são promovidos a mensagens do usuário.
- A etapa 5.5 acrescentou `supervisor::call_supervisor`, que roda o CLI do supervisor fora do PTY
  interativo (processo comum, prompt entregue por stdin) e valida a resposta contra
  `SupervisorVerdict` — um enum internamente tagueado por `verdict`, com campos obrigatórios
  diferentes por variante, então o próprio tipo Rust é o schema (ADR-022). Reaproveitou o padrão de
  spawn+drenagem de stdout/stderr em threads+`try_wait()` em loop da 5.4 (ADR-023), com timeout
  padrão de 180 s. `parse_verdict` tenta o stdout inteiro como JSON primeiro; se houver texto solto
  ao redor (banners, "aqui está: ..."), um varredor consciente de strings/escapes localiza o
  primeiro objeto `{...}` balanceado, sem se confundir com `}` dentro de uma string do próprio
  veredito. Resposta que não valida ganha exatamente uma retentativa, com o erro de parse e a saída
  anterior anexados ao prompt; falhar de novo é `SupervisorError::InvalidVerdict`, nunca uma
  aprovação presumida. `supervisor::build_prompt` monta o prompt a partir do `EvidencePackage`
  (5.3/5.4) serializado. Exposto como comando Tauri `call_step_supervisor`, que monta a evidência e
  chama o supervisor num só passo — ainda sem persistir o veredito em
  `steps.supervisor_verdict_json` nem decidir avançar/corrigir/escalar (isso é a 5.6). A suite Rust
  chegou a 87 testes, incluindo os três vereditos válidos, contrato rejeitando `request_changes` sem
  `correctionInstructions`, retentativa recuperando de saída com texto solto ao redor do JSON,
  veredito desconhecido, timeout, processo sem saída aproveitável, workspace inexistente e extração
  de objeto JSON balanceado com chaves dentro de string.
- A 5.6 fecha o laço do supervisor em `OrchestrationService::finish_step`: um passo bem-sucedido só
  chama `evaluate_step` (evidência 5.3/5.4 + `supervisor::call_supervisor`) quando seu
  `PreparedStep.supervisor` está configurado (ADR-024); sem ele, aprovação continua implícita, igual
  a antes da 5.6. O veredito é sempre persistido antes de qualquer decisão — `store
  .record_supervisor_verdict` grava `steps.supervisor_verdict_json` e ajusta `status` para `passed`
  (`approve`) ou `needs_fix` (`request_changes`/`escalate`) — e o evento `supervisor.verdict_recorded`
  entra no log com o veredito completo e o número de tentativas do supervisor. `approve` reaproveita
  o caminho antigo (`accept_completion` avança o cursor, `launch_next` decide o próximo passo).
  `request_changes` primeiro checa `SequentialRun::before_correction` (o orçamento de correções da
  4.4, `RunBudget.maxCorrections`); sob orçamento, `retry_active_step` libera o passo sem mover o
  cursor (ADR-025 cobre por que `step_index` deixou de ser `cursor + 1`) e `launch_correction` relança
  o mesmo leg com um prompt construído a partir de `correctionInstructions` mais o prompt original do
  nó como contexto fixo — nunca encadeando correção sobre correção, o histórico já fica no event log
  e no transcript. Orçamento esgotado vira escalonamento forçado, com o motivo explícito no evento.
  `escalate` (explícito ou forçado) grava `supervisor.escalated`, libera o passo do mesmo jeito e põe
  o run em `awaiting_human`, sem instanciar a máquina de estados formal além de `Supervising`
  (ADR-026 documenta por quê). Falha da própria chamada ao supervisor (timeout, veredito inválido
  após a retentativa da 5.5) nunca é tratada como aprovação: grava `supervisor.call_failed` e pausa o
  run, na mesma política de "nunca falhar silenciosamente" da falha de snapshot (ADR-019). A suite
  Rust chegou a 91 testes; os novos cobrem `SequentialRun::retry_active_step` liberando o passo sem
  mexer no cursor, rejeitando uma conclusão que não bate com o passo ativo, e o orçamento de
  correções sendo independente do orçamento de passos.
- A 5.7 acrescenta o segundo orçamento de correções — por etapa, não por run (ADR-027) —, fechando a
  tabela da Fase 5. `apply_correction` agora lê `ManagedRun.step_corrections.get(edge_id)` e
  `ManagedRun.budget.max_corrections` (a cópia do orçamento configurado, guardada porque
  `BudgetTracker` só expõe a checagem/registro, não o número em si) antes de checar o orçamento
  global já ligado pela 5.6; o primeiro dos dois a estourar decide o motivo do escalonamento forçado,
  com uma mensagem distinta para cada um. `step_corrections[edge_id]` é incrementado junto com o
  orçamento global a cada correção aplicada, e removido quando aquele leg é finalmente aprovado
  (`advance_after_approval`), para que uma volta seguinte de uma aresta `Loop` pelo mesmo leg comece
  do zero em vez de herdar o contador da volta anterior. `supervisor.correction_requested` passou a
  carregar `edgeId`, `stepCorrectionCount` e `stepCorrectionLimit`; `supervisor.escalated` passou a
  carregar `edgeId` também, para que o event log já diga qual etapa especificamente foi escalada.
  Sem novos testes automatizados: a lógica nova é contabilidade simples de inteiros dentro de
  `OrchestrationService`, que — como o resto de `service.rs` desde a 5.6 — depende de `AppHandle`/
  `Store`/`DaemonService`/`VcsService` reais e é validada manualmente, não por teste unitário Rust; a
  suite automatizada permanece em 91 testes. Com 5.1–5.7 concluídas, a Fase 5 (M4) está com toda a
  tabela entregue; falta só o que já estava registrado como pendência antes da 5.7 (UI que preenche
  `SupervisorStepConfig` por passo e a UX de retomada de um run `awaiting_human`).
- A 6.1 abre a Fase 6 sem precisar de nenhum código novo de persistência: commit-sombra por passo com
  trailers correlacionáveis (5.2) e diff estruturado entre SHAs (5.3) já existiam. O que faltava era
  *listar*, não só ler um passo por vez. `Store::list_run_steps`/`list_node_steps` reusam a mesma
  lista de colunas de `get_step` através de uma constante `STEP_SELECT_SQL` compartilhada (evita
  repetir 11 colunas em três lugares) e ordenam por `step_index` (dentro de um run) ou `rowid` (entre
  runs, ADR-028) — nenhuma coluna nova, nenhuma migração. `get_step_diff`, exposto como comando
  Tauri junto dos outros dois, devolve `VcsService::diff` (não truncado, ao contrário do
  `diff_evidence` da 5.3) entre os dois snapshots do passo, ou `[]` quando um deles ainda não existe
  — nunca erro, mesma política de degradação de `evidence::build_evidence_package`. A suite Rust
  chegou a 92 testes; o novo cobre `list_run_steps` preservando a ordem do plano dentro de um run e
  `list_node_steps` misturando dois runs do mesmo agente sem vazar passos de outro agente.
- A 6.2 liga o botão **Histórico** do topo, desabilitado desde o M2. `Store::list_history_entries`
  (comando `list_history_entries`) é a primeira consulta que atravessa fluxos: junta `steps` a
  `runs`/`flows` (`LEFT JOIN` em `nodes`, defensivo) e devolve tudo já achatado — nome do fluxo,
  status/horário do run — para a tela não precisar de uma segunda chamada por linha. `HistoryPanel`
  (novo, `src/history/`) busca a lista uma vez e filtra fluxo/agente/status/data inteiramente no
  cliente; filtro por arquivo busca diff sob demanda só nos passos já filtrados pelos outros campos,
  com debounce e cache em memória (`ADR-029`). Selecionar uma linha mostra prompt completo, veredito
  do supervisor decodificado (`SupervisorVerdict` da 5.5, mesmo contrato JSON) e a lista de arquivos
  via `get_step_diff` (6.1). Sem nenhuma migração ou dependência nova; CSS segue o mesmo vocabulário
  visual de `.node-inspector` (cores, raios, sombras, monoespaçada para metadados). A suite Rust
  chegou a 93 testes (`list_history_entries` cobrindo duas execuções em fluxos diferentes, ordem por
  recência, e o contexto de fluxo/run anexado a cada linha); frontend verificado por `tsc -b` e
  `vite build` limpos, sem chunk novo de erro. Sem verificação interativa em navegador: este ambiente
  não tinha a extensão Chrome disponível para abrir o painel de verdade e clicar nos filtros —
  registrado como pendência explícita, não omitido.
- A 6.2a troca o texto fixo "No M5..." da aba Histórico do inspector por `NodeHistoryTab`, que reusa
  `list_history_entries` (a mesma consulta da 6.2) filtrada por `nodeId` no cliente, em vez da
  `list_node_steps` que a 6.1 tinha previsto para isto (`ADR-030` registra por quê: a consulta mais
  larga já vem com fluxo e horário do run prontos, que a mais estreita não tem). Cada linha expande
  inline para mostrar prompt completo, veredito do supervisor e arquivos alterados com sua pasta
  (`get_step_diff`, cache por `stepId`); um botão abre o `HistoryPanel` completo já filtrado por este
  agente (`initialNodeId`, nova prop). `App.tsx` trocou `historyOpen: boolean` por `historyRequest:
  { nodeId? } | undefined`, único estado compartilhado entre o botão global e todos os inspectors
  abertos. Nenhuma mudança no core Rust — suite continua em 93 testes; frontend verificado por
  `tsc -b`/`vite build` limpos, mesma ressalva de teste interativo da 6.2.
- A 6.3 fecha o diff lado a lado. `VcsService::file_patch` (novo) devolve o patch completo de um
  arquivo entre dois SHAs — teto de 4.000 linhas (`FILE_PATCH_MAX_LINES`), não um resumo como
  `diff_evidence` — exposto como comando `get_file_patch`. `parseUnifiedDiff` (novo,
  `src/history/diffParser.ts`) lê os hunks do patch e pareia blocos `-`/`+` consecutivos
  posicionalmente em duas colunas alinhadas (`ADR-031` explica por que reformatar o patch do git em
  vez de diferenciar dois arquivos no cliente). `DiffViewer` (novo, `src/history/`) usa isso com
  navegação ←/→ entre os arquivos alterados do passo, integrado ao `HistoryPanel`: selecionar um
  passo já seleciona seu primeiro arquivo, e a lista de arquivos virou clicável. `NodeHistoryTab`
  não ganhou o viewer (largura insuficiente no card do inspector) mas seu botão para o histórico
  completo agora leva a essa experiência. Suite Rust: 93 → 95 testes (`file_patch` cobrindo patch
  completo sem truncar e o teto de linhas); o parser de diff foi verificado manualmente contra
  quatro casos (modificação pareada, arquivo novo, arquivo removido, marcador de fim de arquivo sem
  nova linha) num script descartável antes de entrar no código, já que o projeto não tem test runner
  de frontend configurado — `tsc -b`/`vite build` seguem limpos, mesma ressalva de teste interativo
  das fatias anteriores da Fase 6.
- A 6.4 fecha o step detail. Migração `0003` acrescenta `steps.supervisor_evidence_json`;
  `evaluate_step` (5.6) agora devolve o `EvidencePackage` junto do veredito, e `record_supervisor_
  verdict` persiste os dois juntos, na mesma `UPDATE` — congelado, nunca reconstruído depois
  (`ADR-032` explica por que: comandos de verificação re-executados podem dar resultado diferente
  do que fundamentou a decisão de verdade). `HistoryPanel` ganhou abas no painel de detalhe: Resumo
  (conteúdo já existente), Evidências (`EvidenceView`, novo — diff truncado como o supervisor viu,
  distinto do diff completo ao vivo do `DiffViewer`/6.3; comandos de verificação com exit code e
  saída; cauda do transcript congelada) e Transcript (`TranscriptView`, novo — busca sob demanda via
  `get_step_transcript`, comando novo, com cauda de 200 KB, bem mais generosa que os 8 KB do pacote
  de evidências). `NodeHistoryTab` não ganhou as abas, mesmo raciocínio de espaço da 6.3. Suite
  Rust: 95 → 96 testes (`record_supervisor_verdict_freezes_the_evidence_package_with_the_verdict`,
  cobrindo persistência e leitura via `get_step` e `list_history_entries`); frontend verificado por
  `tsc -b`/`vite build` limpos, mesma ressalva de teste interativo das fatias anteriores.
- A 6.5 fecha o catálogo de tarefas sem tocar o core. `HistoryPanel` ganhou um alternador Timeline/
  Catálogo no cabeçalho; `RunCatalog` (novo) agrupa os `HistoryEntry` já carregados por `runId` no
  cliente — mesmo raciocínio de reuso da 6.2a (`ADR-030`), agora formalizado no `ADR-033` para as
  duas colunas que *não* entraram: "arquivos" (exigiria um `git diff` por passo de cada run listado,
  caro para uma tabela — clicar numa linha volta para a Timeline já filtrada por aquele run, onde o
  `DiffViewer`/6.3 continua disponível por passo) e "custo" (rotulado "Tokens (estimado)": o app não
  vê a API do provedor de cada CLI, então uma cifra em dinheiro seria fabricada; usa a mesma
  heurística de ~4 caracteres/token do preview do inspector, somada sobre os prompts enviados).
  Nenhuma mudança no core Rust — suite permanece em 96 testes; frontend verificado por `tsc -b`/
  `vite build` limpos, mesma ressalva de teste interativo das fatias anteriores.
- A 6.6 fecha a Fase 6. `VcsService::revert_to_snapshot` (novo) reverte o work-tree para um SHA
  exato via `reset --hard` no repositório-sombra — não `checkout -- .`, que não removeria arquivos
  criados depois do alvo — sempre precedido por um snapshot de segurança automático do estado atual
  (`ADR-034`: nenhum revert é uma via de mão única). Comando Tauri `revert_workspace_to_sha` recebe
  o SHA alvo diretamente, cobrindo tanto reverter para `snapshotBefore`/`snapshotAfter` de um passo
  quanto desfazer um revert anterior com o mesmo comando. `RevertControls` (novo) entra na aba
  Resumo do `HistoryPanel`, com confirmação de dois cliques (mesmo padrão do botão de sair) e aviso
  explícito — sem detecção automática de run ativo (`ADR-034` explica por quê). Suite Rust: 96 → 99
  testes, com foco extra em segurança: restaura conteúdo e remove arquivo criado depois do alvo;
  `.git` do workspace (simulado no teste com um `HEAD` falso) sobrevive inalterado; reverter para o
  `safetySha` desfaz exatamente o revert anterior. Frontend verificado por `tsc -b`/`vite build`
  limpos — sem exercício manual contra um workspace real, mesma ressalva das fatias anteriores.

## ADR-035 — `attach()` faz replay do ring buffer em todo attach, não só no primeiro

**Status:** aceito — 2026-08-15

Bug reportado duas vezes com print: cards de terminal (fora do modo tela cheia) ficando
completamente em branco enquanto o agente ainda está rodando, com perda do texto/contexto anterior.
A primeira hipótese (perda de conteúdo do `<canvas>` do xterm.js ao desanexar/reanexar o portal na
transição para tela cheia) foi corrigida, mas o segundo print provou que o problema também ocorre
sem nunca passar por tela cheia — a causa raiz estava em outro lugar.

**Causa raiz.** `DaemonService::attach` (Rust) deduplica por `terminal_id` num `HashSet`: só o
*primeiro* `attach()` para um terminal abre a thread que assina o stream ao vivo no daemon — e é
só essa assinatura (`SessionManager::subscribe`) que faz o replay do ring buffer da sessão. Todo
`attach()` seguinte para o mesmo `terminal_id` retornava imediatamente, sem fazer nada. Isso é
correto para o caso que a dedupe foi desenhada para resolver (múltiplos ouvintes no mesmo webview
não precisam de N threads encaminhando os mesmos eventos `pty://output`, já que `emit` é global).
Mas é errado quando quem chama `attach()` de novo é uma instância *nova* de `Terminal` do xterm.js —
seu buffer interno nasce vazio, e sem replay ela só recebe daí pra frente, ficando em branco até
o próximo byte de output do agente. `TerminalPane` chama `attachPty` sempre que monta e a sessão
inicial está `running` (linha ~291), então qualquer remontagem do componente — StrictMode em dev,
ou qualquer futura mudança que force isso — reproduz o sintoma exatamente como reportado.

**Correção.** Novo comando `Command::Replay { terminal_id, after_sequence }`: consulta pontual
(`SessionManager::replay`) que lê o ring buffer e devolve os eventos bufferizados sem registrar
assinante — sem abrir uma segunda via de encaminhamento ao vivo. Em `DaemonService::attach`, quando
a dedupe indica que já existe uma thread ao vivo para esse terminal, o caller ainda dispara esse
replay pontual numa thread própria e emite `pty://output` para o webview a partir dele. Deliberado:
esse caminho **não** chama `handle_daemon_event` — esses bytes já foram processados pela
orquestração (detecção de conclusão de step etc.) na primeira passagem; reprocessar o replay
duplicaria esse efeito. Quando a dedupe permite abrir a thread nova (primeiro attach, ou a anterior
já morreu), o `subscribe()` existente já faz seu próprio replay internamente — o caminho novo só
roda no ramo "já tem alguém ao vivo", nunca os dois ao mesmo tempo, evitando emitir o mesmo trecho
de output duas vezes.

Suite Rust: 99 → 100 testes; novo teste conecta, spawna um processo, lê `Replay` sem nunca chamar
`subscribe`/`Attach`, confirma que o ring aparece mesmo sem assinante, e que `after_sequence` além
do último evento devolve vazio. Frontend não mudou (já chamava `attachPty` sem segundo argumento,
ou seja `after_sequence = 0` — passa a replayar o ring inteiro, até `MAX_RING_BYTES` = 4 MiB).
`tsc -b`/`vite build` limpos; sem exercício manual num app empacotado real, mesma ressalva de
sempre — não há como confirmar visualmente que o sintoma para de ocorrer nesta sessão.

## ADR-036 — Proxy de domínio por terminal, sem MITM; escopo por processo, não por passo

**Status:** aceito — 2026-08-16

A 7.1 pede allowlist de domínios por nó com bloqueios rastreáveis. Três decisões deliberadas.

**Um listener por `terminal_id`, não um proxy compartilhado.** Um único proxy para todos os agentes
exigiria descobrir de qual processo veio cada conexão (via porta de origem, PID, algo frágil) para
aplicar a allowlist certa e atribuir um bloqueio ao nó certo. Abrir um `TcpListener` dedicado por
terminal, com sua própria allowlist fechada no closure do `accept_loop`, torna essa atribuição trivial
e correta por construção — o preço é uma porta OS por terminal ativo, irrelevante no volume deste app.

**Sem MITM.** Decifrar TLS exigiria gerar um certificado raiz local e convencer cada CLI de agente a
confiar nele — complexidade e superfície de ataque que este produto não precisa. Para `CONNECT` (o
caminho de toda chamada HTTPS, que é o que os provedores de LLM usam), só a linha `CONNECT host:porta`
é inspecionada antes de abrir o túnel; depois disso os bytes passam direto, nunca decifrados. Isso
significa que a allowlist só enxerga o domínio de destino, não o caminho/query da requisição — aceito,
porque o objetivo é impedir exfiltração para domínios não autorizados, não inspecionar payload.

**Escopo por processo (todo `spawn_pty`), não por passo orquestrado.** O watcher de escopo de escrita
(5.1) só liga durante um passo — faz sentido, porque escopo de escrita é uma pergunta sobre o que
aconteceu *durante aquela tarefa*. Rede é diferente: `HTTP_PROXY`/`HTTPS_PROXY` só podem ser definidos
no momento em que o processo nasce (variável de ambiente, não algo injetável depois), e a maioria dos
agentes é iniciada manualmente pelo botão "Iniciar" muito antes de qualquer orquestração começar. Se o
proxy só ligasse dentro de um run, todo terminal manual ficaria sem proteção alguma. Por isso
`commands::spawn_pty` abre o proxy incondicionalmente, e ele mora pelo tempo de vida do processo, não
de um passo.

Suite Rust: 100 → 106 testes. `verification::run_one` também passou a redigir `stdout_tail`/
`stderr_tail` pela mesma política do transcript do PTY (7.3), com teste de regressão dedicado.

## ADR-037 — Onboarding e preferência de tema em `localStorage`, não no core

**Status:** aceito — 2026-08-16

A 8.1/8.5/8.6 (paleta de comandos, atalhos, onboarding) e a 8.2 (tema) chegam sem estado novo no
SQLite. Deliberado: "já vi o onboarding" e "prefiro tema escuro" são propriedades do *dispositivo/
navegador local*, não do fluxo (`flows.definition_json`) nem de nada que outro dispositivo abrindo o
mesmo core precisaria enxergar. Persistir isso no core misturaria preferência de UI com estado de
domínio, e obrigaria migração de schema para algo que `localStorage` já resolve de graça, no mesmo
processo em que já vive a página. Se o app um dia sincronizar entre máquinas, este é exatamente o
tipo de dado que **não** deveria viajar nessa sincronização.

A paleta de comandos (`CommandPalette.tsx`) não introduz nenhuma ação nova — cada entrada chama a
mesma função que o botão correspondente na topbar já chamava (`addNode`, `startRun`, `importFlow`,
`exportFlow`). Isso é deliberado: um segundo caminho de acesso não deve significar um segundo lugar
para lógica de negócio divergir da UI principal.

`tauri build` (8.7) já produzia `.app`/`.dmg` funcionais sem nenhuma configuração adicional além do
que `create-tauri-app` gera por padrão — não assinado/notarizado (exigiria uma Apple Developer ID,
fora de escopo aqui), mas suficiente para o DoD "monta e roda o primeiro fluxo sem explicar nada".

## ADR-038 — Jail Seatbelt é reimplementação própria, não depende do `ai-jail`

**Status:** aceito — 2026-08-16

O usuário trouxe o `ai-jail` (Fabio Akita, GPL-3.0, github.com/akitaonrails/ai-jail) pro projeto como
referência pra 9.2. Ele já resolve exatamente o problema (perfil Seatbelt no macOS, bwrap/Landlock no
Linux) e foi usado nesta sessão pra *validar* a abordagem — construído e testado via
`sandbox-exec -f profile.sb -- <cmd>` real neste ambiente, confirmando via `log show` que a negação de
leitura/escrita fora da pasta é de verdade a nível de kernel, não só detectada depois. Mesmo assim, o
código do `sandbox/` do ORQ não porta nem depende do `ai-jail`. Dois motivos, nenhum deles estilo:

**Licença.** `ai-jail` é GPL-3.0. Portar o código-fonte dele pro módulo `sandbox/` (ou linkar como
dependência Rust) faria o binário combinado herdar obrigações GPL — decisão de licenciamento que afeta
o projeto inteiro e não deveria ser tomada implicitamente ao copiar um arquivo. Shell-out pro binário
`ai-jail` como processo externo evitaria linking, mas não evita a segunda razão abaixo.

**Gerenciamento de PTY conflitante.** `ai-jail` tem seu próprio loop de proxy de PTY (`pty.rs`) —
ele foi desenhado pra ser o processo pai direto do agente. O ORQ já tem isso: `daemon/sessions.rs`
gerencia PTYs via `portable-pty`, com seu próprio protocolo de eventos, ring buffer de replay e
`ChildKiller` por `terminal_id`. Encaixar o `ai-jail` no meio duplicaria essa camada.

A decisão: usar o `ai-jail` só como *ferramenta de validação* nesta sessão (confirmar que a abordagem
funciona, extrair a lista concreta de exceções necessárias — `/opt/homebrew`, o shim do Xcode CLT pro
`git`, os `mach-lookup` que toolchains dinamicamente linkadas precisam) e escrever `sandbox/mod.rs` do
zero, com escopo bem mais simples (uma pasta jailada, sem worktree/browser/docker/rlimit — o ORQ não
precisa de nenhum desses). `sandbox-exec` continua sendo só "o programa" do ponto de vista de
`CommandBuilder::new`, transparente pra `daemon/sessions.rs`. Limitação honesta herdada da validação:
CLIs baseadas em Node (`codex`) travam sob o perfil mesmo depois de liberar todo `mach-lookup`/IPC que
os logs do Seatbelt apontaram como negado — por isso o jail é opt-in por pasta, com aviso explícito na
UI, não um padrão silencioso.

## ADR-039 — Contexto automático via canal compartilhado, não polling de estado

**Status:** aceito — 2026-08-16

Duas decisões da 9.3/9.6 usam o mesmo formato de solução — reagir a "o agente terminou de responder" —
e valia registrar por quê ficaram parecidas.

**Contexto enviado uma vez, não a cada comando.** A pergunta original era literal ("toda entrada no
terminal deveria considerar os objetos vinculados"), mas implementar isso ao pé da letra (reinjetar o
bundle inteiro antes de cada comando digitado) geraria mensagens cada vez mais longas e repetitivas, e
não é como CLIs de agente (Claude Code, Codex etc.) esperam receber contexto — elas mantêm memória de
conversa própria depois do primeiro turno, então repetir é redundante, não reforço. A escolha (também
confirmada com o usuário): enviar uma vez, logo que o processo do agente de verdade sobe — igual um
system prompt — e reenviar só se o conjunto vinculado mudar com a sessão já rodando, debounced pra não
disparar a cada tecla de edição no inspector.

**Relay dispara em "atividade concluída", reaproveitando o canal do modo Chat.** A 9.6 precisava
detectar quando a saída de um agente "terminou" pra disparar o próximo — em vez de inventar um segundo
mecanismo de detecção, reaproveita exatamente o timer de 1.2s de quietude do PTY que já alimenta a
presença do modo Chat (`chatActivity`). Isso significa que o relay herda a mesma imprecisão que aquele
timer já tinha (pode disparar cedo demais numa resposta rápida seguida de uma pausa longa de
processamento) — aceito, porque introduzir uma segunda heurística de "fim de resposta" só pro relay
criaria duas fontes de verdade divergentes sobre o mesmo evento. O canal (`onAssistantReply`, com o
último bloco "assistant"/"result" capturado) também serve o botão "Gerar via IA" de artefato (9.4),
que só usa a metade manual dele — não precisou de um segundo canal.
