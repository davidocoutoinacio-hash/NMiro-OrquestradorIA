# Registro rastreável de requisitos

Este documento consolida a especificação inicial e os pedidos feitos durante a validação manual.
`docs/PLANO.md` continua definindo a ordem de implementação; este arquivo registra o comportamento
esperado, o estado atual e onde ele foi tratado.

## Legenda

- **Entregue:** disponível no produto e validado por build/teste ou pelo teste manual informado.
- **Parcial:** existe uma fatia funcional, mas o marco original ainda possui trabalho pendente.
- **Planejado:** aceito no escopo e posicionado no plano, ainda sem caminho completo de runtime.

## Aplicação local, PTY e provedores

| Requisito | Estado | Implementação/decisão |
|---|---|---|
| Aplicação desktop local em Tauri, utilizável sem rede | Entregue | Core Rust, UI React e SQLite WAL; a UI não chama LLM nem recebe capability HTTP. |
| Cada agente usa o CLI oficial e a autenticação escolhida pelo próprio provedor | Entregue | OAuth/login acontece dentro do PTY; credenciais não passam pelo app. Codex e Claude foram validados manualmente. |
| PTY real interativo embutido no nó | Entregue | `portable-pty` no daemon e xterm.js no front, com bytes por eventos, entrada, resize, busca, kill e exit code. |
| Preservar terminal e PID ao fechar/reabrir a UI | Entregue no macOS | Daemon local versionado, autenticado, com list/attach, replay e shutdown explícito. Sessões sem descritor recuperável são classificadas como órfãs. |
| Vários terminais simultâneos, do mesmo ou de diferentes provedores | Entregue | Identidade `flowId + nodeId + terminalId`, sem singleton por provedor. |
| Provedores Codex, Claude, Gemini, Aider, Grok, Kimi, GLM, DeepSeek e OpenCode | Entregue | Presets de Shell, Codex, Claude, Gemini, Aider, Grok Build, Kimi Code, OpenCode, GLM via OpenCode e DeepSeek via OpenCode. |
| Botões Encerrar e Sair/encerrar agentes confiáveis | Entregue | Kill por sessão e shutdown confirmado em dois cliques, sem depender do ACK depois que o socket fecha. |
| Conteúdo do terminal sempre contido na borda e sem piscar ao redimensionar | Entregue | Fit em um frame e sem refresh forçado ou padding variável. Como num terminal nativo, a fonte-base permanece estável e ampliar o card revela mais linhas/colunas; ela só reduz para preservar uma grade mínima de 40×12 em cards pequenos. |
| Terminal e componentes nítidos ao aproximar o canvas | Entregue com supersampling limitado | Acima de zoom 1×, o xterm aumenta sua superfície interna até 4× e a reduz ao tamanho lógico; componentes usam antialiasing e precisão geométrica. O limite evita consumo descontrolado de GPU/memória. |
| Minimizar e reabrir um agente preserva a tela e o scrollback do terminal | Entregue | O xterm permanece montado e apenas fica visualmente oculto; minimizar não limpa, recria nem desanexa a sessão PTY. |
| Agente minimizado sinaliza trabalhando, pergunta e término | Entregue como presença visual | Engrenagem animada acompanha bytes chegando; após quietude, `?` indica saída com pergunta e `…` indica término/espera. É uma heurística de UI e não decide avanço do orquestrador. |
| Terminal com visual de chat, sem custo adicional de tokens | Entregue na primeira fatia | O modo Chat segmenta localmente os bytes já emitidos em mensagens do usuário, respostas, processamento, ferramentas/comandos, código e avisos. A caixa de mensagem escreve no stdin do mesmo PTY; o xterm bruto permanece montado e acessível pela alternância `Chat/PTY`, sem qualquer chamada de LLM. |
| Interações inspiradas em chats web de agentes de código | Entregue na camada visual inicial | Respostas têm leitura contínua, usuário usa balão próprio, processamento e ferramentas são eventos recolhíveis, código possui card e cópia, e o composer mostra trabalhando/pergunta/pronto. Diffs reais e checkpoints reutilizarão o Git-sombra no M5. |
| Distinguir claramente o que o agente pensa, executa, conclui, responde e pergunta | Entregue por classificação local | A tela normalizada reconhece marcadores e conteúdo para produzir Pensamento, Execução, Resultado, Resposta, Pergunta, Código, Usuário e Sistema. Perguntas recebem destaque e ação Responder; eventos técnicos são recolhíveis. |

## Canvas espacial e persistência

