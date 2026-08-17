# Modelo de segurança

Este documento descreve o que cada camada do M6 garante de verdade — e, com o mesmo peso, o que ela
**não** garante. Nenhuma camada abaixo substitui isolamento de sistema operacional (sandbox de
processo, namespaces, contêiner). Onde uma garantia depende disso e ainda não existe, está dito
explicitamente, não escondido atrás de linguagem vaga.

- A UI (webview) não tem capability HTTP e roda sob uma CSP restritiva
  (`default-src 'self'; connect-src 'self' ipc: http://ipc.localhost; script-src 'self'`, ver
  `src-tauri/tauri.conf.json`): sem `fetch`/`XMLHttpRequest` para origens externas, sem scripts
  inline. A UI nunca fala com a rede diretamente — toda chamada de rede real é feita pelo CLI do
  agente dentro do PTY, nunca pelo processo do app.
- **Proxy de domínio por nó (7.1, `proxy::ProxyService`):** cada terminal gerenciado recebe
  `HTTP_PROXY`/`HTTPS_PROXY` apontando para um listener local dedicado àquele `terminal_id`, com a
  allowlist de domínios configurada no nó. Para `CONNECT` (o caminho de toda chamada HTTPS — o que
  cobre virtualmente toda API de LLM) só o `Host` da linha `CONNECT` é inspecionado antes de abrir o
  túnel; o proxy **não decifra TLS**, então não vê nem pode filtrar o conteúdo da requisição, só o
  domínio de destino. Fora da allowlist: `403` para HTTP, o túnel nunca abre para `CONNECT`, e um
  evento `security.domain_blocked` é gravado e pausa o run ativo daquele terminal, quando existe um.
  **O que isto não garante:** proxy por variável de ambiente é uma convenção que o processo-filho
  precisa respeitar — um binário que ignore `HTTP_PROXY` (ou que resolva/conecte sockets diretamente,
  contornando a libc de HTTP padrão) não é impedido de sair pela rede sem passar pelo proxy.
  Isolamento de rede forte (garantir que *nenhum* pacote saia sem passar pelo proxy, independente do
  que o processo-filho decida fazer) exige firewall/namespace de rede do SO, não implementado aqui.
- **Segredos no keychain (7.2, `secrets` module):** o valor de um segredo configurado por nó vive só
  no keychain do SO — Keychain no macOS, Credential Manager no Windows, Secret Service no Linux, via
  a crate `keyring`. O layout do canvas (JSON persistido em SQLite, e qualquer exportação) só grava o
  *nome* da variável de ambiente configurada, nunca o valor; não existe comando Tauri para ler um
  valor de volta para o frontend — a única leitura acontece dentro de `spawn_pty`, que injeta direto
  no `env` do processo-filho. **O que isto não garante:** uma vez injetado no ambiente do processo, o
  segredo está sujeito a tudo que aquele processo (e qualquer coisa que ele exiba na tela, ou grave em
  arquivo) possa fazer com uma variável de ambiente comum — inclusive ecoar seu valor de volta no PTY,
  cenário coberto pela redação abaixo, não por este item.
- **Redação de segredos (7.3, `security::redact`):** um conjunto de padrões (`api_key=`/
  `Authorization: Bearer`/prefixos de token conhecidos como `sk-ant-`/`sk-`/`AIza`) é aplicado antes
  da persistência em três pontos: o transcript do PTY (`daemon::sessions::stream_output`, via
  `StreamingRedactor`, com uma janela retida de 512 bytes para não perder um segredo cortado entre
  dois chunks consecutivos do PTY), e a saída de comandos de verificação (`verification::run_one`,
  cujo resultado vira parte do pacote de evidências enviado ao supervisor e da aba Evidências do
  Histórico). A saída crua (não redigida) só existe em memória, no stream para o xterm.js — nunca é
  escrita em disco. **O que isto não garante:** é uma lista de padrões conhecidos, não um classificador
  geral de segredos; um token com formato não reconhecido passa. Diffs de arquivo (`vcs::VcsService`)
  não são redigidos — ver a seção do repositório-sombra abaixo.
- O watcher recursivo (5.1/7.4) cobre o `cwd`, agrupa eventos por 300 ms e compara caminhos relativos
  com a allowlist de globs (`writable_globs`). Violações observadas são persistidas
  (`security.write_scope_violation`), notificadas e pausam o run ativo. Isso é detecção posterior, não
  sandbox: o watcher observa a escrita depois que ela já aconteceu no disco, não a impede antes, e não
  observa nada fora do `cwd`. Garantia preventiva e visibilidade global de escrita dependem de
  isolamento de sistema de arquivos do SO, não implementado aqui. Desde 9.x (`start_manual_watcher`,
  `orchestrator::service`), esta mesma camada também cobre terminais iniciados manualmente (fora de um
  run orquestrado) — antes só cobria passos de um run. Para um terminal manual não há snapshot-sombra
  prévio pra reverter contra (`VcsService::snapshot_before` só roda em passos orquestrados), então a
  reação a uma violação é registrar o evento (`security.write_scope_violation`, `run_id: null`), avisar
  a UI e encerrar o processo — não reverter o arquivo escrito.
