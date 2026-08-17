//! Segredos por agente (etapa 7.2): valor mora só no keychain do SO —
//! Keychain no macOS, Credential Manager no Windows, Secret Service no
//! Linux, via a crate `keyring`. O layout do canvas (JSON em `flows.
//! definition_json`) e qualquer coisa exportada nunca carregam o valor, só o
//! NOME da variável de ambiente configurada — a mesma separação que
//! `writable_globs`/`allowed_domains` já seguem para configuração não
//! secreta, aqui aplicada ao próprio segredo.
//!
//! Não existe comando Tauri para *ler* um valor de volta para o frontend:
//! a única leitura acontece dentro de `commands::spawn_pty`, que resolve
//! cada chave configurada e injeta direto no `env` do processo-filho — o
//! valor nunca atravessa a fronteira JS/Rust de volta, só entra (ao
//! configurar) e é consumido internamente (ao nascer o processo).

const SERVICE: &str = "local.orq.desktop";

#[derive(Debug, thiserror::Error)]
pub enum SecretsError {
    #[error("chave de segredo vazia")]
    EmptyKey,
    #[error("erro do keychain do sistema: {0}")]
    Backend(String),
}

fn account(node_id: &str, key: &str) -> String {
    format!("{node_id}::{key}")
}

fn entry(node_id: &str, key: &str) -> Result<keyring::Entry, SecretsError> {
    keyring::Entry::new(SERVICE, &account(node_id, key))
        .map_err(|error| SecretsError::Backend(error.to_string()))
}

/// Grava `value` no keychain do SO para `(node_id, key)`, substituindo
/// qualquer valor anterior. `key` é o nome da variável de ambiente
/// (`OPENAI_API_KEY`, por exemplo) — validado aqui só contra vazio; o
/// keychain aceita qualquer string como valor.
pub fn set_secret(node_id: &str, key: &str, value: &str) -> Result<(), SecretsError> {
    if key.trim().is_empty() {
        return Err(SecretsError::EmptyKey);
    }
    entry(node_id, key)?
        .set_password(value)
        .map_err(|error| SecretsError::Backend(error.to_string()))
}

/// Remove o segredo, se existir. Idempotente: chave ausente não é erro.
pub fn delete_secret(node_id: &str, key: &str) -> Result<(), SecretsError> {
    match entry(node_id, key)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(SecretsError::Backend(error.to_string())),
    }
}

/// Único ponto de leitura do valor real — chamado só por `commands::spawn_pty`
/// ao montar o `env` do processo-filho, nunca exposto como comando Tauri.
pub(crate) fn resolve_secret(node_id: &str, key: &str) -> Result<Option<String>, SecretsError> {
    match entry(node_id, key)?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(SecretsError::Backend(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // O keychain real do SO fica fora do escopo de um teste unitário
    // hermético (exigiria desbloqueio interativo em CI); estes cobrem só o
    // contrato que não depende do backend real responder de verdade —
    // chave vazia rejeitada antes de tocar o keychain, e o mesmo par
    // (node_id, key) sempre resolve para a mesma conta.
    #[test]
    fn rejects_an_empty_key_before_touching_the_keychain() {
        let error = set_secret("node-1", "", "value").unwrap_err();
        assert!(matches!(error, SecretsError::EmptyKey));
    }

    #[test]
    fn the_same_node_and_key_always_map_to_the_same_account() {
        assert_eq!(
            account("node-1", "OPENAI_API_KEY"),
            account("node-1", "OPENAI_API_KEY")
        );
        assert_ne!(
            account("node-1", "OPENAI_API_KEY"),
            account("node-2", "OPENAI_API_KEY")
        );
        assert_ne!(
            account("node-1", "OPENAI_API_KEY"),
            account("node-1", "OTHER_KEY")
        );
    }
}
