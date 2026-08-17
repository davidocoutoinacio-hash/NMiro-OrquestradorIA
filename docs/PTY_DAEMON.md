# Daemon de PTY

## Objetivo

`orq-ptyd` mantem PTYs e processos de agentes vivos independentemente da janela e do processo da
UI. A aplicacao Tauri pode fechar, reiniciar e recuperar sessoes sem perder o descritor mestre do
PTY, o scrollback persistido ou o PID.

O daemon nao chama LLMs, nao implementa autenticacao de provedores e nao abre conexoes de rede. Ele
somente cria processos-filho, transporta bytes por IPC local e persiste transcripts redigidos.

## Forma de distribuicao

O MVP usa o mesmo executavel Rust em dois modos:

```text
orquestrador-ia                  # processo Tauri/UI
orquestrador-ia --pty-daemon    # processo headless que possui os PTYs
orquestrador-ia --pty-daemon-ping
orquestrador-ia --pty-daemon-shutdown
```

Isso evita empacotar e assinar um segundo binario no macOS. O argumento e tratado antes de iniciar
qualquer runtime ou janela Tauri. Em uma versao futura o modo pode ser extraido para um sidecar sem
alterar o protocolo.

## IPC

- macOS/Linux: Unix domain socket no diretorio de runtime do usuario, nunca em `/tmp` global.
- Windows: named pipe restrito ao SID do usuario.
- Frames: tamanho `u32` big-endian seguido por JSON UTF-8. Payload de terminal usa base64 no MVP.
- Limite por frame: 1 MiB. Frames maiores sao rejeitados antes de alocar o payload.
- Cada conexao comeca com `hello { protocolVersion, token }`.
- O token aleatorio fica em arquivo com permissao `0600`; nunca e argumento de processo nem log.
- O socket/pipe aceita apenas o usuario atual. O token protege contra outro processo do mesmo
  usuario que encontre o endpoint por acaso; nao protege contra malware executando como o usuario.

### Pedidos

```text
hello              autentica e negocia versao
list_sessions      lista sessoes vivas e metadados
spawn              cria PTY, transcript e registro duravel
attach             assina output a partir de um offset de transcript
write              envia bytes para a fila serial do PTY
resize             altera rows/cols
kill               encerra uma sessao
shutdown           encerra sessoes conforme politica e para o daemon
ping                liveness/versao
```

O daemon nunca controla processos por nome. Kill e shutdown percorrem somente os `ChildKiller`
adquiridos no spawn das sessões presentes no registro em memória. Entradas órfãs nunca recebem
sinal por PID; provedores iniciados fora do aplicativo não são alvos do ciclo de vida do ORQ.

### Eventos

```text
output              terminalId, sequence, bytes
exited              terminalId, exitCode, signal
session_changed     snapshot de metadados
security_alert      violacao detectada pelo daemon
```

Cada sessao numera chunks de output. Ao anexar, a UI informa o ultimo `sequence` recebido. Se o
buffer em memoria ja tiver sido descartado, o daemon reproduz o transcript desde o offset pedido e
depois continua o stream ao vivo.

## Estado duravel

O daemon mantem `pty-sessions.json` por escrita atomica (`temp` + rename), contendo somente:

- `terminalId`, `providerId`, PID, comando e `cwd`;
- timestamps e estado (`running`, `exited`, `orphaned`);
- rows/cols, ultima sequencia e caminho do transcript;
- PID/start-time do daemon proprietario.

Credenciais, valores de `env`, entrada do usuario e bytes crus nao entram nesse arquivo. O
transcript continua redigido antes da escrita. O SQLite principal permanece propriedade do core
Tauri; na reconexao ele converte mudancas do daemon em eventos append-only idempotentes.

## Ciclo de vida

1. A UI tenta `ping` no endpoint conhecido.
2. Se nao houver daemon, adquire um lock exclusivo e inicia `current_exe --pty-daemon` destacado.
3. O daemon cria socket, token e registro com permissoes restritas.
4. `spawn` devolve apenas depois de registrar a sessao e abrir o transcript.
5. Fechar/reiniciar a UI apenas remove clientes IPC; agentes continuam.
6. `Sair e encerrar agentes` envia `shutdown` com kill e aguarda confirmacao.
7. `Sair mantendo agentes` desconecta a UI e deixa o daemon ativo.
8. Sem sessoes, o daemon encerra apos 60 segundos sem clientes.

## Crash e orfaos

- Crash da UI: daemon e agentes continuam; reabrir executa `list_sessions` + `attach`.
- Crash do daemon: o descritor mestre do PTY e perdido. Agentes que sobreviverem sao detectados por
  PID + start-time, marcados `orphaned` e nunca recebem nova entrada por engano.
- Para um orfao, excluir o componente executa `DismissOrphan`: remove o registro persistido sem
  enviar sinal ao PID. Reconexao nao e prometida depois que o daemon proprietario morreu.
- PID sozinho nunca identifica um processo: start-time e comando precisam coincidir para evitar
  matar um PID reciclado.

## Backpressure

Cada sessao tem reader dedicado, writer unico com fila limitada, ring buffer limitado e transcript
em disco como fonte de replay. Clientes lentos sao desconectados com erro explicito, sem bloquear o
agente. O daemon nunca mantem mutex global durante I/O de PTY, disco ou socket.

## Plano de migracao do M1 atual

1. Extrair `PtyManager` de dependencias Tauri usando um `EventSink` abstrato.
2. Definir protocolo versionado e testes de frame/limites.
3. Implementar servidor e cliente IPC Unix no macOS.
4. Mover spawn/write/resize/kill e transcript para o daemon.
5. Fazer comandos Tauri delegarem ao cliente IPC.
6. Implementar `list_sessions`/`attach` e restaurar nos no canvas. **Concluido no macOS.**
7. Adicionar named pipe Windows e socket Linux antes de declarar M1 multiplataforma.

## Teste de aceite

1. Iniciar Codex/Claude e guardar PID.
2. Encerrar completamente o processo Tauri sem matar o daemon.
3. Confirmar que agente e `orq-ptyd` continuam vivos.
4. Reabrir o app e verificar mesmo terminalId/PID e replay do transcript.
5. Digitar novamente e confirmar continuidade da sessao.
6. Sair com `encerrar agentes` e confirmar desaparecimento de ambos os PIDs.
7. Matar somente o daemon, reabrir e confirmar classificacao `orphaned`, sem anexar ao PID errado.

## Estado da implementacao

- protocolo v1 e limite de frame: implementados;
- servidor/client Unix autenticados: implementados;
- token e socket `0600`: validados no macOS;
- ping, listagem de sessoes e shutdown: implementados;
- ownership de PTY, spawn/write/resize/kill e transcript pelo daemon: implementados;
- boot automatico pelo Tauri e attach/replay de sessoes vivas no canvas: implementados;
- registry atomico em disco e classificacao conservadora de registros anteriores como `orphaned`:
  implementados;
- validacao forte PID + start-time antes de oferecer encerramento de orfao, backpressure estrito e
  named pipe Windows: pendentes antes de declarar o daemon completo e multiplataforma.
