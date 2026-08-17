# Arquitetura do Orquestrador

## Objetivo e limites

O Orquestrador e uma aplicacao desktop local. A UI nunca chama um modelo ou servico remoto: ela
edita grafos e apresenta eventos produzidos pelo core. Somente processos-filho de agentes CLI
podem receber configuracao de proxy e acessar a rede.

## Componentes

```text
React/React Flow/xterm.js
          |
   comandos Tauri tipados
          |
          v
Core Rust/Tauri ---------------- IPC local ------------------+
  orchestrator -> cliente ptyd       |                       |
       |                             v                       |
       |                    daemon PTY -> processo do agente  |
       |                             |                       |
       |              stream de bytes -> eventos Tauri ------+-> UI
       +-> watcher -> eventos FS -> event log ----------------+
       +-> vcs -> snapshots/diffs -> repositorio-sombra       |
       +-> store -> SQLite WAL (eventos append-only) ----------+
       +-> security -> redaction/keychain/proxy/escopo         |
```

## Modelo de execucao

O grafo visual e configuracao persistida; o log de eventos e a fonte de verdade da execucao. O
estado corrente e uma projecao reproduzivel desse log. A maquina de estados usa transicoes
explicitas e rejeita arestas invalidas.

O desenho segue quatro ideias verificadas no codigo local do LangGraph:

1. separar a definicao do grafo de sua instancia compilada/executavel;
2. identificar uma execucao por `run_id`, equivalente ao `thread_id` de um checkpointer;
3. persistir checkpoints antes de interrupcoes e permitir retomada explicita;
4. tratar decisao/roteamento como dados validados, nao como controle implicito em texto.

LangGraph nao entra como dependencia de runtime. Seu runtime Python e seu modelo de chamadas a LLM
conflitariam com o requisito de core Rust local e com a regra de que apenas CLIs falam com modelos.

## Fronteiras e fluxo de dados

- A UI envia intencoes (`start_run`, `spawn_pty`, `write_pty`, `pause_run`), nunca SQL ou comandos
  de shell arbitrarios montados no front.
- O core publica envelopes ordenados `{ eventId, runId, sequence, occurredAt, payload }` por canal
  Tauri. Saida de PTY e transmitida; nao existe polling.
- Cada passo congela snapshot anterior, registra o prompt exato, executa, detecta termino, congela
  snapshot posterior e entao supervisiona.
- Transcripts ficam em arquivos append-only redigidos; o SQLite guarda caminho, hash e metadados.
- Prompts e vereditos sao dados UTF-8. Bytes de terminal permanecem bytes ate a camada de xterm e
  uma copia sanitizada e persistida separadamente.

## Maquina de estados

```text
Idle -> Preparing -> Prompting -> Executing -> DetectingCompletion -> Supervising
                                                                      |     |     |
                                                               Approved Fix Escalated
                                                                   |    |      |
                                                            NextStep Prompting AwaitingHuman
```

`Paused`, `Failed`, `Done` e `Aborted` tambem encerram ou suspendem a projecao do no, sempre por
transicoes explicitas. `AgentStateMachine` valida cada aresta; o core grava estado anterior,
posterior e causa no event log antes de alterar a projecao em memoria. Se persistir falhar, o
estado anterior permanece intacto.

## Persistencia

SQLite opera em WAL. Tabelas normalizadas guardam fluxos, nos, arestas, runs e steps; `events` e
append-only. JSON de fluxo tem `schemaVersion` e nao inclui segredos. Migracoes sao monotonicamente
numeradas e aplicadas pelo core.

O append-only tambem e imposto no banco: triggers abortam `UPDATE` e `DELETE` em `events`. A
sequencia e calculada no mesmo `INSERT` que grava o evento, evitando uma janela de corrida entre
leitura do contador e escrita. A UI recebe o envelope pelo canal `orq://event`.

Snapshots usam um `GIT_DIR` separado de um worktree observado. Nenhuma operacao pode escrever em
`HEAD`, indice, stash, branches ou refs do repositorio do usuario. Antes do MVP, o spike S3 deve
demonstrar isso com hashes antes/depois.

## Concorrencia e backpressure

Cada PTY tem uma tarefa de leitura e uma fila serial de escrita. A fila impede intercalar entrada
humana e injecao automatica. Eventos de terminal usam lotes pequenos e limitados; o transcript em
disco e o registro duravel caso a UI fique atrasada. Watcher agrega eventos por 300 ms.

