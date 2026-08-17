//! Integração com a API REST do GitHub (10.x) — criar repositório, criar
//! PR, listar repositórios. Autenticação via Personal Access Token, único
//! por instalação (não por nó, diferente de `secrets` 7.2): reaproveita o
//! mesmo mecanismo de keychain com um identificador fixo no lugar de um
//! `node_id` real, já que `secrets::{set,delete,resolve}_secret` só fazem
//! `format!("{node_id}::{key}")` — nenhuma mudança naquele módulo foi
//! necessária.

use serde::{Deserialize, Serialize};

const APP_SCOPE: &str = "__app__";
const TOKEN_KEY: &str = "github_pat";
const API_BASE: &str = "https://api.github.com";
const USER_AGENT: &str = "orquestrador-ia";

pub fn set_token(value: &str) -> Result<(), String> {
    crate::secrets::set_secret(APP_SCOPE, TOKEN_KEY, value).map_err(|error| error.to_string())
}

pub fn delete_token() -> Result<(), String> {
    crate::secrets::delete_secret(APP_SCOPE, TOKEN_KEY).map_err(|error| error.to_string())
}

pub fn token_configured() -> bool {
    resolve_token().is_some()
}

/// Único ponto de leitura do valor real — usado por `commands::git_push`
/// (injeção por chamada, nunca persistido) e pelas chamadas de API abaixo.
/// Nunca exposto como comando Tauri, mesmo contrato de
/// `secrets::resolve_secret`.
pub(crate) fn resolve_token() -> Option<String> {
    crate::secrets::resolve_secret(APP_SCOPE, TOKEN_KEY)
        .ok()
        .flatten()
}

// `rename_all` diferente por direção: desserializa a resposta do GitHub
// (snake_case, formato deles) mas serializa em camelCase pro frontend
// (convenção JS já usada em todo o resto da fronteira Tauri). Sem isso, o
// deserialize falha silenciosamente contra o formato real da API — pego por
// teste (`parses_a_repo_response_...`/`parses_a_pull_request_response`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub struct RepoInfo {
    pub name: String,
    pub full_name: String,
    pub html_url: String,
    pub clone_url: String,
    pub private: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub struct PrInfo {
    pub number: u64,
    pub html_url: String,
    pub title: String,
}

#[derive(Debug, Deserialize)]
struct ErrorBody {
    message: String,
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

async fn request_json<T: serde::de::DeserializeOwned>(
    request: reqwest::RequestBuilder,
) -> Result<T, String> {
    let response = request
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|error| format!("falha ao conectar à API do GitHub: {error}"))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|error| format!("falha ao ler resposta do GitHub: {error}"))?;
    if !status.is_success() {
        let message = serde_json::from_str::<ErrorBody>(&body)
            .map(|error| error.message)
            .unwrap_or_else(|_| body.clone());
        return Err(format!("GitHub respondeu {status}: {message}"));
    }
    serde_json::from_str(&body).map_err(|error| format!("resposta inesperada do GitHub: {error}"))
}

pub async fn create_repo(
    token: &str,
    name: &str,
    private: bool,
    description: Option<&str>,
) -> Result<RepoInfo, String> {
    let body = serde_json::json!({
        "name": name,
        "private": private,
        "description": description,
    });
    let request = client()
        .post(format!("{API_BASE}/user/repos"))
        .bearer_auth(token)
        .json(&body);
    request_json(request).await
}

pub async fn create_pull_request(
    token: &str,
    owner: &str,
    repo: &str,
    base: &str,
    head: &str,
    title: &str,
    body: Option<&str>,
) -> Result<PrInfo, String> {
    let payload = serde_json::json!({
        "title": title,
        "base": base,
        "head": head,
        "body": body,
    });
    let request = client()
        .post(format!("{API_BASE}/repos/{owner}/{repo}/pulls"))
        .bearer_auth(token)
        .json(&payload);
    request_json(request).await
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub struct RepoSummary {
    pub name: String,
    pub full_name: String,
    pub html_url: String,
    pub private: bool,
}

pub async fn list_repos(token: &str) -> Result<Vec<RepoSummary>, String> {
    let request = client()
        .get(format!("{API_BASE}/user/repos?per_page=100&sort=updated"))
        .bearer_auth(token);
    request_json(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_repo_response_with_only_the_fields_we_use() {
        let raw = serde_json::json!({
            "name": "orquestradorIA",
            "full_name": "user/orquestradorIA",
            "html_url": "https://github.com/user/orquestradorIA",
            "clone_url": "https://github.com/user/orquestradorIA.git",
            "private": true,
            "id": 12345,
            "owner": { "login": "user" }
        });
        let repo: RepoInfo = serde_json::from_value(raw).unwrap();
        assert_eq!(repo.name, "orquestradorIA");
        assert!(repo.private);
    }

    #[test]
    fn parses_a_pull_request_response() {
        let raw = serde_json::json!({
            "number": 7,
            "html_url": "https://github.com/user/repo/pull/7",
            "title": "Minha PR",
            "id": 999
        });
        let pr: PrInfo = serde_json::from_value(raw).unwrap();
        assert_eq!(pr.number, 7);
        assert_eq!(pr.title, "Minha PR");
    }

    #[test]
    fn extracts_the_message_from_a_github_error_body() {
        let raw = r#"{"message": "Bad credentials", "documentation_url": "https://docs.github.com"}"#;
        let error: ErrorBody = serde_json::from_str(raw).unwrap();
        assert_eq!(error.message, "Bad credentials");
    }

    #[test]
    fn token_round_trips_through_the_same_keychain_used_by_node_secrets() {
        // Sem backend de keychain real em CI (exigiria desbloqueio
        // interativo) — só confirma que `set_token`/`delete_token` chegam
        // até `secrets::set_secret`/`delete_secret` sem panicar antes disso
        // (mesma ressalva de `secrets::tests`).
        let _ = set_token("fake-token-for-contract-check");
        let _ = delete_token();
    }
}