- **Jail real via Seatbelt (9.x, macOS, `sandbox::build_profile`):** um nó "folder" com a opção Jail
  habilitada faz o agente vinculado nascer sob `sandbox-exec` com um perfil que nega tudo por padrão e
  libera leitura só do necessário pro binário funcionar (sistema, toolchain, o binário do agente) e
  escrita só da pasta vinculada e um diretório de sessão temporário. Diferente do watcher acima, isto é
  aplicado pelo kernel *antes* da escrita/leitura, não detecção posterior — confirmado neste projeto via
  `sandbox-exec -f profile.sb -- <cmd>` seguido de `log show --predicate 'eventMessage contains
  "Sandbox"'`, mostrando `deny(1) file-write-data`/`file-read-data` reais fora da pasta. **O que isto
  não garante:** (a) a política de rede do jail é permissiva (`network-outbound`/`network-inbound`
  liberados) — quem restringe domínio é o proxy por nó (7.1), uma camada separada, não o jail; (b) o
  conjunto de `mach-lookup`/IPC liberado é mais amplo que o mínimo teórico porque toolchains
  dinamicamente linkadas (o Xcode CLT shim do `git`, por exemplo) precisam disso pra sequer rodar; (c)
  CLIs baseadas em Node (confirmado com `codex`, um script `#!/usr/bin/env node`) travam (`SIGABRT`) sob
  este perfil mesmo depois de liberar todo IPC que os logs do Seatbelt apontaram como negado — não são
  tratadas como compatíveis com o jail até serem validadas individualmente. Por isso o jail é opt-in por
  pasta, nunca padrão, com aviso explícito na UI. Em Linux e Windows o jail não está disponível
  (`sandbox::is_supported` retorna falso) — a única camada é o watcher "detectar + encerrar" acima,
  mais fraca por definição.
- **VS Code completo via code-server (10.x, `codeserver` module):** quando o nó de IDE abre "VS Code
  completo", o app sobe um `code-server` real (host de extensão de verdade, Open VSX por padrão) só em
  loopback (`--bind-addr 127.0.0.1:<porta livre>`), sempre com `--auth password` e uma senha nova a cada
  sessão (UUID v4, CSPRNG) passada só via `PASSWORD` no `env` do processo-filho — nunca em argumento,
  nunca gravada em disco, nunca logada. Embutido DENTRO da janela principal como um webview-FILHO (Tauri
  2, feature `unstable`, `Window::add_child`) ancorado por cima da área do nó de IDE no canvas — nunca
  `<iframe>` (confirmado com `curl` contra o processo real: o cookie de sessão do code-server é
  `SameSite=Lax`, que não sobrevive a uma navegação iframe-interna cross-site — o topo do app é
  `tauri://localhost`/`http://127.0.0.1:1420`, o code-server é outra porta em `127.0.0.1`, sites
  diferentes) nem uma janela do SO separada (testado e descartado nesta mesma sessão de desenvolvimento: o
  usuário quer o VS Code completo dentro do espaço do canvas, não numa janela flutuante à parte — um
  webview-filho tem seu próprio contexto de navegação de nível superior, como uma aba de verdade, então o
  cookie funciona igual a abrir a URL direto no navegador, sem o problema do iframe nem a janela solta). O
  login em si não usa cookie/cabeçalho manipulado à mão: o webview recebe um `initialization_script` que
  preenche e submete o formulário real de login (`input[name="password"]` + `form`) assim que a página
  carrega. O webview nativo não segue layout de CSS sozinho — o frontend sincroniza sua posição/tamanho a
  cada frame relevante (`codeserver_embed_bounds`) lendo o retângulo real do placeholder no DOM, cobrindo
  pan/zoom do canvas, arraste do nó, redimensionar e tela cheia. Sair do modo "VS Code completo" ou
  minimizar o nó só esconde o webview (`codeserver_embed_set_visible`) sem encerrar o processo; fechar o
  nó ou clicar "Encerrar" chama `codeserver_embed_close`, que derruba o webview e mata o processo — sem
  instância órfã em loopback. No
  macOS, roda dentro do mesmo jail Seatbelt do 9.x (`sandbox::build_profile`), restrito à pasta aberta —
  validado empiricamente com `sandbox-exec`/`log show` (não só na teoria) contra três incompatibilidades
  reais do Node/code-server sob o perfil original: resolução de caminho via `/opt` (component-a-component,
  não só `/opt/homebrew`), diretórios fixos de estado (`~/.config`, `~/.local/share`, redirecionados por
  `--config`/`XDG_DATA_HOME`) e sinalização entre o processo supervisor e o processo servidor reais do
  code-server (`(allow signal (target same-sandbox))` — sem isto o servidor morria em silêncio ~5s depois
  de subir). **O que isto não garante:** uma extensão instalada roda com a mesma permissão de SO que
  qualquer extensão de VS Code real teria — dentro da pasta jailada (ou sem limite nenhum, fora do macOS
  ou se o jail não estiver habilitado nesta sessão, caso em que `jailed` no retorno da abertura reflete
  honestamente `false`), nada aqui impede uma extensão maliciosa de fazer o que qualquer processo com essa
  permissão poderia fazer. A política de rede do jail já é permissiva (mesma ressalva do item anterior) —
  quem restringiria domínio, se algum dia acoplado a este fluxo, seria o proxy por nó (7.1), não o jail.
