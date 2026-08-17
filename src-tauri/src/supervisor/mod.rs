//! Chamada do supervisor em headless (etapa 5.5): roda um CLI já autenticado
//! (o mesmo tipo de adaptador usado pelos agentes, ADR-006/ADR-011) fora do
//! PTY interativo, entrega o prompt via stdin e exige de volta um único
//! objeto JSON que respeita o contrato estrito de veredito abaixo. Uma
//! resposta que não valida contra o contrato ganha exatamente uma
//! retentativa, com o erro anterior anexado ao prompt; falhar de novo é um
//! erro estruturado, nunca uma suposição silenciosa de aprovação.
//!
//! Este módulo só chama e valida. Persistir o veredito em `steps.
//! supervisor_verdict_json`, decidir avançar/corrigir/escalar e contar
//! correções por passo é responsabilidade da etapa 5.6, que consome
//! `SupervisorOutcome` daqui.

use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

/// Veredito estrito do supervisor. O contrato é imposto pelo próprio tipo:
/// `serde` rejeita qualquer JSON cujo `verdict` não seja um dos três valores
/// conhecidos, ou ao qual falte um campo obrigatório daquele veredito
/// específico (ex.: `request_changes` sem `correctionInstructions`). Não há
/// dependência de um validador de schema externo — o `enum` com variantes
/// de dados já é o schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum SupervisorVerdict {
    Approve {
        summary: String,
    },
    #[serde(rename_all = "camelCase")]
    RequestChanges {
        summary: String,
        correction_instructions: String,
    },
    #[serde(rename_all = "camelCase")]
    Escalate {
        summary: String,
        escalation_reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct SupervisorCall {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct SupervisorLimits {
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl Default for SupervisorLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(180),
            max_output_bytes: 100_000,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorOutcome {
    pub verdict: SupervisorVerdict,
    /// 1 quando a primeira resposta já validou; 2 quando precisou da
    /// retentativa. Nunca ultrapassa 2 — a segunda falha é um erro.
    pub attempts: u8,
    /// Saída bruta da tentativa que validou, para o pacote de evidências e
    /// auditoria; nunca reprocessada como texto de decisão.
    pub raw_output: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("workspace inválido para o supervisor: {0}")]
    InvalidWorkspace(String),
    #[error("falha ao iniciar o supervisor: {0}")]
    Spawn(std::io::Error),
    #[error("supervisor excedeu o tempo limite de {0:?}")]
    Timeout(Duration),
    #[error("supervisor encerrou (código {0:?}) sem produzir um veredito aproveitável")]
    NoOutput(Option<i32>),
    #[error("resposta do supervisor não é um veredito JSON válido mesmo após a retentativa: {0}")]
    InvalidVerdict(String),
    #[error("tarefa do supervisor foi cancelada: {0}")]
    Join(String),
}

/// Monta o prompt padrão enviado ao supervisor: instruções fixas do
/// contrato JSON exigido seguidas do pacote de evidências (5.3/5.4)
/// serializado. Fica neste módulo, não em `evidence`, porque é aqui que o
/// contrato de saída é definido e validado.
pub fn build_prompt(evidence: &crate::evidence::EvidencePackage) -> String {
    let evidence_json = serde_json::to_string_pretty(evidence).unwrap_or_default();
    format!(
        "Você é o supervisor de um passo de execução de um agente de IA. Avalie o \
         resultado abaixo e responda com EXATAMENTE um objeto JSON, sem nenhum texto \
         antes ou depois, em um destes três formatos:\n\n\
         Aprovado: {{\"verdict\":\"approve\",\"summary\":\"<resumo curto>\"}}\n\
         Pedir correção: {{\"verdict\":\"request_changes\",\"summary\":\"<resumo curto>\",\
         \"correctionInstructions\":\"<instrução objetiva para o próximo prompt do agente>\"}}\n\
         Escalar para humano: {{\"verdict\":\"escalate\",\"summary\":\"<resumo curto>\",\
         \"escalationReason\":\"<motivo>\"}}\n\n\
         Pacote de evidências (JSON):\n{evidence_json}"
    )
}

/// Chama o supervisor headless com o prompt dado, valida o veredito contra
/// o contrato estrito e tenta exatamente uma vez mais se a primeira
/// resposta não validar. `workspace` é o `cwd` do processo — tipicamente o
/// mesmo workspace do passo revisado, para o supervisor poder reler código
/// se o adaptador escolhido suportar isso.
pub async fn call_supervisor(
    call: &SupervisorCall,
    workspace: &Path,
    prompt: &str,
    limits: SupervisorLimits,
) -> Result<SupervisorOutcome, SupervisorError> {
    if !workspace.is_dir() {
        return Err(SupervisorError::InvalidWorkspace(format!(
            "{} não é um diretório",
            workspace.display()
        )));
    }

    let program = call.program.clone();
    let args = call.args.clone();
    let workspace = workspace.to_path_buf();
    let first_prompt = prompt.to_owned();

    tokio::task::spawn_blocking(move || -> Result<SupervisorOutcome, SupervisorError> {
        let first_output = run_attempt(&program, &args, &workspace, &first_prompt, limits)?;
        match parse_verdict(&first_output) {
            Ok(verdict) => Ok(SupervisorOutcome {
                verdict,
                attempts: 1,
                raw_output: first_output,
            }),
            Err(first_error) => {
                let retry_prompt = build_retry_prompt(&first_prompt, &first_output, &first_error);
                let second_output =
                    run_attempt(&program, &args, &workspace, &retry_prompt, limits)?;
                match parse_verdict(&second_output) {
                    Ok(verdict) => Ok(SupervisorOutcome {
                        verdict,
                        attempts: 2,
                        raw_output: second_output,
                    }),
                    Err(second_error) => Err(SupervisorError::InvalidVerdict(format!(
                        "1ª tentativa: {first_error}; 2ª tentativa: {second_error}"
                    ))),
                }
            }
        }
    })
    .await
    .map_err(|error| SupervisorError::Join(error.to_string()))?
}

fn build_retry_prompt(original_prompt: &str, invalid_output: &str, parse_error: &str) -> String {
    format!(
        "{original_prompt}\n\n---\nSua resposta anterior não é um JSON de veredito válido.\nErro: {parse_error}\nResposta anterior recebida:\n{invalid_output}\n\nResponda de novo com um único objeto JSON, sem texto antes ou depois, seguindo exatamente o contrato pedido."
    )
}

fn run_attempt(
    program: &str,
    args: &[String],
    workspace: &Path,
    prompt: &str,
    limits: SupervisorLimits,
) -> Result<String, SupervisorError> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(SupervisorError::Spawn)?;

    // Escrever e fechar o stdin numa thread dedicada: se o CLI só começar a
    // produzir stdout depois de receber tudo, escrever de forma síncrona
    // aqui enquanto ninguém drena stdout poderia travar os dois lados.
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = prompt.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    let stdout_handle = child
        .stdout
        .take()
        .map(|reader| std::thread::spawn(move || read_all(reader)));
    let stderr_handle = child
        .stderr
        .take()
        .map(|reader| std::thread::spawn(move || read_all(reader)));

    let deadline = Instant::now() + limits.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(_) => break None,
        }
    };
    let timed_out = status.is_none();
    if timed_out {
        let _ = child.kill();
        let _ = child.wait();
    }

    let stdout_bytes = stdout_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();

    if timed_out {
        return Err(SupervisorError::Timeout(limits.timeout));
    }
    if stdout_bytes.len() > limits.max_output_bytes {
        return Err(SupervisorError::InvalidVerdict(format!(
            "saída do supervisor excedeu {} bytes",
            limits.max_output_bytes
        )));
    }
    let stdout_text = String::from_utf8_lossy(&stdout_bytes).trim().to_owned();
    if stdout_text.is_empty() {
        let exit_code = status.and_then(|status| status.code());
        let stderr_text = String::from_utf8_lossy(&stderr_bytes);
        if stderr_text.trim().is_empty() {
            return Err(SupervisorError::NoOutput(exit_code));
        }
        return Err(SupervisorError::InvalidVerdict(format!(
            "sem stdout; stderr: {}",
            stderr_text.trim()
        )));
    }
    Ok(stdout_text)
}

