//! Jail real (macOS) pra nós do tipo "pasta" com jail habilitado: gera um
//! perfil Seatbelt (`sandbox-exec`) que nega tudo por padrão e libera leitura
//! só do necessário pro binário do agente rodar, e escrita só da pasta
//! vinculada + um tmpdir de sessão.
//!
//! Perfil e lista de exceções validados empiricamente (nesta sessão de
//! desenvolvimento) via `sandbox-exec -f profile.sb -- <cmd>` seguido de
//! `log show --predicate 'eventMessage contains "Sandbox"'`, confirmando
//! `deny(1) file-write-data`/`file-read-data` de verdade (nível kernel) pra
//! qualquer caminho fora da pasta jailada. Implementação própria — não
//! deriva do `ai-jail` (GPL-3.0, github.com/akitaonrails/ai-jail, que o
//! usuário trouxe como referência pro projeto) porque (a) evita qualquer
//! obrigação de licença sobre este módulo e (b) o `ai-jail` tem seu próprio
//! loop de proxy de PTY que colidiria com `daemon/sessions.rs`, que já
//! gerencia o PTY sozinho.
//!
//! Limitação conhecida e documentada (não escondida): CLIs baseadas em Node
//! (ex.: `codex`, que é um script `#!/usr/bin/env node`) travaram (SIGABRT)
//! sob este perfil mesmo depois de liberar todo mach-lookup/IPC que
//! `log show` apontou como negado, dentro do tempo investigado nesta sessão.
//! Por isso o jail é opt-in por pasta, nunca padrão — ver `docs/SECURITY.md`.

use std::path::{Path, PathBuf};

pub struct JailProfile {
    pub profile: String,
    pub program_path: PathBuf,
}

pub fn is_supported() -> bool {
    cfg!(target_os = "macos")
}

/// Diretório de trabalho isolado por sessão (permissão 0700), liberado pra
/// escrita no perfil — alguns CLIs gravam estado temporário fora da pasta de
/// projeto (ex.: lockfiles, sockets) e travariam sem isso.
#[cfg(target_os = "macos")]
fn session_tmpdir(terminal_id: &str) -> Result<PathBuf, String> {
    let base = std::env::temp_dir().join("orq-jail").join(terminal_id);
    std::fs::create_dir_all(&base).map_err(|error| format!("falha ao criar tmpdir do jail: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
    }
    Ok(base)
}

/// Resolve o caminho absoluto do binário antes de montar o perfil — assim o
/// `sandbox-exec` executa por caminho absoluto e a sandbox não precisa
/// liberar busca de PATH inteira (cada diretório do PATH viraria uma
/// exceção de leitura).
#[cfg(target_os = "macos")]
fn resolve_program_path(program: &str) -> Result<PathBuf, String> {
    let candidate = PathBuf::from(program);
    if candidate.is_absolute() {
        return Ok(candidate.canonicalize().unwrap_or(candidate));
    }
    let path_var = std::env::var("PATH").map_err(|_| "PATH não definido".to_owned())?;
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(program);
        if full.is_file() {
            return Ok(full.canonicalize().unwrap_or(full));
        }
    }
    Err(format!("binário \"{program}\" não encontrado no PATH"))
}