| Requisito | Estado | Implementação/decisão |
|---|---|---|
| Canvas infinito no estilo Miro, pan/zoom amplo | Entregue | React Flow sem limite de coordenadas, zoom 0,1%–1600%, grid e controles. |
| Aproximar-se aumenta todos os elementos proporcionalmente | Entregue | Zoom transforma o nó inteiro; `Cmd/Ctrl+roda` funciona também sobre terminais. |
| Posição, tamanho, viewport e desenho voltam exatamente após reiniciar | Entregue | Documento `schemaVersion: 1` persistido em SQLite com autosave transacional e debounce. |
| Componentes e terminais livremente redimensionáveis | Entregue | `NodeResizer` em agentes e tipos textuais, com dimensões persistidas. |
| Minimizar mostra apenas o símbolo; maximizar restaura conteúdo | Entregue | Estado compacto 56×56 e dimensões expandidas preservadas. |
| Componentes minimizados continuam livremente movíveis | Entregue | O ícone compacto é o próprio nó React Flow e preserva a nova âncora. |
| Expandir sem sobrescrever vizinhos e recolher para a origem | Entregue | Modos `spatial` (posição livre mais próxima) e `floating` (card em camada superior); recolhimento restaura a âncora. |
| Copiar, colar e duplicar componente/agente | Entregue | `Cmd/Ctrl+C`, `Cmd/Ctrl+V`, `Cmd/Ctrl+D` e menu; a cópia recebe novo ID e nunca compartilha PTY. |
| Excluir por Delete/Backspace, botão ou menu | Entregue | Remove nó, arestas e encerra sessões associadas. |
| Renomear agente diretamente sobre o terminal | Entregue | Nome editável inline e persistido pelo autosave. |
| Múltiplos fluxos/sessões desenhados e salvos | Entregue no núcleo do M2 | Seletor cria e troca fluxos; fluxo ativo persiste. PTYs continuam no daemon por `flowId + nodeId` e são reanexados ao retornar. Renomear/excluir e catálogo visual avançado permanecem acabamento. |
| Exportar/importar fluxo como JSON versionado | Entregue | Diálogo nativo no core, `schemaVersion: 1`, limite de 10 MiB e validação integral antes da substituição transacional. Importação fica bloqueada com terminais ativos. |

## Componentes e vínculos

| Requisito | Estado | Implementação/decisão |
|---|---|---|
| Agente, Identidade, Prompt, Regra, Artefato, Contexto, Supervisor, Gate e Comando | Entregue | Tipos-base persistidos e visualmente distintos. |
| Componente Pasta ligado a um ou vários agentes | Entregue | Caminho editável fornece `cwd` efetivo à próxima sessão dos agentes associados. |
| Selecionar pasta pelo Explorer/Finder nativo | Entregue | O inspector abre `rfd::FileDialog` no core Tauri para agentes e componentes Pasta; edição manual continua disponível e cancelamento não altera o valor. |
| Componente Unificador com um vínculo por membro | Entregue | União transitiva resolve associações efetivas e unificadores encadeados mesclam grupos. |
| Componente Condição dispara um agente após outro terminar | Entregue no fluxo sequencial | Uma seta de controle liga executor→Condição e a saída Condição→revisor vira execução. O texto da Condição é injetado obrigatoriamente após `StepCompletion` correlacionado do executor, nunca por heurística visual. |
| Condição em CLI interativo e opção de loop | Entregue | Agente observado ainda em ProcessExit recebe IdleTimeout conjunto de 2,5 s quando ligado à Condição. O menu da aresta oferece Frente, Trás, Ida e volta e Loop; Loop reinicia o plano e continua somente até o orçamento global. |
| Ícones distintos por funcionalidade e ícone do provedor no agente | Entregue | Ícones funcionais e marcas via `@lobehub/icons`; licenças em `THIRD_PARTY_ASSETS.md`. |
| Tooltip do minimizado mostra o nome | Entregue | Tooltip visual inclui nome próprio e agentes associados. |
| Componente ligado a um agente mostra `(nome)`; vários mostram ícones e tooltip | Entregue | Associação é derivada das arestas, inclusive através do Unificador. |
| Quatro pontos de conexão por componente | Entregue | Handles superior, inferior, esquerdo e direito em modo de conexão livre. |
| Linhas de execução, supervisão e contexto visualmente coerentes | Entregue | Sólida, tracejada animada e pontilhada, com legenda fixa. |
| Alternar linha/seta e sentido de execução | Entregue no M2 | Linha/seta visual é independente da direção operacional persistida: frente, trás ou ida e volta. |
| Numerar arestas 1, 2, 3 para ordem hierárquica | Entregue no M2 | Novas conexões recebem ordem automática; menu permite edição e o canvas sinaliza ausência, duplicidade e lacunas. |
| Validar o caminho antes de executar | Entregue no núcleo do M3 | Compilador Rust bloqueia ordem ausente/duplicada, lacunas e destinos inalcançáveis; respeita frente, trás e ida e volta e sinaliza ciclos. |

