//! Processo code-server (10.x, Fase B) — servidor VS Code real, com host de
//! extensão de verdade (Open VSX, não a Microsoft Marketplace — é o que o
//! code-server usa por padrão). Sempre loopback, sempre com senha real
//! (nunca `--auth none`, nunca em argumento de processo — só `PASSWORD` no
//! `env` do filho, mesma disciplina que o próprio code-server já segue),
//! opcionalmente dentro do mesmo jail Seatbelt dos agentes
//! (`sandbox::build_profile`) restrito à pasta aberta.
//!
//! Validado empiricamente nesta sessão, não só na teoria: rodando o
//! binário instalado via Homebrew sob a sandbox real e inspecionando os
//! erros/o comportamento de verdade (mesma disciplina usada pra validar o
//! jail original). Precisou de três ajustes além do perfil base de agente:
//! `(allow signal (target same-sandbox))` (o code-server tem um processo
//! "pai" supervisor que reinicia o "filho" real — sem sinalização entre
//! eles, o filho morre em silêncio poucos segundos depois de subir, sem
//! negação óbvia nem no log do app nem em `log show`), `XDG_DATA_HOME` e
//! `--config` redirecionados pra fora de `~/.local/share`/`~/.config`
//! (caminhos fixos, nenhuma flag os move sozinhos), e liberar
//! `~/Library/Application Support/Microsoft` (estado próprio do
//! code-server — telemetria/experimentação —, não conteúdo de projeto).

use std::{
    collections::HashMap,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Mutex,
};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeServerSession {
    pub port: u16,
    /// Senha de sessão gerada na hora — nunca persistida em disco, nunca
    /// logada. O frontend usa ela só pra preencher/submeter o formulário
    /// de login real do code-server via script de inicialização da janela
    /// (`WebviewWindow`), nunca via cabeçalho/cookie manipulado à mão.
    pub password: String,
    pub jailed: bool,
}

struct Handle {
    child: Child,
    session: CodeServerSession,
}

#[derive(Default)]
pub struct CodeServerService {
    sessions: Mutex<HashMap<String, Handle>>,
}

pub fn is_installed() -> bool {
    resolve_on_path("code-server").is_some()
}

fn resolve_on_path(program: &str) -> Option<PathBuf> {
    let path_var = std::env::var("PATH").ok()?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    listener
        .local_addr()
        .map(|addr| addr.port())
        .map_err(|error| error.to_string())
}

fn random_password() -> String {
    // v4 é gerado com um CSPRNG (via `getrandom`, transitivo) — não é só um
    // identificador único, serve como segredo de verdade aqui.
    uuid::Uuid::new_v4().simple().to_string()
}

/// Mesma convenção de caminho que `sandbox::build_profile` usa
/// internamente pro tmpdir de sessão (`session_tmpdir`, privado naquele
/// módulo) — usar o MESMO `session_id` nos dois lugares faz os caminhos
/// coincidirem sozinhos, sem precisar expor/acoplar os dois módulos.
fn session_dir(session_id: &str) -> PathBuf {
    std::env::temp_dir().join("orq-jail").join(session_id)
}

