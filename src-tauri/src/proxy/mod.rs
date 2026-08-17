//! Proxy HTTP/HTTPS local por terminal (etapa 7.1): cada PTY gerenciado que
//! precisa de rede recebe `HTTP_PROXY`/`HTTPS_PROXY` apontando para uma porta
//! local dedicada, aberta só para aquele `terminal_id`, com uma allowlist de
//! domínios própria do nó. Fora da allowlist, a conexão é recusada (`403`
//! para HTTP; a conexão TLS nunca chega a ser estabelecida para `CONNECT`) e
//! um callback é acionado para o chamador registrar o bloqueio.
//!
//! Deliberadamente não faz MITM/decifra TLS: para `CONNECT` (o caso comum,
//! usado por toda chamada HTTPS), só o `Host` do próprio `CONNECT` é
//! inspecionado antes de abrir o túnel — o conteúdo da conexão nunca é
//! interceptado. Isso mantém o proxy simples e correto sem precisar gerar e
//! confiar num certificado raiz local.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use globset::{Glob, GlobSet, GlobSetBuilder};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainBlockedEvent {
    pub terminal_id: String,
    pub host: String,
}

struct ProxyHandle {
    #[cfg_attr(not(test), allow(dead_code))]
    port: u16,
    stop: std::sync::mpsc::Sender<()>,
}

#[derive(Default)]
pub struct ProxyService {
    handles: Mutex<HashMap<String, ProxyHandle>>,
}

impl ProxyService {
    /// Abre um listener local dedicado para `terminal_id` e devolve a porta
    /// escolhida pelo SO. Chamar de novo para o mesmo `terminal_id` substitui
    /// o listener anterior (mesmo padrão de `WatcherService::watch`).
    pub fn start(
        &self,
        terminal_id: String,
        allowed_domains: Vec<String>,
        on_blocked: Arc<dyn Fn(DomainBlockedEvent) + Send + Sync>,
    ) -> Result<u16, String> {
        self.stop(&terminal_id);
        let allowlist = DomainAllowlist::new(&allowed_domains)?;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(display)?;
        listener.set_nonblocking(true).map_err(display)?;
        let port = listener.local_addr().map_err(display)?.port();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel();
        let worker_terminal_id = terminal_id.clone();
        thread::Builder::new()
            .name(format!("orq-proxy-{terminal_id}"))
            .spawn(move || {
                accept_loop(listener, allowlist, stop_rx, worker_terminal_id, on_blocked)
            })
            .map_err(display)?;
        self.handles.lock().map_err(display)?.insert(
            terminal_id,
            ProxyHandle {
                port,
                stop: stop_tx,
            },
        );
        Ok(port)
    }

    pub fn stop(&self, terminal_id: &str) {
        if let Ok(mut handles) = self.handles.lock()
            && let Some(handle) = handles.remove(terminal_id)
        {
            let _ = handle.stop.send(());
        }
    }

    #[cfg(test)]
    fn port(&self, terminal_id: &str) -> Option<u16> {
        self.handles
            .lock()
            .ok()
            .and_then(|handles| handles.get(terminal_id).map(|handle| handle.port))
    }
}

struct DomainAllowlist {
    matcher: GlobSet,
}

impl DomainAllowlist {
    fn new(patterns: &[String]) -> Result<Self, String> {
        let mut builder = GlobSetBuilder::new();
        // Sem padrões configurados = sem restrição (mesmo padrão "aberto por
        // padrão" de `writable_globs`): a etapa é opt-in, não opt-out, porque
        // todo agente de IA legítimo precisa de rede para falar com seu
        // próprio provedor (Anthropic, OpenAI, etc. — autenticação pertence
        // ao CLI, ADR-006), e bloquear tudo por padrão quebraria cada agente
        // na primeira execução.
        let patterns: &[String] = if patterns.is_empty() {
            &["*".to_owned()]
        } else {
            patterns
        };
        for pattern in patterns {
            builder.add(Glob::new(&pattern.to_lowercase()).map_err(display)?);
        }
        Ok(Self {
            matcher: builder.build().map_err(display)?,
        })
    }