## Prompts e execução

| Requisito | Estado | Implementação/decisão |
|---|---|---|
| Prompt ligado ao agente possui play para envio imediato | Entregue | Resolve contexto associado, usa bracketed paste, escreve no PTY e registra evento auditável. |
| Disparo manual, por tempo, hierarquia ou término de outro agente | Entregue no núcleo do M3 | Scheduler está ligado ao executor: persiste deadline, lança por ticker/cursor/conclusão correlacionada e garante disparo único. Manual posterior pausa em `awaiting_human`; botão de retomada entra em 4.5. |
| Término depende de evento confiável, não apenas silêncio | Entregue | ProcessExit, Sentinel e PromptRegex recebem o stream real; IdleTimeout exige quietude simultânea do PTY e do watcher `notify`, alimentado por eventos FS reais. |
| Orçamento global pausa sem abort silencioso | Entregue no núcleo do M3 | Limites de passos, tempo de parede e correções são validados e produzem motivo estruturado antes da próxima ação excedente. A projeção visual da pausa entra na ligação do executor. |
| Run/Step auditável e avanço correlacionado | Entregue no núcleo do M3 | Um único Step fica ativo; conclusão de outro terminal/run é rejeitada. Run, Step e eventos causais são persistidos atomicamente, incluindo prompt exato, transcript, duração e término inferido. |
| Botão Executar envia e avança o fluxo | Entregue no M3/M4 | Valida o plano nos dois lados, resolve contexto, injeta bracketed-paste e avança por eventos push; IdleTimeout recebe terminal e filesystem reais. |
| Pausar, retomar, assumir controle e abortar | Entregue no M3 | Controles aparecem durante o Run; pausa congela detecção/avanço sem matar PTY, controle humano é auditado, retomada rearma clocks e abort encerra apenas o terminal ativo. Reverter depende dos snapshots do M5. |
| Estado visual do Run no canvas | Entregue no M3 | Eventos push dirigem halo, pulso, badge, etapa/total e progresso na borda; minimizado mantém cor e tooltip. Não depende de interpretar texto do CLI. |
| Pacote de evidências truncado para o supervisor | Entregue no núcleo do M4 | `evidence::build_evidence_package` monta diff truncado por arquivo (`VcsService::diff_evidence`), cauda do transcript, a etapa do plano e a saída de comandos de verificação a partir só do `stepId`; degrada para diff vazio com motivo explícito quando faltam snapshot/cwd. |
| Runner de comandos de verificação (`test`/`lint`/`build`) | Entregue | `verification::run_verification_commands` roda comandos configurados em sequência no `cwd` do passo, via shell do SO, com timeout individual e captura de exit code + cauda truncada de stdout/stderr. Ainda sem persistência/UI para configurar quais comandos rodar por nó. |
| Chamada do supervisor headless com contrato JSON estrito | Entregue | `supervisor::call_supervisor` roda o CLI do supervisor fora do PTY, valida a resposta contra `SupervisorVerdict` (schema imposto pelo próprio tipo Rust) e tenta uma vez mais se a primeira resposta não validar. Exposto como comando Tauri `call_step_supervisor` para inspeção manual. |
| Laço supervisor → executor com correções limitadas | Entregue no núcleo do M4 | `OrchestrationService::finish_step` persiste o veredito (`steps.supervisor_verdict_json`) e aplica: `approve` avança o plano, `request_changes` relança o mesmo leg com um prompt de correção, `escalate` põe o run em `awaiting_human` (5.6). Dois orçamentos independentes forçam o escalonamento: o global do run e um por etapa que reseta a cada aprovação (`RunBudget.maxCorrections`, 5.7, ADR-027). Falha da própria chamada ao supervisor pausa o run em vez de assumir aprovação. Sem UI ainda para configurar `program`/`args`/comandos de verificação por passo — só o comando manual `call_step_supervisor`. |

## Inspector, histórico e ergonomia

