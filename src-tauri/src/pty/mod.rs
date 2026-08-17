use std::{collections::HashMap, path::PathBuf};

use serde::{Deserialize, Serialize};

/// Dados aceitos pela fronteira Tauri. A posse e a execução do PTY ficam no daemon.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnPtyRequest {
    pub terminal_id: String,
    pub node_id: String,
    pub flow_id: String,
    #[serde(default = "default_provider_id")]
    pub provider_id: String,
    pub program: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// Allowlist de domínios do nó (7.1). Vazia = sem restrição — ver
    /// `proxy::DomainAllowlist::new`. `spawn_pty` usa isto para abrir um
    /// proxy local dedicado a este terminal antes de nascer o processo, e
    /// injeta `HTTP_PROXY`/`HTTPS_PROXY` em `env` automaticamente.
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    /// Nomes de variáveis de ambiente cujo valor mora no keychain do SO
    /// (7.2) — nunca o valor em si. `spawn_pty` resolve cada uma via
    /// `secrets::resolve_secret(node_id, key)` e injeta em `env` antes de
    /// nascer o processo; uma chave sem segredo salvo é ignorada em
    /// silêncio (nada para injetar, não é erro).
    #[serde(default)]
    pub secret_keys: Vec<String>,
    /// Caminho de uma pasta vinculada com jail habilitado (9.x). Quando
    /// presente (só tem efeito no macOS hoje), `spawn_pty` envolve o
    /// programa com `sandbox-exec` usando um perfil Seatbelt que nega
    /// leitura/escrita fora desta pasta — ver `sandbox::build_profile`.
    #[serde(default)]
    pub jail_root: Option<PathBuf>,
    /// Globs graváveis (já existia por passo orquestrado, ver
    /// `orchestrator::PreparedStep`) — agora também usado pra vigiar
    /// terminais iniciados manualmente fora de um run, ver
    /// `orchestrator::OrchestrationService::start_manual_watcher`.
    #[serde(default)]
    pub writable_globs: Vec<String>,
    pub rows: u16,
    pub cols: u16,
}

fn default_provider_id() -> String {
    "custom".to_owned()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnedPty {
    pub terminal_id: String,
    pub pid: Option<u32>,
    pub transcript_path: String,
}