- O daemon PTY usa apenas IPC local, endpoint restrito ao usuário e token em arquivo `0600`. Isso
  reduz acesso acidental ou entre usuários, mas não protege contra malware com a mesma identidade
  do usuário. O token nunca aparece em argumentos, eventos ou transcripts.
- O repositorio-sombra (`vcs::VcsService`) grava snapshots num `GIT_DIR` bare proprio por workspace,
  sob a mesma raiz de dados do app. Todo comando git recebe `--git-dir`/`--work-tree` explicitos e
  o processo filho nunca herda `GIT_DIR`/`GIT_WORK_TREE`/`GIT_INDEX_FILE` do ambiente; nenhuma
  chamada toca `HEAD`, indice, stash, branches ou refs do repositorio real do usuario. O `.git` do
  workspace observado e excluido do conteudo snapshotado. Isso protege contra corrupcao acidental do
  historico do usuario, mas nao e um sandbox de leitura: o conteudo dos arquivos do workspace (que
  pode incluir segredos escritos por um agente) e commitado integralmente no repositorio-sombra sem
  a redaction aplicada aos transcripts. Falha ao criar um snapshot pausa o Run com evento explicito
  em vez de prosseguir sem garantia de estado observavel.
- **Lacuna conhecida, parcialmente endereçada:** sandbox de processo do SO tem cobertura real só no
  macOS (Seatbelt, item acima, opt-in por pasta) — namespaces/nftables no Linux e AppContainer no
  Windows continuam fora do escopo implementado. Fora do jail habilitado no macOS, todas as garantias
  acima são detecção, allowlist por convenção (variável de ambiente) ou isolamento de identidade de
  processo (`ChildKiller` por `terminalId`) — nenhuma delas impede um binário do agente, se comprometido
  ou malicioso, de ler qualquer arquivo legível pelo usuário do SO ou abrir qualquer conexão de rede que
  a libc padrão permita sem checar `HTTP_PROXY`. Rodar o app como um usuário do SO com privilégios
  mínimos, num diretório dedicado, continua sendo a mitigação real fora do macOS ou quando o jail não
  está habilitado.
- **Token do GitHub (10.x, `github` module):** guardado no mesmo keychain do SO usado pelos segredos por
  nó (7.2), com um identificador de conta fixo (`__app__`) no lugar de um `node_id` real — sem comando
  Tauri pra ler o valor de volta pro frontend, mesmo contrato de `secrets::resolve_secret`. Ao dar
  `git push`, o token é injetado só naquela chamada via `-c http.extraHeader="Authorization: Bearer
  <token>"` — nunca gravado em `.git/config`, nunca aparece em `git remote -v` (confirmado por teste,
  `git::tests::push_with_a_local_bare_remote_does_not_leak_the_token_into_remote_config`). **O que isto
  não garante:** durante a janela em que o comando `git push` está rodando, o token existe como argumento
  de processo — visível a inspeção de processo do mesmo usuário do SO (`ps`/`/proc`), mesma exposição já
  aceita e documentada para variáveis de ambiente de segredo injetadas em `spawn_pty`. Chamadas à API REST
  do GitHub (criar repositório, criar PR) enviam o token em `Authorization: Bearer` por HTTPS — protegido
  em trânsito pelo TLS, mas sujeito ao mesmo limite: um processo malicioso com a mesma identidade de
  usuário do SO poderia, em teoria, inspecionar a memória do processo do ORQ enquanto a chamada está em
  voo. Isolamento de processo forte contra esse cenário depende de sandbox de SO, mesma lacuna já
  documentada acima.

## Isolamento em relação a CLIs abertos fora do ORQ

- O daemon mantém `ChildKiller` somente dos processos que ele próprio criou. Encerrar, Abortar e
  Sair percorrem esse registro por `terminalId`; não existe busca por nome, `pkill`, `killall` ou
  sinal para sessão órfã. Um `claude` iniciado fora do aplicativo não entra no alcance do ORQ.
- Processos Claude internos recebem `DISABLE_AUTOUPDATER=1` e
  `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` somente no ambiente do filho. Isso evita atualização
  do executável compartilhado durante uma sessão externa e não altera o ambiente do sistema.
- Autenticação continua pertencendo ao Claude CLI e pode usar o credential store global. O ORQ não
  executa login, logout, atualização ou `config set` automaticamente. Um comando global digitado
  deliberadamente no PTY bruto ainda possui o alcance definido pelo próprio CLI.
- Dois processos no mesmo `cwd` veem os mesmos arquivos. Isolamento de processo não evita conflito
  lógico entre agentes internos ou externos editando simultaneamente o mesmo workspace; garantia
  forte de arquivos exige worktree ou cópia separada.