| Requisito | Estado | Implementação/decisão |
|---|---|---|
| Inspector flutuante à direita, sem modal | Em desenvolvimento | M2.3.5: Editar/Histórico/Conexões, resize, pin, Esc e Cmd/Ctrl+Enter. |
| Preview resolvido: identidade + regras + artefatos + contexto + prompt | Entregue no M2 manual | Inspector mostra o mesmo pacote usado pelo play, componentes incluídos, variáveis destacadas e estimativa de tokens. Valores de runtime serão fornecidos pelo M3. |
| Inspector minimizável e recolhido por padrão | Entregue | Clicar em componente abre somente o cabeçalho lateral; restaurar mantém edição, abas e pin do card montado. |
| Snapshot Git-sombra antes/depois de cada passo | Entregue no M4 | `vcs::VcsService` cria `snapshotBefore` imediatamente antes da injeção do prompt e `snapshotAfter` após a conclusão do passo e a estabilização do lote do watcher; SHAs ficam em `steps.snapshot_before/after`. Nunca toca HEAD/índice/stash/branches do usuário; falha pausa o Run com `vcs.snapshot_failed`. |
| Histórico Git/GitHub por agente no inspector | Entregue no núcleo do M5 | `NodeHistoryTab` (6.2a) substitui o texto fixo da aba Histórico: lista os passos deste agente (`list_history_entries`, 6.2, filtrado por `nodeId`), com data/hora do run, status e, ao expandir, prompt completo, veredito do supervisor e arquivos alterados com pasta (`get_step_diff`, 6.1). Um botão abre o histórico completo (`HistoryPanel`, 6.2) já pré-filtrado por este agente. Sem verificação interativa em navegador real neste ambiente. |
| Botão global de histórico no topo | Entregue no núcleo do M5 | `HistoryPanel` abre a partir do botão **Histórico** do topo: timeline consolidada (`list_history_entries`, 6.2), filtros por fluxo/agente/status/data no cliente e por arquivo sob demanda (`get_step_diff`, ADR-029), com prompt completo e veredito do supervisor ao selecionar uma linha. Ainda sem verificação interativa em navegador real (ambiente sem display), aba Histórico do inspector (6.2a) e diff lado a lado navegável (6.3) continuam pendentes. |
| Timeline, diff, detalhe e catálogo auditável | Entregue no núcleo do M5 | Derivados do event log append-only e snapshots-sombra; SQLite guarda causalidade/metadados e Git guarda conteúdo/diffs. Timeline global, por agente, diff lado a lado navegável, step detail (evidências congeladas + transcript), catálogo de runs filtrável e reverter workspace entregues pela 6.2 a 6.6 (`HistoryPanel`/`NodeHistoryTab`/`DiffViewer`/`EvidenceView`/`TranscriptView`/`RunCatalog`/`RevertControls`). Fase 6 completa; sem verificação interativa em navegador real neste ambiente. |
| Reverter para qualquer snapshot | Entregue no núcleo do M5 | `VcsService::revert_to_snapshot` (6.6) reseta o work-tree para o SHA exato de qualquer snapshot-sombra (`reset --hard`, remove arquivos criados depois do alvo), sempre precedido por um snapshot de segurança automático — nenhum revert é uma via de mão única (ADR-034). `.git` do workspace do usuário nunca é tocado. Confirmação de dois cliques na UI (`RevertControls`), sem detecção automática de agente ativo naquele workspace. |

## Segurança

| Requisito | Estado | Implementação/decisão |
|---|---|---|
| Somente processos de agentes acessam rede | Parcial | UI sem HTTP/CSP restritiva; proxy allowlist e sandbox pertencem ao M6. |
| Segredos fora do JSON/log/transcript | Parcial | Autenticação pertence ao CLI e transcript tem redaction incremental; keychain em M6. |
| Excluir sessão órfã não mata PID desconhecido e não reaparece | Entregue | `DismissOrphan` remove apenas o registry durável; nenhum sinal é enviado ao PID potencialmente reciclado. |
| Escrita fora do escopo pausa e alerta | Entregue em modo detectivo | Globs são editáveis por agente; mudança dentro do `cwd` fora do escopo gera evento, alerta e pausa. Escritas fora do `cwd` exigem sandbox no M6. |

## Critério de atualização

Todo novo pedido aceito deve entrar neste arquivo, receber posição em `docs/PLANO.md` e, quando exigir
uma escolha arquitetural, gerar ou atualizar uma ADR em `docs/DECISIONS.md`. Um item só muda para
**Entregue** quando existe um caminho funcional real; configuração visual sem runtime fica
explicitamente marcada como **Parcial**.