    fn allows(&self, host: &str) -> bool {
        self.matcher.is_match(host.trim().to_lowercase())
    }
}

fn accept_loop(
    listener: TcpListener,
    allowlist: DomainAllowlist,
    stop: std::sync::mpsc::Receiver<()>,
    terminal_id: String,
    on_blocked: Arc<dyn Fn(DomainBlockedEvent) + Send + Sync>,
) {
    let allowlist = Arc::new(allowlist);
    loop {
        if stop.try_recv().is_ok() {
            return;
        }
        match listener.accept() {
            Ok((stream, _addr)) => {
                // Neste SO, uma conexão aceita de um listener não-bloqueante
                // também nasce não-bloqueante — só o listener precisa disso
                // (para poder checar `stop` sem travar em `accept()`); a
                // conexão em si precisa ser bloqueante para que os `read()`
                // do túnel esperem os bytes normalmente em vez de falhar
                // com `WouldBlock` sempre que o outro lado ainda não escreveu.
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let allowlist = allowlist.clone();
                let terminal_id = terminal_id.clone();
                let on_blocked = on_blocked.clone();
                thread::spawn(move || {
                    let _ = handle_connection(stream, &allowlist, &terminal_id, &on_blocked);
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => thread::sleep(Duration::from_millis(25)),
        }
    }
}

fn handle_connection(
    mut client: TcpStream,
    allowlist: &DomainAllowlist,
    terminal_id: &str,
    on_blocked: &Arc<dyn Fn(DomainBlockedEvent) + Send + Sync>,
) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(client.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line.is_empty() {
            break;
        }
        headers.push(line);
    }

    let mut parts = request_line.trim_end().splitn(3, ' ');
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();

    let host = if method.eq_ignore_ascii_case("CONNECT") {
        target
            .rsplit_once(':')
            .map(|(host, _port)| host)
            .unwrap_or(target)
    } else {
        // Requisição HTTP simples: `GET http://host/caminho HTTP/1.1` ou, com
        // proxy transparente, só `Host:` no cabeçalho.
        target
            .strip_prefix("http://")
            .and_then(|rest| rest.split(['/', ':']).next())
            .or_else(|| {
                headers.iter().find_map(|line| {
                    line.strip_prefix("Host:")
                        .or_else(|| line.strip_prefix("host:"))
                        .map(|value| value.trim().split(':').next().unwrap_or(""))
                })
            })
            .unwrap_or("")
    };

    if host.is_empty() || !allowlist.allows(host) {
        on_blocked(DomainBlockedEvent {
            terminal_id: terminal_id.to_owned(),
            host: host.to_owned(),
        });
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
        return Ok(());
    }

    // O timeout de 10s acima só protege a fase de ler a linha de
    // requisição/cabeçalhos — um cliente que nunca manda a CONNECT não pode
    // travar a thread pra sempre. Uma vez que o túnel abre, ele PRECISA
    // aceitar silêncio indefinido do lado do cliente: numa resposta longa/
    // "thinking" de um agente de IA, é normal e esperado o cliente ficar
    // minutos sem mandar bytes novos enquanto só espera a resposta chegar.
    // Sem isto, o timeout continuava valendo (herdado pelo clone usado no
    // túnel) e `io::copy` do lado de entrada abortava por timeout após 10s
    // de silêncio do cliente, disparando um `shutdown(Write)` prematuro pro
    // servidor real no meio de uma resposta em andamento — a causa raiz do
    // "Connection lost mid-response" relatado com sessões longas.
    client.set_read_timeout(None)?;

    if method.eq_ignore_ascii_case("CONNECT") {
        let mut upstream = match connect_upstream(target) {
            Ok(stream) => stream,
            Err(_) => return refuse_upstream(client),
        };
        client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
        tunnel(client, upstream.try_clone()?, &mut upstream)
    } else {
        // Requisições HTTP simples são raras em CLIs de agente (quase tudo é
        // HTTPS), mas encaminhar a requisição já lida (linha + cabeçalhos)
        // mantém o proxy correto para esse caso também, sem reimplementar um
        // parser HTTP completo.
        let port = target
            .strip_prefix("http://")
            .and_then(|rest| rest.split('/').next())
            .and_then(|authority| authority.split(':').nth(1))
            .and_then(|port| port.parse::<u16>().ok())
            .unwrap_or(80);
        let mut upstream = match connect_upstream((host, port)) {
            Ok(stream) => stream,
            Err(_) => return refuse_upstream(client),
        };
        upstream.write_all(request_line.as_bytes())?;
        for line in &headers {
            upstream.write_all(line.as_bytes())?;
        }
        upstream.write_all(b"\r\n")?;
        tunnel(client, upstream.try_clone()?, &mut upstream)
    }
}

const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// `TcpStream::connect` sozinho (a) não tem timeout — uma rede instável pode
/// deixar a thread presa no `connect()` do SO por bem mais que os 10s do
/// resto do proxy, e (b) resolve e conecta em UM só passo, sem como aplicar
/// um timeout à parte da resolução de DNS. Resolve primeiro (`to_socket_addrs`,
/// que já cobre DNS) e usa `connect_timeout` no primeiro endereço encontrado.
fn connect_upstream(target: impl std::net::ToSocketAddrs) -> std::io::Result<TcpStream> {
    let addr = target
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "endereço não resolvido"))?;
    TcpStream::connect_timeout(&addr, UPSTREAM_CONNECT_TIMEOUT)
}