impl CodeServerService {
    pub fn start(
        &self,
        session_id: String,
        root: &Path,
        jailed: bool,
    ) -> Result<CodeServerSession, String> {
        self.stop(&session_id);
        let program = resolve_on_path("code-server")
            .ok_or_else(|| "code-server não encontrado no PATH".to_owned())?;
        let port = free_loopback_port()?;
        let password = random_password();

        let base_dir = session_dir(&session_id);
        let xdg_data_dir = base_dir.join("xdg-data");
        let user_data_dir = base_dir.join("user-data");
        let extensions_dir = base_dir.join("extensions");
        for dir in [&base_dir, &xdg_data_dir, &user_data_dir, &extensions_dir] {
            std::fs::create_dir_all(dir)
                .map_err(|error| format!("falha ao criar {}: {error}", dir.display()))?;
        }
        let config_path = base_dir.join("config.yaml");

        let mut args = vec![
            "--auth".to_owned(),
            "password".to_owned(),
            "--bind-addr".to_owned(),
            format!("127.0.0.1:{port}"),
            "--config".to_owned(),
            config_path.to_string_lossy().into_owned(),
            "--user-data-dir".to_owned(),
            user_data_dir.to_string_lossy().into_owned(),
            "--extensions-dir".to_owned(),
            extensions_dir.to_string_lossy().into_owned(),
            "--disable-telemetry".to_owned(),
            "--disable-update-check".to_owned(),
        ];
        args.push(root.to_string_lossy().into_owned());

        // Pedido de jail em plataforma sem suporte (fora do macOS) não é
        // erro — só cai pra rodar sem jail, `jailed` no retorno reflete o
        // que aconteceu de verdade (o frontend mostra isso, não finge que
        // pediu e conseguiu). Já um pedido de jail numa plataforma QUE
        // suporta, mas que falha por outro motivo (perfil inválido etc.),
        // continua sendo erro de verdade — não baixa a guarda em silêncio.
        let jailed = jailed && crate::sandbox::is_supported();
        let (final_program, final_args) = if jailed {
            let jail = crate::sandbox::build_profile(root, &program.to_string_lossy(), &session_id)?;
            let mut wrapped = vec![
                "-p".to_owned(),
                jail.profile,
                "--".to_owned(),
                jail.program_path.to_string_lossy().into_owned(),
            ];
            wrapped.extend(args);
            ("/usr/bin/sandbox-exec".to_owned(), wrapped)
        } else {
            (program.to_string_lossy().into_owned(), args)
        };

        let mut command = Command::new(&final_program);
        command
            .args(&final_args)
            .env("PASSWORD", &password)
            .env("XDG_DATA_HOME", &xdg_data_dir)
            .env("TMPDIR", &base_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = command
            .spawn()
            .map_err(|error| format!("falha ao iniciar code-server: {error}"))?;

        let session = CodeServerSession { port, password, jailed };
        self.sessions
            .lock()
            .map_err(|_| "lock envenenado".to_owned())?
            .insert(session_id, Handle { child, session: session.clone() });
        Ok(session)
    }

    /// Sessão já rodando, sem reiniciar nada — usado quando a janela da
    /// sessão já está aberta e só precisa ser focada de novo.
    pub fn info(&self, session_id: &str) -> Option<CodeServerSession> {
        self.sessions.lock().ok()?.get(session_id).map(|handle| handle.session.clone())
    }

    pub fn stop(&self, session_id: &str) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(mut handle) = sessions.remove(session_id)
        {
            let _ = handle.child.kill();
            let _ = handle.child.wait();
        }
    }
}

/// Registro dos webviews-filho (Tauri 2, feature `unstable`,
/// `Window::add_child`) usados pra embutir o code-server DENTRO da janela
/// principal, ancorado visualmente na área do nó de IDE no canvas — não uma
/// `<iframe>` (cujo cookie de sessão `SameSite=Lax` do code-server,
/// confirmado por teste direto contra o processo real via `curl`, não
/// sobrevive a uma navegação iframe-interna cross-site: o topo é
/// `tauri://localhost`/`http://127.0.0.1:1420`, o code-server é
/// `http://127.0.0.1:<outra porta>` — sites diferentes) nem uma janela do SO
/// separada (o design original desta função — revertido a pedido do usuário,
/// que quer o VS Code completo dentro do espaço do canvas, não numa janela
/// flutuante à parte). Um webview-filho tem seu PRÓPRIO contexto de
/// navegação de nível superior, como uma aba de verdade — o cookie funciona
/// exatamente como funcionaria abrindo a URL direto no navegador, sem
/// nenhum dos dois problemas acima.
#[derive(Default)]
pub struct CodeServerEmbedRegistry {
    webviews: Mutex<HashMap<String, tauri::Webview<tauri::Wry>>>,
}

impl CodeServerEmbedRegistry {
    pub fn insert(&self, session_id: String, webview: tauri::Webview<tauri::Wry>) {
        if let Ok(mut webviews) = self.webviews.lock() {
            webviews.insert(session_id, webview);
        }
    }

    pub fn get(&self, session_id: &str) -> Option<tauri::Webview<tauri::Wry>> {
        self.webviews.lock().ok()?.get(session_id).cloned()
    }

    pub fn remove(&self, session_id: &str) -> Option<tauri::Webview<tauri::Wry>> {
        self.webviews.lock().ok()?.remove(session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_on_path_finds_a_real_binary() {
        assert!(resolve_on_path("ls").is_some());
    }

    #[test]
    fn resolve_on_path_rejects_an_unknown_binary() {
        assert!(resolve_on_path("orq-definitely-not-a-real-binary-xyz").is_none());
    }

    #[test]
    fn random_password_is_reasonably_long_and_not_constant() {
        let a = random_password();
        let b = random_password();
        assert_ne!(a, b);
        assert!(a.len() >= 32);
    }

    #[test]
    fn session_dir_is_stable_for_the_same_id() {
        assert_eq!(session_dir("abc"), session_dir("abc"));
        assert_ne!(session_dir("abc"), session_dir("def"));
    }

    #[test]
    fn stop_is_idempotent_for_an_unknown_session() {
        let service = CodeServerService::default();
        service.stop("never-started");
    }
}