Durante um Run, `ActiveStepRegistry` possui no maximo um passo por `terminalId`. Ele recebe o mesmo
`DaemonEvent` usado pelo streaming, decodifica `Output`, encaminha `Exited` e ignora sessoes sem
passo ativo. Atividade do watcher e ticks entram pela mesma fronteira. Uma conclusao remove o passo
do registro antes de qualquer novo agendamento, tornando output/exit duplicado inofensivo.

No M1, bytes do PTY sao codificados em base64 apenas para atravessar o envelope de evento Tauri e
decodificados para `Uint8Array` antes de chegar ao xterm.js. Entrada usa `TextEncoder` e uma escrita
serial protegida por mutex. Resize e kill sao comandos separados. Ao destruir a janela, o manager
envia kill para todas as sessoes ainda registradas para evitar processos orfaos.

O ownership final do PTY pertence ao modo headless `orquestrador-ia --pty-daemon`. O core Tauri e
cliente desse processo por IPC local autenticado. Assim, reiniciar a UI nao fecha o descritor mestre
do PTY. O protocolo, recovery e limites estao em `docs/PTY_DAEMON.md`. A implementacao in-process
atual e uma etapa transitoria do M1 e sera removida quando o cliente IPC assumir os comandos.

## Fluxos, sessoes e adaptadores CLI

Um fluxo pode conter qualquer quantidade de nos de agente e cada no pode possuir no maximo uma
sessao PTY ativa. Nao existe singleton por provedor: varias instancias do mesmo CLI e combinacoes de
CLIs diferentes executam simultaneamente. A identidade duravel e `flowId + nodeId`; `terminalId` e
a sessao executavel substituivel associada ao no.

`cliAdapter` (binario, argumentos, modos interativo/headless e estrategias de conclusao) e separado
de `modelBackend` (servico/modelo autenticado dentro daquele CLI). Isso permite, por exemplo,
OpenCode com Z.AI/GLM ou DeepSeek sem fingir que cada modelo possui um executavel proprio. Presets
iniciais: Codex, Claude Code, Gemini CLI, Aider (`aider`), Grok Build, Kimi Code, OpenCode, GLM via OpenCode,
DeepSeek via OpenCode e custom.

O fluxo ativo e uma preferencia duravel no SQLite. Trocar de fluxo salva o documento atual e
recarrega somente a projecao escolhida; nao encerra PTYs, pois o daemon continua sendo o owner.
Listagem e attach filtram estritamente por `flowId`, e o node fornece esse mesmo ID no proximo
spawn. Ao importar em outro fluxo, IDs de nos/arestas e referencias de gatilho sao remapeados para
evitar colisao com documentos que continuam armazenados.

O canvas nao define limite de coordenadas. Zoom possui faixa ampla para navegacao estilo Miro, e
nos/componentes sao redimensionaveis com apenas minimos ergonomicos. Posicao, largura, altura,
viewport e ordem visual pertencem ao fluxo persistido e sao restaurados pelo M2.

O inspector e uma camada de interface sobreposta ao canvas, nunca um modal. A selecao abre um card
editavel a direita; cards fixados permanecem lado a lado para comparacao. Alteracoes sao aplicadas
ao mesmo documento de fluxo e entram no autosave existente. As abas de conexoes derivam dados das
arestas; a aba de historico nao cria uma segunda fonte de verdade e consumira runs/steps do event
log unidos aos SHAs do repositorio-sombra quando o M5 estiver disponivel. Essa aba aplica filtro
por `nodeId`. Um botao global no topo consulta a mesma projecao sem filtro e oferece filtros por
fluxo, run, agente, data e caminho.

SQLite e Git-sombra possuem responsabilidades diferentes: SQLite registra causalidade, identidade
do agente, data/hora e decisoes; Git registra snapshots e diffs por arquivo. `runId + stepId +
nodeId` liga os dois. Atribuicao significa “mudanca observada entre os snapshots daquele passo”.
Autoria exata sob escrita concorrente no mesmo workspace exige isolamento por worktree ou trava de
escrita, portanto a UI nao apresentara essa inferencia como autoria comprovada.

Importacao/exportacao de fluxo cruza a fronteira por comandos Tauri dedicados. O core abre o
dialogo nativo, limita o arquivo, desserializa e valida schema, tipos, IDs, geometria e referencias
antes de persistir. A webview nao recebe permissao generica de filesystem. Importar substitui o
documento `default` em uma transacao e e bloqueado pela UI enquanto houver terminais ativos.

## Estrategia de testes

- unitarios: transicoes, orcamentos, schema de veredito, truncamento e redaction;
- integracao: agente falso deterministico, PTY, marcador sentinel, watcher e repositorio-sombra;
- contrato: comandos/eventos Rust-TypeScript e importacao JSON versionada;
- E2E: fluxo executor-supervisor, correcao automatica, limite e historico.