/// Antes desta função, uma falha em `TcpStream::connect` (upstream fora do
/// ar, DNS falhou, timeout) propagava via `?` até `accept_loop`, que
/// descarta o erro (`let _ = handle_connection(...)`) — o cliente (CLI do
/// agente) via a conexão TCP com o proxy só fechar, sem NENHUM byte de
/// resposta. Do lado do CLI isso é indistinguível de "o proxy nem estava
/// escutando", e é reportado como "Connection refused"/"a firewall or proxy
/// may be blocking" mesmo com o proxy funcionando normalmente — só o
/// destino real é que estava inalcançável num dado instante (rede
/// instável, notebook saindo de suspensão, etc.). Responder com `502`
/// (CONNECT) ou passar o erro adiante (HTTP simples) não torna o destino
/// alcançável, mas dá ao CLI uma resposta HTTP de verdade pra basear seu
/// próprio retry/mensagem em vez de um fechamento mudo.
fn refuse_upstream(mut client: TcpStream) -> std::io::Result<()> {
    let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n");
    Ok(())
}

fn tunnel(
    client: TcpStream,
    mut upstream_write: TcpStream,
    upstream_read: &mut TcpStream,
) -> std::io::Result<()> {
    let mut client_write = client.try_clone()?;
    let mut client_read = client;
    let mut upstream_read = upstream_read.try_clone()?;
    let inbound = thread::spawn(move || {
        let _ = std::io::copy(&mut client_read, &mut upstream_write);
        // `try_clone()` faz um dup do fd: o socket TCP só é um só por baixo,
        // então só sair de escopo (fechando este fd) NÃO propaga FIM para o
        // destino real enquanto o outro clone (usado no sentido de saída,
        // abaixo) segue aberto. Sem isto, um cliente que sinaliza "terminei
        // de enviar" (shutdown de escrita) nunca chega a fazer o destino real
        // ver EOF, e quem espera ler até EOF do outro lado trava para sempre.
        let _ = upstream_write.shutdown(std::net::Shutdown::Write);
    });
    let _ = std::io::copy(&mut upstream_read, &mut client_write);
    let _ = client_write.shutdown(std::net::Shutdown::Write);
    let _ = inbound.join();
    Ok(())
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};

    fn spawn_echo_server() -> (std::net::SocketAddr, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                // O relay do túnel pode entregar "ping" fatiado em mais de um
                // pacote TCP; lê até o cliente fechar a escrita (EOF) em vez
                // de assumir uma única `read()` com tudo, senão um `read_exact`
                // do lado do teste pode travar esperando bytes que já chegaram
                // fatiados.
                let mut received = Vec::new();
                let _ = stream.read_to_end(&mut received);
                let _ = stream.write_all(&received);
            }
        });
        (addr, handle)
    }

    #[test]
    fn allows_a_connect_to_a_domain_in_the_allowlist_and_tunnels_bytes() {
        let (target_addr, target_handle) = spawn_echo_server();
        let service = ProxyService::default();
        let blocked = Arc::new(Mutex::new(Vec::<DomainBlockedEvent>::new()));
        let blocked_for_callback = blocked.clone();
        let port = service
            .start(
                "terminal-allow".into(),
                vec!["127.0.0.1".into()],
                Arc::new(move |event| blocked_for_callback.lock().unwrap().push(event)),
            )
            .unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .write_all(
                format!(
                    "CONNECT 127.0.0.1:{}\r\nHost: 127.0.0.1:{}\r\n\r\n",
                    target_addr.port(),
                    target_addr.port()
                )
                .as_bytes(),
            )
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut status_line = String::new();
        reader.read_line(&mut status_line).unwrap();
        assert!(status_line.contains("200"));
        let mut blank_line = String::new();
        reader.read_line(&mut blank_line).unwrap();
        assert_eq!(blank_line, "\r\n");

        client.write_all(b"ping").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut echoed = Vec::new();
        reader.read_to_end(&mut echoed).unwrap();
        assert_eq!(echoed, b"ping");

        assert!(blocked.lock().unwrap().is_empty());
        target_handle.join().unwrap();
        service.stop("terminal-allow");
    }

    /// Regressão: `client.set_read_timeout(10s)` (só deveria valer pra ler a
    /// linha CONNECT/cabeçalhos) sobrevivia pro túnel via `try_clone()`, e
    /// silêncio do lado do cliente por mais de 10s (normal numa resposta
    /// longa de agente de IA — o cliente já mandou a requisição, só está
    /// esperando) derrubava o túnel com um `shutdown(Write)` prematuro pro
    /// servidor real. Espera de verdade além do limiar antigo — não dá pra
    /// provar isso sem passar do tempo real que causava o bug.
    #[test]
    fn a_tunnel_survives_more_than_ten_seconds_of_client_side_silence() {
        let (target_addr, target_handle) = spawn_echo_server();
        let service = ProxyService::default();
        let noop: Arc<dyn Fn(DomainBlockedEvent) + Send + Sync> = Arc::new(|_| {});
        let port = service
            .start("terminal-silence".into(), vec!["127.0.0.1".into()], noop)
            .unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .write_all(
                format!(
                    "CONNECT 127.0.0.1:{}\r\nHost: 127.0.0.1:{}\r\n\r\n",
                    target_addr.port(),
                    target_addr.port()
                )
                .as_bytes(),
            )
            .unwrap();
        let mut reader = BufReader::new(client.try_clone().unwrap());
        let mut status_line = String::new();
        reader.read_line(&mut status_line).unwrap();
        assert!(status_line.contains("200"));
        let mut blank_line = String::new();
        reader.read_line(&mut blank_line).unwrap();

        // Simula o cliente (agente de IA) só esperando uma resposta longa,
        // sem mandar bytes novos — exatamente o silêncio que o timeout
        // antigo derrubava aos 10s.
        thread::sleep(Duration::from_secs(11));

        client.write_all(b"still alive").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut echoed = Vec::new();
        reader.read_to_end(&mut echoed).unwrap();
        assert_eq!(echoed, b"still alive", "túnel foi derrubado após silêncio do cliente");

        target_handle.join().unwrap();
        service.stop("terminal-silence");
    }

    #[test]
    fn blocks_a_connect_to_a_domain_outside_the_allowlist_and_reports_it() {
        let service = ProxyService::default();
        let blocked = Arc::new(Mutex::new(Vec::<DomainBlockedEvent>::new()));
        let blocked_for_callback = blocked.clone();
        let port = service
            .start(
                "terminal-block".into(),
                vec!["api.anthropic.com".into()],
                Arc::new(move |event| blocked_for_callback.lock().unwrap().push(event)),
            )
            .unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .write_all(
                b"CONNECT evil.example.com:443 HTTP/1.1\r\nHost: evil.example.com:443\r\n\r\n",
            )
            .unwrap();
        let mut reader = BufReader::new(client);
        let mut status_line = String::new();
        reader.read_line(&mut status_line).unwrap();
        assert!(status_line.contains("403"));

        let events = blocked.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].host, "evil.example.com");
        assert_eq!(events[0].terminal_id, "terminal-block");
        service.stop("terminal-block");
    }

    /// Regressão: um `CONNECT` pra um host permitido mas com nada escutando
    /// não deve fechar a conexão em silêncio (o CLI do agente reportava isso
    /// como "Connection refused — a firewall or proxy may be blocking",
    /// indistinguível de o proxy nem estar de pé) — deve responder com um
    /// `502` de verdade.
    #[test]
    fn a_connect_to_an_unreachable_upstream_gets_a_clean_error_response_instead_of_a_silent_close() {
        let unused_port = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };

        let service = ProxyService::default();
        let noop: Arc<dyn Fn(DomainBlockedEvent) + Send + Sync> = Arc::new(|_| {});
        let port = service
            .start("terminal-unreachable".into(), vec!["127.0.0.1".into()], noop)
            .unwrap();

        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .write_all(
                format!("CONNECT 127.0.0.1:{unused_port} HTTP/1.1\r\nHost: 127.0.0.1:{unused_port}\r\n\r\n")
                    .as_bytes(),
            )
            .unwrap();
        let mut reader = BufReader::new(client);
        let mut status_line = String::new();
        reader.read_line(&mut status_line).unwrap();
        assert!(status_line.contains("502"), "esperava 502 Bad Gateway, recebeu: {status_line:?}");

        service.stop("terminal-unreachable");
    }

    #[test]
    fn an_empty_allowlist_means_unrestricted_by_default() {
        let allowlist = DomainAllowlist::new(&[]).unwrap();
        assert!(allowlist.allows("anything.example.com"));
    }

    #[test]
    fn wildcard_subdomain_patterns_match_only_the_matching_suffix() {
        let allowlist = DomainAllowlist::new(&["*.anthropic.com".to_owned()]).unwrap();
        assert!(allowlist.allows("api.anthropic.com"));
        assert!(!allowlist.allows("anthropic.com.evil.net"));
        assert!(!allowlist.allows("evil.net"));
    }

    #[test]
    fn restarting_the_same_terminal_id_replaces_the_previous_listener() {
        let service = ProxyService::default();
        let noop: Arc<dyn Fn(DomainBlockedEvent) + Send + Sync> = Arc::new(|_| {});
        let first_port = service
            .start("terminal-restart".into(), vec!["*".into()], noop.clone())
            .unwrap();
        let second_port = service
            .start("terminal-restart".into(), vec!["*".into()], noop)
            .unwrap();
        assert_ne!(first_port, second_port);
        assert_eq!(service.port("terminal-restart"), Some(second_port));
        // O accept_loop antigo só nota o `stop` na próxima volta do laço (até
        // 25 ms de sono num `WouldBlock`), então fechar a porta não é
        // instantâneo — tenta por uma janela curta em vez de assumir que já
        // fechou no instante seguinte ao `start()`.
        let closed = (0..20).any(|_| {
            let still_open = TcpStream::connect(("127.0.0.1", first_port)).is_ok();
            if still_open {
                thread::sleep(Duration::from_millis(10));
            }
            !still_open
        });
        assert!(closed, "porta antiga ainda aceitando conexões");
        service.stop("terminal-restart");
    }
}
