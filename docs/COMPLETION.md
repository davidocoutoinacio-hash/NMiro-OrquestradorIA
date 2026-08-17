# Experimentos de deteccao de termino

## Metodologia

O runner usa repeticoes de um agente falso deterministico antes de medir CLIs reais. Cada caso
registra acerto, falso positivo e latencia. Um resultado de CLI so e publicado depois de no minimo
20 repeticoes por estrategia; autenticacao, custo e versao do CLI tambem devem ser registrados.

## Resultados atuais

| Agente | Modo | Estrategia | Repeticoes | Acerto | Falsos positivos | Estado |
|---|---|---:|---:|---:|---:|---|
| fake-agent | headless | ProcessExit | 1 | 100% | 0 | preliminar |
| fake-agent | interativo | PTY/process exit | 2 | 100% | 0 | Unicode, multiplas linhas e retorno sem deadlock |
| fake-agent | interativo | Sentinel | 1 unitario | 100% | 0 | marcador dividido entre reads |
| Codex CLI 0.147.0 | headless | ProcessExit | 1 | 100% | 0 | preliminar; retornou `ORQ_OK` |
| Claude Code 2.1.229 | headless | ProcessExit | 2 | 50% | 0 | OAuth via PTY; reteste retornou `ORQ_OK` |
| Gemini CLI 0.46.0 | headless | ProcessExit | 1 | 0% | 0 | solicitou autenticacao interativa |

`PromptRegex` depende do provider e ainda nao tem dados. `IdleTimeout` nao sera considerado valido
isoladamente; o detector implementado exige quietude simultanea do terminal e do filesystem.

## Implementacao no produto

Os quatro detectores agora vivem em `src-tauri/src/orchestrator/completion.rs`. A estrategia e
persistida no JSON do no, validada pelo core e exibida no terminal. Detectores textuais processam
bytes incrementalmente com buffer limitado; o Sentinel correlaciona obrigatoriamente `stepId`.
IdleTimeout nunca usa apenas silencio do PTY e marca o resultado como inferido. A alimentacao pelos
eventos do executor sequencial permanece na tarefa 4.3.

## Portao G0

G0 esta **aberto para iniciar a Fundacao**: PTY/ProcessExit funcionaram com Codex e Claude, kill foi
validado e S3 passou num fixture de 5 mil arquivos. A amostra estatistica de 20 repeticoes por CLI
continua pendente e deve ser executada antes de declarar M1 concluido, evitando consumir varias
chamadas pagas apenas para bloquear o scaffold local.

## Snapshot S3

Dois ensaios sobre o checkout LangGraph (672 arquivos fora de `.git`) criaram snapshots iniciais em
882 ms e 880 ms, ambos com `user_repo_untouched=true`. Um fixture gerado com 5 mil arquivos separou
o custo do baseline do custo por passo: baseline de 3.261 ms e snapshot incremental de 98 ms apos
alterar um arquivo. A separacao de `GIT_DIR` preservou `HEAD` e o mtime do indice do usuario.

S3 passa em corretude e no alvo operacional (< 500 ms por snapshot incremental). A criacao inicial
do repositorio-sombra e tratada como preparacao do workspace e deve aparecer como progresso antes
do run, pois pode levar alguns segundos.

## Observacoes ambientais

- Codex precisou rodar fora do sandbox do ambiente hospedeiro para inicializar seu app-server.
- Claude encerrou corretamente com codigo nao zero ao atingir o budget; isso confirma que
  `ProcessExit` transporta falhas, mas nao e uma execucao bem-sucedida do modelo.
- Claude autenticou por OAuth inteiramente dentro do PTY e, no reteste sem o budget artificial de
  US$ 0,05, retornou `ORQ_OK` e exit code zero. O core nao recebeu nem armazenou credenciais.
- Gemini exibiu um pedido de autenticacao. Um encerramento sem resposta util nao pode ser contado
  como sucesso apenas porque o processo terminou.
- O kill temporizado encerrou em 250 ms um agente falso deliberadamente bloqueado, propagando exit
  code nao zero sem deixar o probe preso.