fn read_all(mut reader: impl Read) -> Vec<u8> {
    let mut buffer = Vec::new();
    let _ = reader.read_to_end(&mut buffer);
    buffer
}

/// Tenta o texto inteiro como JSON primeiro (o caso esperado de um CLI bem
/// comportado); se falhar, procura o primeiro objeto `{...}` balanceado no
/// meio de texto extra (banners, logs) e tenta só esse trecho.
fn parse_verdict(text: &str) -> Result<SupervisorVerdict, String> {
    if let Ok(verdict) = serde_json::from_str::<SupervisorVerdict>(text) {
        return Ok(verdict);
    }
    match extract_json_object(text) {
        Some(candidate) => serde_json::from_str::<SupervisorVerdict>(candidate)
            .map_err(|error| format!("JSON inválido para o contrato de veredito: {error}")),
        None => Err("nenhum objeto JSON encontrado na saída".to_owned()),
    }
}

/// Varredura consciente de strings/escapes para achar o primeiro objeto
/// `{...}` balanceado, em vez de um recorte ingênuo pelo primeiro/último
/// caractere `{`/`}` — que quebraria se o veredito citasse `}` dentro de um
/// texto entre aspas (ex.: um trecho de código no `summary`).
fn extract_json_object(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let start = text.find('{')?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&text[start..=index]);
                    }
                }
                _ => {}
            }
        }
        index += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(script: &str) -> SupervisorCall {
        SupervisorCall {
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
        }
    }

    fn workspace() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[tokio::test]
    async fn extracts_the_verdict_even_with_stdin_echoed_back_around_it() {
        let outcome = call_supervisor(
            &call(r#"cat && printf '%s' '{"verdict":"approve","summary":"tudo certo"}'"#),
            workspace().path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.attempts, 1);
        assert_eq!(
            outcome.verdict,
            SupervisorVerdict::Approve {
                summary: "tudo certo".into()
            }
        );
    }

    #[tokio::test]
    async fn accepts_request_changes_with_correction_instructions() {
        let outcome = call_supervisor(
            &call(
                r#"printf '%s' '{"verdict":"request_changes","summary":"faltou tratar erro","correctionInstructions":"adicione tratamento de erro em X"}'"#,
            ),
            workspace().path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            outcome.verdict,
            SupervisorVerdict::RequestChanges {
                summary: "faltou tratar erro".into(),
                correction_instructions: "adicione tratamento de erro em X".into(),
            }
        );
    }

    #[tokio::test]
    async fn accepts_escalate_with_a_reason() {
        let outcome = call_supervisor(
            &call(
                r#"printf '%s' '{"verdict":"escalate","summary":"fora do escopo","escalationReason":"exige decisão humana"}'"#,
            ),
            workspace().path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            outcome.verdict,
            SupervisorVerdict::Escalate {
                summary: "fora do escopo".into(),
                escalation_reason: "exige decisão humana".into(),
            }
        );
    }

    #[tokio::test]
    async fn rejects_request_changes_missing_correction_instructions() {
        // Contrato estrito: falta um campo obrigatório do veredito, então a
        // primeira tentativa falha e cai para a retentativa; como o script
        // sempre responde igual, a segunda também falha e o erro é reportado.
        let outcome = call_supervisor(
            &call(r#"printf '%s' '{"verdict":"request_changes","summary":"faltou algo"}'"#),
            workspace().path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await;
        assert!(matches!(outcome, Err(SupervisorError::InvalidVerdict(_))));
    }

    #[tokio::test]
    async fn retries_once_and_recovers_from_extra_chatter_around_the_json() {
        // Primeira chamada (variável de ambiente ainda não definida) imprime
        // texto solto antes/depois do JSON; script muda de comportamento na
        // segunda chamada usando um arquivo-marcador no workspace.
        let workspace = workspace();
        let marker = workspace.path().join("attempt");
        let script = format!(
            r#"
            if [ -f "{marker}" ]; then
                printf 'ok, aqui está: %s . obrigado' '{{"verdict":"approve","summary":"passou na segunda"}}'
            else
                touch "{marker}"
                printf 'isso não é json'
            fi
            "#,
            marker = marker.display()
        );
        let outcome = call_supervisor(
            &call(&script),
            workspace.path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.attempts, 2);
        assert_eq!(
            outcome.verdict,
            SupervisorVerdict::Approve {
                summary: "passou na segunda".into()
            }
        );
    }

    #[tokio::test]
    async fn rejects_an_unknown_verdict_value() {
        let outcome = call_supervisor(
            &call(r#"printf '%s' '{"verdict":"maybe","summary":"indeciso"}'"#),
            workspace().path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await;
        assert!(matches!(outcome, Err(SupervisorError::InvalidVerdict(_))));
    }

    #[tokio::test]
    async fn times_out_a_hanging_supervisor() {
        let outcome = call_supervisor(
            &call("sleep 5"),
            workspace().path(),
            "revise este passo",
            SupervisorLimits {
                timeout: Duration::from_millis(150),
                max_output_bytes: 100_000,
            },
        )
        .await;
        assert!(matches!(outcome, Err(SupervisorError::Timeout(_))));
    }

    #[tokio::test]
    async fn reports_no_output_when_the_process_exits_silently() {
        let outcome = call_supervisor(
            &call("exit 0"),
            workspace().path(),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await;
        assert!(matches!(outcome, Err(SupervisorError::NoOutput(Some(0)))));
    }

    #[tokio::test]
    async fn rejects_a_nonexistent_workspace() {
        let outcome = call_supervisor(
            &call("true"),
            Path::new("/definitely/not/a/real/workspace"),
            "revise este passo",
            SupervisorLimits::default(),
        )
        .await;
        assert!(matches!(outcome, Err(SupervisorError::InvalidWorkspace(_))));
    }

    #[test]
    fn extracts_a_balanced_json_object_even_with_braces_inside_strings() {
        let text = r#"aqui vai: {"verdict":"approve","summary":"função f() { return 1; }"} — fim"#;
        let extracted = extract_json_object(text).unwrap();
        let verdict: SupervisorVerdict = serde_json::from_str(extracted).unwrap();
        assert_eq!(
            verdict,
            SupervisorVerdict::Approve {
                summary: "função f() { return 1; }".into()
            }
        );
    }

    #[test]
    fn build_prompt_embeds_the_contract_and_the_evidence_package() {
        let package = crate::evidence::EvidencePackage {
            run_id: "run-1".into(),
            step_id: "step-1".into(),
            step_index: 1,
            node_id: "agent-1".into(),
            node_label: "Agente".into(),
            prompt_sent: "faça algo".into(),
            step_status: "passed".into(),
            duration_ms: 10,
            inferred_completion: false,
            diff: crate::vcs::DiffEvidence {
                files: Vec::new(),
                omitted_files: 0,
            },
            diff_note: None,
            transcript: crate::evidence::TranscriptEvidence {
                path: None,
                tail: "linha final do transcript".into(),
                truncated: false,
            },
            verification: Vec::new(),
        };
        let prompt = build_prompt(&package);
        assert!(prompt.contains("\"verdict\":\"approve\""));
        assert!(prompt.contains("\"verdict\":\"request_changes\""));
        assert!(prompt.contains("\"verdict\":\"escalate\""));
        assert!(prompt.contains("linha final do transcript"));
        assert!(prompt.contains("faça algo"));
    }
}
