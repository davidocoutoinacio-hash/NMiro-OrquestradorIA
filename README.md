<!-- markdownlint-disable MD033 -->
<div align="center">

# Orquestrador IA

**Orquestração visual de múltiplos agentes de IA em CLI, num canvas espacial local.**

![Licença](https://img.shields.io/badge/licença-MIT-blue.svg)
![Plataforma](https://img.shields.io/badge/plataforma-Tauri%20v2-24C8DB.svg)
![Backend](https://img.shields.io/badge/backend-Rust-orange.svg)
![Frontend](https://img.shields.io/badge/frontend-React%20%2B%20TypeScript-3178C6.svg)
![Status](https://img.shields.io/badge/status-desenvolvimento%20ativo-yellow.svg)

</div>

---

## Sumário

- [O problema](#o-problema)
- [O que é o Orquestrador IA](#o-que-é-o-orquestrador-ia)
- [Principais características](#principais-características)
- [Provedores de IA suportados](#provedores-de-ia-suportados)
- [Arquitetura](#arquitetura)
- [Modelo de segurança](#modelo-de-segurança)
- [Stack tecnológica](#stack-tecnológica)
- [Instalação e uso](#instalação-e-uso)
- [Estrutura do repositório](#estrutura-do-repositório)
- [Estado do projeto](#estado-do-projeto)
- [Créditos e inspirações](#créditos-e-inspirações)
- [Contribuindo](#contribuindo)
- [Licença](#licença)

---

## O problema

Ferramentas de IA em CLI (Claude Code, Codex, Gemini CLI, Aider, entre outras) são poderosas
isoladamente, mas coordená-las manualmente esbarra em três atritos recorrentes:

1. **Organização.** Rodar dois ou três agentes ao mesmo tempo em abas de terminal separadas não
   escala: não há relação visual entre "quem está fazendo o quê", em qual pasta, nem por quanto
   tempo. O espaço de trabalho vira uma pilha de janelas sem estrutura.
2. **Coordenação entre agentes.** Encadear um agente executor com um agente revisor — ou definir
   que um passo só deve avançar depois que outro terminar, com correções limitadas antes de
   escalar para um humano — normalmente exige colar prompts manualmente entre terminais e vigiar a
   tela.
3. **Provedores e planos, não só APIs.** A maioria das ferramentas de orquestração de agentes
   assume acesso via API paga por token. Mas quem já paga uma assinatura mensal (Claude Pro/Max,
   ChatGPT Plus/Pro, Gemini, etc.) quer usar exatamente essa sessão autenticada pelo CLI oficial —
   sem reimplementar OAuth, sem duplicar custo, sem depender de uma chave de API separada.

O Orquestrador IA nasceu para resolver esses três problemas ao mesmo tempo, num aplicativo desktop
local que nunca fala diretamente com um provedor de IA — só os processos-filho dos CLIs falam.

## O que é o Orquestrador IA

Um aplicativo desktop (Tauri + Rust + React) que representa cada agente de IA como um nó num canvas
espacial infinito — pense num quadro estilo **Miro** onde cada cartão é um terminal PTY real rodando
o CLI oficial de um provedor, e as conexões entre cartões definem **ordem de execução, condições e
laços**, na mesma lógica visual de automação de um **n8n**, mas para agentes de codificação em vez
de integrações de API.

Cada nó de agente é um terminal interativo de verdade (via `portable-pty`), não uma reimplementação
de chat. A autenticação, o modelo e o plano usados são inteiramente delegados ao CLI oficial daquele
provedor — o Orquestrador nunca intercepta OAuth nem guarda credenciais de modelo.

## Principais características

### Canvas e organização espacial

- Canvas infinito com pan/zoom amplo (0,1%–1600%), sem limite de coordenadas — o mesmo modelo
  espacial do Miro aplicado a um espaço de trabalho de agentes.
- Nós redimensionáveis, minimizáveis e reposicionáveis livremente; posição, tamanho e viewport são
  persistidos e restaurados exatamente ao reabrir.
- Múltiplos fluxos (workspaces) independentes, cada um com seu próprio grafo e suas próprias sessões
  de terminal, sem encerrar processos ao trocar de fluxo.
- Componentes de apoio — Pasta, Identidade, Prompt, Regra, Artefato, Contexto, Supervisor, Gate,
  Condição, Unificador, Comando — conectáveis a agentes por arestas tipadas.

### Múltiplos agentes, múltiplos provedores, no terminal real

- Presets prontos para os CLIs oficiais: **Claude Code, Codex, Gemini CLI, Aider, Grok Build (grok),
  Kimi Code (kimi), OpenCode** (com backends GLM/Z.AI e DeepSeek) e shell genérico.
- Cada nó tem sua própria sessão PTY isolada — sem singleton por provedor: várias instâncias do
  mesmo CLI, ou combinações de CLIs diferentes, rodam simultaneamente.
- Autenticação é sempre a do CLI oficial (OAuth interativo ou API key configurada pelo próprio
  usuário), o que inclui **planos mensais/assinaturas**, não só cobrança por API — o app nunca
  implementa login de provedor nem intercepta o token de sessão.
- Um daemon PTY local mantém os processos de agente vivos independentemente da janela da UI:
  fechar ou reiniciar o app não mata os agentes em execução.

### Orquestração, não apenas execução paralela

- Arestas definem ordem de execução explícita (numerada), condições de disparo (manual, por tempo,
  por hierarquia ou por término de outro agente) e laços com orçamento.
- Um nó Supervisor pode revisar a saída de um passo com um pacote de evidências truncado (diff,
  cauda do transcript, resultado de comandos de verificação) e decidir aprovar, pedir correção ou
  escalar para um humano — com orçamento de correções por etapa e global, para nunca girar em loop
  infinito.
- Toda transição de estado é auditável: log de eventos append-only em SQLite, com snapshots de
  código via um repositório Git "sombra" isolado do repositório real do usuário.

### Terminal e IDE integrados

- Terminal com múltiplas abas, split lado a lado, fonte ajustável e reconexão ao estado anterior.
- Editor de código embutido (Monaco) com árvore de arquivos redimensionável e minimizável, criação/
  renomeação/exclusão/cópia de arquivos e pastas, quebra de linha configurável e fonte ajustável.
- Modo "VS Code completo" opcional via `code-server`, embutido dentro da própria janela do app (não
  como uma janela separada nem um `<iframe>`) para quem precisa de extensões reais e um host de
  linguagem completo — ver [Modelo de segurança](#modelo-de-segurança) para como esse modo é
  isolado.

### Histórico e auditoria

- Timeline global e por agente de tudo que já rodou, com filtro por fluxo, agente, status e data.
- Diff lado a lado por passo, evidências congeladas exatamente como o supervisor as viu, e reversão
  segura do workspace para qualquer snapshot anterior (sempre com um snapshot de segurança
  automático antes de reverter).

## Provedores de IA suportados

| Preset | CLI | Observação |
|---|---|---|
| Claude Code | `claude` | OAuth/assinatura própria do CLI |
| Codex | `codex` | OAuth/assinatura própria do CLI |
| Gemini CLI | `gemini` | OAuth/assinatura própria do CLI |
| Aider | `aider` | Executa o binário real `aider` |
| Grok Build | `grok` | — |
| Kimi Code | `kimi` | — |
| OpenCode | `opencode` | Backend de modelo configurável |
| GLM (Z.AI) | `opencode` | Via backend OpenCode — não existe um "GLM CLI" oficial único |
| DeepSeek | `opencode` | Via backend OpenCode |
| Shell | — | Terminal genérico, sem agente associado |

O adaptador de CLI (binário, argumentos, estratégia de detecção de término) é um conceito separado
do backend de modelo usado dentro daquele CLI — por isso GLM e DeepSeek aparecem como backends do
OpenCode em vez de presets próprios.

## Arquitetura

```text
React / React Flow / xterm.js / Monaco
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
       +-> vcs -> snapshots/diffs -> repositório-sombra       |
       +-> security -> redaction/keychain/proxy/sandbox -------+
```

- A UI **nunca** fala diretamente com um modelo ou serviço remoto: ela edita grafos e apresenta
  eventos produzidos pelo core. Só processos-filho de agentes CLI recebem configuração de proxy e
  acessam rede.
- Um daemon PTY headless (`orquestrador-ia --pty-daemon`) é o dono real de cada processo de agente,
  para que fechar ou reiniciar a UI não mate sessões em andamento.
- Um repositório Git "sombra", com `GIT_DIR` próprio, tira snapshots antes/depois de cada passo sem
  jamais tocar `HEAD`, índice, stash ou branches do repositório real do usuário.
- O log de eventos é append-only (imposto por trigger no próprio SQLite) e é a fonte de verdade da
  execução; o estado corrente é uma projeção reproduzível desse log.

Documentação técnica completa: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md),
[`docs/DECISIONS.md`](docs/DECISIONS.md) (registro de decisões arquiteturais, formato ADR),
[`docs/REQUIREMENTS.md`](docs/REQUIREMENTS.md) (rastreamento de requisitos) e
[`docs/PTY_DAEMON.md`](docs/PTY_DAEMON.md).

## Modelo de segurança

Nenhuma camada abaixo substitui isolamento real de sistema operacional. Onde uma garantia depende
disso e ainda não existe, isso está documentado explicitamente — não escondido atrás de linguagem
vaga. O documento completo, incluindo o que cada camada **não** garante, está em
[`docs/SECURITY.md`](docs/SECURITY.md).

| Camada | O que garante |
|---|---|
| CSP restritiva na webview | Sem `fetch`/rede direta da UI; toda chamada de rede real é feita pelo CLI do agente dentro do PTY. |
| Proxy de domínio por nó | Allowlist de domínios por terminal; fora dela, `403` em HTTP e o túnel `CONNECT` nunca abre para HTTPS. |
| Segredos no keychain do SO | Valor de segredo nunca é persistido no JSON do fluxo nem exposto de volta ao frontend — só injetado no ambiente do processo-filho. |
| Redação de segredos no transcript | Padrões conhecidos (`Authorization: Bearer`, `sk-ant-`, `AIza`, etc.) são removidos antes de qualquer persistência em disco. |
| Sandbox de processo (Seatbelt, macOS) | Agente roda com leitura/escrita restritas à pasta vinculada, aplicado pelo kernel antes da E/S — não é detecção posterior. Opt-in por pasta. |
| Repositório-sombra isolado | Snapshots de código nunca tocam o `.git` real do usuário — `GIT_DIR`/`GIT_WORK_TREE` explícitos, nunca herdados do ambiente. |

Limitações conhecidas e assumidas abertamente: o sandbox de processo real hoje só cobre macOS; em
Linux e Windows a única camada é detecção + encerramento pelo watcher de filesystem, estruturalmente
mais fraca que prevenção pelo kernel. Um binário de agente que ignore `HTTP_PROXY` ou resolva sockets
diretamente não é impedido de sair pela rede fora do proxy — isolamento de rede forte exigiria
firewall/namespace de SO, fora do escopo atual.

## Stack tecnológica

**Frontend** — React 18, TypeScript, Vite, [React Flow](https://reactflow.dev/) (`@xyflow/react`)
para o canvas, [xterm.js](https://xtermjs.org/) para os terminais, [Monaco
Editor](https://microsoft.github.io/monaco-editor/) para a IDE embutida, Zustand para estado, Tailwind
CSS, `@lobehub/icons` para os ícones de provedor.

**Backend** — Rust, [Tauri v2](https://tauri.app/) (com a feature `unstable` para webviews-filho),
SQLite via `sqlx` (WAL, migrações versionadas), `tokio`, `portable-pty` para os terminais, `notify`
para o watcher de filesystem, `reqwest` para integração com a API do GitHub, `keyring` para o
keychain nativo de cada SO.

## Instalação e uso

### Pré-requisitos

- [Node.js](https://nodejs.org/) 20 ou superior
- [Rust](https://www.rust-lang.org/tools/install) 1.85 ou superior (edition 2024)
- Dependências nativas do Tauri v2 para a sua plataforma — veja o [guia oficial de
  pré-requisitos](https://v2.tauri.app/start/prerequisites/)
- macOS é a plataforma com validação mais completa até aqui (sandbox de processo real via
  Seatbelt); Linux e Windows funcionam, com a ressalva de segurança descrita acima

### Rodando em desenvolvimento

```bash
npm install
npm run desktop:dev
```

### Build de produção

```bash
npm run desktop:build
```

### Outros comandos úteis

```bash
npm run dev            # só o frontend, no navegador (sem as capacidades nativas do Tauri)
npm run build           # type-check (tsc -b) + build de produção do frontend
cd src-tauri && cargo test --lib   # suíte de testes do backend
```

O projeto ainda não tem um test runner configurado para o frontend; a verificação de tipos
(`tsc -b`) e o build (`vite build`) são a checagem automatizada do lado do cliente, complementadas
por testes manuais documentados em `docs/REQUIREMENTS.md` e `docs/DECISIONS.md`.

## Estrutura do repositório

```text
src/                  Frontend React — canvas, terminal, IDE, inspector, histórico
src-tauri/            Backend Rust — orchestrator, daemon PTY, vcs (git-sombra), security,
                       sandbox, proxy, supervisor, verification, store (SQLite)
docs/                 Arquitetura, modelo de segurança, decisões (ADR), requisitos rastreados
spikes/                Provas de conceito descartáveis que validaram as apostas técnicas do MVP
```

## Estado do projeto

Projeto pessoal em desenvolvimento ativo, mantido por um único desenvolvedor. A tabela completa de
requisitos e seus estados (**Entregue** / **Parcial** / **Planejado**) está em
[`docs/REQUIREMENTS.md`](docs/REQUIREMENTS.md); o histórico de decisões e o raciocínio por trás de
cada uma está em [`docs/DECISIONS.md`](docs/DECISIONS.md). O plano de desenvolvimento original, com
os spikes de risco que validaram as três apostas técnicas centrais do projeto (PTY real com injeção
de prompt, detecção confiável de término, snapshot sem contaminar o repositório do usuário), está em
[`docs/PLANO.md`](docs/PLANO.md).

## Créditos e inspirações

Este projeto se apoia em bibliotecas open-source de terceiros como dependências de runtime, listadas
em [`docs/THIRD_PARTY_ASSETS.md`](docs/THIRD_PARTY_ASSETS.md) — destaque para
[`@lobehub/icons`](https://github.com/lobehub/lobe-icons) (MIT), fonte dos ícones de provedor
exibidos nos nós de agente.

Além disso, o projeto foi moldado por referências conceituais e de implementação que vale creditar
explicitamente:

- **[Miro](https://miro.com/)** — inspiração direta para o modelo espacial do canvas: zoom amplo,
  posicionamento livre sem limite de coordenadas, e a ideia de um espaço de trabalho visual em vez
  de uma lista.
- **[n8n](https://n8n.io/)** — inspiração para a mecânica de nós conectados por arestas com ordem de
  execução, condições e laços, aplicada aqui a agentes de codificação em vez de integrações de API.
- **[code-server](https://github.com/coder/code-server)** (MIT) — estudado como referência de
  arquitetura para o modo "VS Code completo": como expor um host de extensão real via processo
  próprio em loopback. O código-fonte do code-server não é vendorizado nem é dependência de runtime
  deste repositório; quando o modo é usado, o app inicia um processo `code-server` instalado
  separadamente pelo usuário.
- **[Visual Studio Code](https://github.com/microsoft/vscode)** (MIT) — referência de arquitetura
  para o funcionamento de um host de extensão completo.
- **[ai-jail](https://github.com/akitaonrails/ai-jail)** (GPLv3) — referência de leitura para o
  desenho do perfil de sandbox `sandbox-exec`/Seatbelt no macOS. Nenhum código foi copiado; o módulo
  de sandbox deste projeto (`src-tauri/src/sandbox`) é implementação própria, independente, licenciada
  sob os termos deste repositório.
- **[LangGraph](https://github.com/langchain-ai/langgraph)** — referência conceitual para o desenho
  da máquina de estados de execução (separar definição de grafo de instância executável, identificar
  uma execução por `run_id`, persistir checkpoints antes de interrupções). Não é dependência de
  runtime: o core de orquestração é Rust puro, por decisão arquitetural explícita (ver ADR-001 em
  `docs/DECISIONS.md`) — um runtime Python adicional entraria em conflito com a exigência de que só
  CLIs de agente falem com modelos.

## Contribuindo

Issues e pull requests são bem-vindos. Antes de propor uma mudança arquitetural, vale ler
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) e [`docs/DECISIONS.md`](docs/DECISIONS.md) para
entender as decisões já tomadas e por quê — decisões novas que alterem contrato ou arquitetura
devem, na mesma linha, virar uma nova entrada de ADR.

Antes de abrir um PR:

```bash
cd src-tauri && cargo test --lib
npx tsc -b && npx vite build
```

## Licença

Distribuído sob a licença MIT — veja [`LICENSE`](LICENSE). Bibliotecas de terceiros usadas como
dependência de runtime mantêm suas próprias licenças, listadas em
[`docs/THIRD_PARTY_ASSETS.md`](docs/THIRD_PARTY_ASSETS.md).