#[cfg(target_os = "macos")]
fn sbpl_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
pub fn build_profile(jailed_path: &Path, program: &str, terminal_id: &str) -> Result<JailProfile, String> {
    let jailed_path = jailed_path
        .canonicalize()
        .map_err(|error| format!("pasta do jail inválida: {error}"))?;
    let program_path = resolve_program_path(program)?;
    let install_dir = program_path.parent().unwrap_or_else(|| Path::new("/")).to_path_buf();
    let tmpdir = session_tmpdir(terminal_id)?;
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_owned());

    let jailed = sbpl_escape(&jailed_path.to_string_lossy());
    let install = sbpl_escape(&install_dir.to_string_lossy());
    let tmp = sbpl_escape(&tmpdir.to_string_lossy());
    let home_esc = sbpl_escape(&home);

    let profile = format!(
        r#"(version 1)
(deny default)
(allow process-exec)
(allow process-fork)
(allow process-info* (target same-sandbox))
; `process-info*` sozinho NÃO cobre sinais entre processos do mesmo
; sandbox — ferramentas com um supervisor pai/filho (code-server, 10.x: um
; processo "pai" leve reinicia o servidor "filho" de verdade) precisam
; disso pra se coordenar; sem isto o filho morre em silêncio poucos
; segundos depois de subir, sem nenhuma negação óbvia no log do app nem em
; `log show --predicate 'eventMessage contains "Sandbox"'` — só reproduzido
; e isolado rodando a mesma sandbox sem essa regra vs. com ela.
(allow signal (target same-sandbox))
(allow sysctl-read)
(allow mach-lookup (global-name "com.apple.cfprefsd.daemon"))
(allow mach-lookup (global-name "com.apple.system.logger"))
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))
(allow mach-lookup (global-name "com.apple.system.notification_center"))
; Resolução de DNS passa por mDNSResponder via mach-lookup mesmo com
; network-outbound liberado abaixo — sem isto, qualquer CLI que não honre
; HTTP_PROXY (bypassando o proxy de domínio, que resolve DNS FORA da
; sandbox) falha de forma intermitente ao conectar por hostname (funciona
; se o SO já tinha a resposta em cache por outro caminho, falha numa
; consulta nova) — a causa mais provável dos "stream disconnected"/"error
; sending request" recorrentes relatados em agentes jailados.
(allow mach-lookup (global-name "com.apple.mDNSResponder"))
(allow mach-lookup (global-name "com.apple.mDNSResponder.pcpservice"))
(allow pseudo-tty)
(allow file-read* file-write* (literal "/dev/ptmx"))
(allow file-read* file-write* (regex #"^/dev/ttys[0-9]+"))
(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/random") (literal "/dev/urandom"))
(allow network-outbound network-inbound network-bind system-socket)
; `(literal "/opt")` (não só `/opt/homebrew`, um subpath dele): resolver o
; caminho real de um binário instalado via Homebrew no Apple Silicon anda
; por `/opt` como componente intermediário do caminho (ex.: `Node.
; realpathSync` faz `lstat` em cada componente, um por um, subindo de "/"
; até o arquivo) — sem o `literal` aqui, só o `subpath` de `/opt/homebrew`,
; esse `lstat` em "/opt" isolado nega com EPERM antes de sequer chegar em
; homebrew. Achado testando `code-server` (instalado via Homebrew) sob esta
; sandbox.
(allow file-read* (literal "/") (literal "/opt") (subpath "{jailed}") (subpath "/System") (subpath "/usr") (subpath "/bin") (subpath "/sbin") (subpath "/private/etc") (subpath "/Library") (subpath "/dev") (subpath "/opt/homebrew") (subpath "/usr/local") (subpath "/Applications/Xcode.app") (subpath "/Library/Developer") (literal "/private/var/db/xcode_select_link") (subpath "/private/var/select") (literal "{home_esc}/.CFUserTextEncoding") (subpath "{install}") (subpath "{tmp}"))
(deny file-read* (subpath "{home_esc}/.ssh") (subpath "{home_esc}/Library/Mail") (subpath "{home_esc}/Library/Messages") (subpath "{home_esc}/Library/Safari") (subpath "{home_esc}/Library/Cookies"))
; Aplicativos da família VS Code (code-server incluso) sempre tentam criar
; `~/Library/Application Support/Microsoft/DeveloperTools` (telemetria/
; experimentação), um caminho fixo que nenhuma flag de CLI redireciona —
; diferente de conteúdo de projeto, é estado do PRÓPRIO code-server, não do
; que está sendo editado, então liberar é uma exceção estreita e
; justificada, no mesmo espírito de liberar toolchain do sistema acima.
(allow file-read* file-write* (subpath "{home_esc}/Library/Application Support/Microsoft"))
(allow file-write* (subpath "{jailed}") (subpath "{tmp}"))
"#
    );

    Ok(JailProfile { profile, program_path })
}

#[cfg(not(target_os = "macos"))]
pub fn build_profile(_jailed_path: &Path, _program: &str, _terminal_id: &str) -> Result<JailProfile, String> {
    Err("jail real via sandbox-exec só está disponível no macOS; use o watcher de write-scope (detectar + reverter + encerrar) nesta plataforma".to_owned())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn escapes_quotes_and_backslashes() {
        assert_eq!(sbpl_escape(r#"a"b\c"#), r#"a\"b\\c"#);
    }

    #[test]
    fn resolves_absolute_program_unchanged() {
        let resolved = resolve_program_path("/bin/sh").expect("resolve");
        assert!(resolved.ends_with("sh"));
    }

    #[test]
    fn resolves_program_from_path() {
        let resolved = resolve_program_path("ls").expect("ls should be on PATH in test env");
        assert!(resolved.is_absolute());
    }

    #[test]
    fn rejects_unknown_program() {
        assert!(resolve_program_path("orq-definitely-not-a-real-binary-xyz").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn builds_profile_referencing_jailed_path_and_tmpdir() {
        let dir = std::env::temp_dir().join("orq-jail-test-profile");
        std::fs::create_dir_all(&dir).unwrap();
        let jail = build_profile(&dir, "/bin/sh", "test-terminal").expect("profile");
        assert!(jail.profile.contains("(deny default)"));
        assert!(jail.profile.contains(&dir.canonicalize().unwrap().to_string_lossy().to_string()));
        assert_eq!(jail.program_path, PathBuf::from("/bin/sh"));
    }
}
