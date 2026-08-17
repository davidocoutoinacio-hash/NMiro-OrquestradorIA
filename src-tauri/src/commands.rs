use tauri::{AppHandle, Emitter, Manager, State};

use std::path::PathBuf;

use crate::{
    daemon::protocol::SessionMetadata,
    daemon::service::DaemonService,
    domain::{CanvasLayout, EventEnvelope, FlowSummary, HistoryEntry, StepRecord, SystemStatus},
    evidence::{self, EvidencePackage, TranscriptEvidence},
    git,
    ide,
    orchestrator::{ExecutionRunRequest, ExecutionRunStarted, OrchestrationService},
    pty::{SpawnPtyRequest, SpawnedPty},
    store::Store,
    supervisor,
    vcs::{DiffEntry, FilePatch, RevertOutcome, VcsService},
    verification::VerificationCommand,
};

fn command_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn get_system_status(store: State<'_, Store>) -> Result<SystemStatus, String> {
    store.status().await.map_err(command_error)
}

#[tauri::command]
pub async fn record_ui_ready(
    app: AppHandle,
    store: State<'_, Store>,
) -> Result<EventEnvelope, String> {
    let event = store
        .append_event(None, "ui.ready", serde_json::json!({ "source": "desktop" }))
        .await
        .map_err(command_error)?;
    app.emit("orq://event", &event).map_err(command_error)?;
    Ok(event)
}

#[tauri::command]
pub async fn spawn_pty(
    app: AppHandle,
    daemon: State<'_, DaemonService>,
    orchestrator: State<'_, OrchestrationService>,
    store: State<'_, Store>,
    mut request: SpawnPtyRequest,
) -> Result<SpawnedPty, String> {
    // 7.1: abre o proxy local ANTES do processo nascer — só assim
    // `HTTP_PROXY`/`HTTPS_PROXY` chegam ao ambiente do filho desde a
    // primeira chamada de rede que ele fizer. Allowlist vazia = sem
    // restrição, então isto nunca bloqueia um agente que não configurou
    // domínios (ver `proxy::DomainAllowlist::new`).
    let terminal_id = request.terminal_id.clone();
    let proxy_port = orchestrator.start_domain_proxy(
        &app,
        terminal_id.clone(),
        request.allowed_domains.clone(),
    )?;
    let proxy_url = format!("http://127.0.0.1:{proxy_port}");
    for key in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
        request
            .env
            .entry(key.to_owned())
            .or_insert_with(|| proxy_url.clone());
    }
    // 9.x: camada "detectar + encerrar" pra escrita fora do escopo — roda
    // pra TODO terminal manual, mesmo padrão do proxy acima. Mais fraca que
    // o jail Seatbelt abaixo (reage depois da escrita, não impede), mas é a
    // única camada disponível fora do macOS ou quando a pasta vinculada não
    // tem jail habilitado. Best-effort: uma falha ao iniciar o watcher (ex.:
    // cwd inválido) não deve impedir o terminal de nascer.
    if let Some(cwd) = request.cwd.clone() {
        let _ = orchestrator.start_manual_watcher(
            &app,
            terminal_id.clone(),
            cwd,
            request.writable_globs.clone(),
        );
    }
    // 9.x: pasta vinculada com jail habilitado — envolve o spawn com
    // `sandbox-exec` (só macOS hoje) ANTES do processo nascer, pra que ele
    // já suba dentro do perfil restrito. Falha aqui é fatal pro spawn (não
    // "spawna sem jail, silenciosamente") — o usuário pediu que o agente
    // NUNCA trabalhe fora da pasta vinculada, então um jail que falhou é
    // equivalente a nenhum jail, e precisa aparecer como erro, não passar
    // batido.
    if let Some(jail_root) = request.jail_root.take() {
        let original_program = request
            .program
            .clone()
            .unwrap_or_else(|| "/bin/sh".to_owned());
        match crate::sandbox::build_profile(&jail_root, &original_program, &terminal_id) {
            Ok(jail) => {
                let mut jailed_args = vec![
                    "-p".to_owned(),
                    jail.profile,
                    "--".to_owned(),
                    jail.program_path.to_string_lossy().into_owned(),
                ];
                jailed_args.append(&mut request.args);
                request.program = Some("/usr/bin/sandbox-exec".to_owned());
                request.args = jailed_args;
            }
            Err(error) => {
                app.state::<crate::proxy::ProxyService>().stop(&terminal_id);
                return Err(command_error(format!(
                    "jail habilitado pra esta pasta, mas não pôde ser aplicado: {error}"
                )));
            }
        }
    }
    // 7.2: resolve cada nome de variável configurado direto do keychain do
    // SO e injeta no `env` do filho aqui — o valor nunca passou pelo
    // frontend nem pelo JSON do layout, só o nome da chave (`secret_keys`)
    // veio na requisição. Uma chave sem valor salvo é ignorada, não falha o
    // spawn: o agente sobe sem aquela variável, igual a se nunca tivesse
    // sido configurada.
    for key in &request.secret_keys {
        if let Ok(Some(value)) = crate::secrets::resolve_secret(&request.node_id, key) {
            request.env.entry(key.clone()).or_insert(value);
        }
    }
    let spawned = match daemon.spawn(app.clone(), request) {
        Ok(spawned) => spawned,
        Err(error) => {
            app.state::<crate::proxy::ProxyService>().stop(&terminal_id);
            return Err(command_error(error));
        }
    };
    let event = store
        .append_event(
            None,
            "pty.spawned",
            serde_json::json!({
                "terminalId": spawned.terminal_id.clone(),
                "pid": spawned.pid,
                "transcriptPath": spawned.transcript_path.clone(),
            }),
        )
        .await;
    match event {
        Ok(event) => {
            app.emit("orq://event", event).map_err(command_error)?;
            Ok(spawned)
        }
        Err(error) => {
            let _ = daemon.kill(spawned.terminal_id.clone());
            Err(command_error(error))
        }
    }
}

/// Usado pelo inspector (9.x) pra só mostrar o checkbox de jail de uma pasta
/// em plataformas onde ele de fato faz algo — hoje só macOS (`sandbox-exec`).
#[tauri::command]
pub fn jail_supported() -> bool {
    crate::sandbox::is_supported()
}

#[tauri::command]
pub fn write_pty(
    daemon: State<'_, DaemonService>,
    terminal_id: String,
    data: Vec<u8>,
) -> Result<(), String> {
    daemon.write(terminal_id, data).map_err(command_error)
}

#[tauri::command]
pub async fn record_manual_prompt(
    app: AppHandle,
    store: State<'_, Store>,
    prompt_id: String,
    agent_id: String,
    terminal_id: String,
    resolved_prompt: String,
) -> Result<EventEnvelope, String> {
    let event = store
        .append_event(
            None,
            "prompt.manual_sent",
            serde_json::json!({
                "promptId": prompt_id,
                "agentId": agent_id,
                "terminalId": terminal_id,
                "resolvedPrompt": resolved_prompt,
            }),
        )
        .await
        .map_err(command_error)?;
    app.emit("orq://event", &event).map_err(command_error)?;
    Ok(event)
}

#[tauri::command]
pub async fn start_execution_run(
    app: AppHandle,
    orchestrator: State<'_, OrchestrationService>,
    daemon: State<'_, DaemonService>,
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    request: ExecutionRunRequest,
) -> Result<ExecutionRunStarted, String> {
    orchestrator
        .start(&app, &store, &daemon, &vcs, request)
        .await
}

#[tauri::command]
pub async fn pause_execution_run(
    app: AppHandle,
    orchestrator: State<'_, OrchestrationService>,
    store: State<'_, Store>,
    run_id: String,
) -> Result<(), String> {
    orchestrator.pause_run(&app, &store, &run_id, false).await
}

#[tauri::command]
pub async fn take_control_execution_run(
    app: AppHandle,
    orchestrator: State<'_, OrchestrationService>,
    store: State<'_, Store>,
    run_id: String,
) -> Result<(), String> {
    orchestrator.pause_run(&app, &store, &run_id, true).await
}

#[tauri::command]
pub async fn resume_execution_run(
    app: AppHandle,
    orchestrator: State<'_, OrchestrationService>,
    daemon: State<'_, DaemonService>,
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    run_id: String,
) -> Result<(), String> {
    orchestrator
        .resume_run(&app, &store, &daemon, &vcs, &run_id)
        .await
}

#[tauri::command]
pub async fn abort_execution_run(
    app: AppHandle,
    orchestrator: State<'_, OrchestrationService>,
    daemon: State<'_, DaemonService>,
    store: State<'_, Store>,
    run_id: String,
) -> Result<(), String> {
    orchestrator.abort_run(&app, &store, &daemon, &run_id).await
}

#[tauri::command]
pub fn resize_pty(
    daemon: State<'_, DaemonService>,
    terminal_id: String,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    daemon
        .resize(terminal_id, rows, cols)
        .map_err(command_error)
}

#[tauri::command]
pub fn kill_pty(
    daemon: State<'_, DaemonService>,
    proxy: State<'_, crate::proxy::ProxyService>,
    terminal_id: String,
) -> Result<(), String> {
    proxy.stop(&terminal_id);
    daemon.kill(terminal_id).map_err(command_error)
}

#[tauri::command]
pub fn list_pty_sessions(daemon: State<'_, DaemonService>) -> Result<Vec<SessionMetadata>, String> {
    daemon.list_sessions().map_err(command_error)
}

#[tauri::command]
pub fn attach_pty(
    app: AppHandle,
    daemon: State<'_, DaemonService>,
    terminal_id: String,
    after_sequence: u64,
) {
    daemon.attach(app, terminal_id, after_sequence);
}

#[tauri::command]
pub fn exit_and_shutdown(app: AppHandle, daemon: State<'_, DaemonService>) {
    let daemon = daemon.inner().clone();
    std::thread::spawn(move || {
        let _ = daemon.shutdown(true);
        app.exit(0);
    });
}

#[tauri::command]
pub async fn load_canvas_layout(
    store: State<'_, Store>,
    flow_id: String,
) -> Result<Option<CanvasLayout>, String> {
    store
        .load_canvas_layout(&flow_id)
        .await
        .map_err(command_error)
}

#[tauri::command]
pub async fn save_canvas_layout(
    store: State<'_, Store>,
    layout: CanvasLayout,
) -> Result<(), String> {
    store
        .save_canvas_layout(&layout)
        .await
        .map_err(command_error)
}

#[tauri::command]
pub async fn list_flows(store: State<'_, Store>) -> Result<Vec<FlowSummary>, String> {
    store.list_flows().await.map_err(command_error)
}

#[tauri::command]
pub async fn get_active_flow_id(store: State<'_, Store>) -> Result<String, String> {
    store.active_flow_id().await.map_err(command_error)
}

#[tauri::command]
pub async fn create_flow(store: State<'_, Store>, name: String) -> Result<CanvasLayout, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err("o nome do fluxo deve possuir entre 1 e 80 caracteres".to_owned());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let layout = store.create_flow(&id, name).await.map_err(command_error)?;
    store.set_active_flow_id(&id).await.map_err(command_error)?;
    Ok(layout)
}

#[tauri::command]
pub async fn rename_flow(
    store: State<'_, Store>,
    flow_id: String,
    name: String,
) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err("o nome do fluxo deve possuir entre 1 e 80 caracteres".to_owned());
    }
    store
        .rename_flow(&flow_id, name)
        .await
        .map_err(command_error)
}

#[tauri::command]
pub async fn set_active_flow_id(store: State<'_, Store>, flow_id: String) -> Result<(), String> {
    if flow_id != "default"
        && store
            .load_canvas_layout(&flow_id)
            .await
            .map_err(command_error)?
            .is_none()
    {
        return Err("fluxo selecionado não existe".to_owned());
    }
    store
        .set_active_flow_id(&flow_id)
        .await
        .map_err(command_error)
}

#[tauri::command]
pub async fn export_canvas_layout(layout: CanvasLayout) -> Result<Option<String>, String> {
    layout.validate()?;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Fluxo do Orquestrador", &["json"])
            .set_file_name("fluxo.orq.json")
            .save_file()
        else {
            return Ok(None);
        };
        let json = serde_json::to_string_pretty(&layout).map_err(command_error)?;
        std::fs::write(&path, json).map_err(command_error)?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(command_error)?
}

#[tauri::command]
pub async fn select_workspace_directory(
    initial_path: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title("Selecionar pasta de trabalho");
        if let Some(path) = initial_path.filter(|value| !value.trim().is_empty()) {
            let path = std::path::PathBuf::from(path);
            if path.is_dir() {
                dialog = dialog.set_directory(path);
            }
        }
        let Some(path) = dialog.pick_folder() else {
            return Ok(None);
        };
        let path = path.canonicalize().map_err(command_error)?;
        if !path.is_dir() {
            return Err("o caminho selecionado não é um diretório".to_owned());
        }
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(command_error)?
}

#[tauri::command]
pub async fn import_canvas_layout(
    app: AppHandle,
    store: State<'_, Store>,
    flow_id: String,
) -> Result<Option<CanvasLayout>, String> {
    let imported = tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Fluxo do Orquestrador", &["json"])
            .pick_file()
        else {
            return Ok(None);
        };
        let metadata = std::fs::metadata(&path).map_err(command_error)?;
        if metadata.len() > 10 * 1024 * 1024 {
            return Err("arquivo de fluxo excede o limite de 10 MiB".to_owned());
        }
        let bytes = std::fs::read(&path).map_err(command_error)?;
        let mut layout: CanvasLayout = serde_json::from_slice(&bytes)
            .map_err(|error| format!("JSON de fluxo inválido: {error}"))?;
        layout.validate()?;
        // IDs de nodes sao globais no schema SQLite atual. Remapear na
        // importacao permite reutilizar um arquivo ja presente em outro fluxo
        // sem colisao, preservando referencias de arestas e gatilhos.
        let id_map: std::collections::HashMap<String, String> = layout
            .nodes
            .iter()
            .map(|node| (node.id.clone(), uuid::Uuid::new_v4().to_string()))
            .collect();
        for node in &mut layout.nodes {
            node.id = id_map[&node.id].clone();
            if let Some(trigger) = node.trigger.as_mut()
                && let Some(after_agent_id) = trigger.get_mut("afterAgentId")
                && let Some(old_id) = after_agent_id.as_str()
                && let Some(new_id) = id_map.get(old_id)
            {
                *after_agent_id = serde_json::Value::String(new_id.clone());
            }
        }
        for edge in &mut layout.edges {
            edge.id = uuid::Uuid::new_v4().to_string();
            edge.source = id_map[&edge.source].clone();
            edge.target = id_map[&edge.target].clone();
        }
        layout.flow_id = flow_id;
        Ok(Some(layout))
    })
    .await
    .map_err(command_error)??;
    let Some(layout) = imported else {
        return Ok(None);
    };
    store
        .save_canvas_layout(&layout)
        .await
        .map_err(command_error)?;
    let event = store
        .append_event(
            None,
            "flow.imported",
            serde_json::json!({
                "flowId": layout.flow_id.clone(),
                "nodeCount": layout.nodes.len(),
                "edgeCount": layout.edges.len(),
                "schemaVersion": layout.schema_version,
            }),
        )
        .await
        .map_err(command_error)?;
    app.emit("orq://event", &event).map_err(command_error)?;
    Ok(Some(layout))
}

#[tauri::command]
pub fn terminate_node_sessions(
    daemon: State<'_, DaemonService>,
    proxy: State<'_, crate::proxy::ProxyService>,
    node_id: String,
    terminal_id: Option<String>,
) -> Result<usize, String> {
    if let Some(terminal_id) = &terminal_id {
        proxy.stop(terminal_id);
    }
    daemon
        .kill_for_node(&node_id, terminal_id.as_deref())
        .map_err(command_error)
}

/// Grava/substitui um segredo no keychain do SO para este nó (7.2). Não
/// existe comando simétrico de leitura — o valor só volta a sair do
/// keychain dentro de `spawn_pty`, nunca de volta para o frontend.
#[tauri::command]
pub fn set_node_secret(node_id: String, key: String, value: String) -> Result<(), String> {
    crate::secrets::set_secret(&node_id, &key, &value).map_err(command_error)
}

#[tauri::command]
pub fn delete_node_secret(node_id: String, key: String) -> Result<(), String> {
    crate::secrets::delete_secret(&node_id, &key).map_err(command_error)
}

/// Monta o pacote de evidências de um passo já concluído: diff truncado por
/// arquivo entre os snapshots-sombra, cauda do transcript e a etapa do
/// plano. Ainda sem consumidor na UI; a 5.5 vai chamar
/// `evidence::build_evidence_package` diretamente ao montar o contrato do
/// supervisor, e este comando existe para inspeção manual/depuração.
#[tauri::command]
pub async fn get_step_evidence(
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    step_id: String,
    verification_commands: Vec<VerificationCommand>,
) -> Result<EvidencePackage, String> {
    evidence::build_evidence_package(
        &store,
        &vcs,
        &step_id,
        evidence::EvidenceLimits::default(),
        &verification_commands,
    )
    .await
    .map_err(command_error)
}

/// Monta o pacote de evidências do passo (5.3/5.4) e chama o supervisor
/// headless (5.5) com ele. `program`/`args` identificam o CLI já
/// autenticado a rodar (o mesmo tipo de adaptador do agente, em modo
/// não-interativo); nenhuma decisão sobre o veredito é tomada aqui — isso
/// pertence à etapa 5.6. Sem consumidor na UI ainda; existe para inspeção
/// manual e será o caminho reaproveitado pelo executor mais tarde.
#[tauri::command]
pub async fn call_step_supervisor(
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    step_id: String,
    program: String,
    args: Vec<String>,
    verification_commands: Vec<VerificationCommand>,
) -> Result<supervisor::SupervisorOutcome, String> {
    let package = evidence::build_evidence_package(
        &store,
        &vcs,
        &step_id,
        evidence::EvidenceLimits::default(),
        &verification_commands,
    )
    .await
    .map_err(command_error)?;
    let cwd = store
        .get_node_cwd(&package.node_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| format!("cwd do nó {} não encontrado", package.node_id))?;
    let prompt = supervisor::build_prompt(&package);
    let call = supervisor::SupervisorCall { program, args };
    supervisor::call_supervisor(
        &call,
        std::path::Path::new(&cwd),
        &prompt,
        supervisor::SupervisorLimits::default(),
    )
    .await
    .map_err(command_error)
}

/// Passos de um run, na ordem de execução do plano (6.1). Base da timeline
/// de histórico por run (6.2); ainda sem consumidor na UI.
#[tauri::command]
pub async fn list_run_steps(
    store: State<'_, Store>,
    run_id: String,
) -> Result<Vec<StepRecord>, String> {
    store.list_run_steps(&run_id).await.map_err(command_error)
}

/// Passos atribuídos a um nó (agente), do mais recente para o mais antigo,
/// atravessando runs diferentes (6.1). Base da aba Histórico do inspector
/// (6.2a); ainda sem consumidor na UI.
#[tauri::command]
pub async fn list_node_steps(
    store: State<'_, Store>,
    node_id: String,
) -> Result<Vec<StepRecord>, String> {
    store.list_node_steps(&node_id).await.map_err(command_error)
}

/// Índice completo (não truncado, ao contrário de `get_step_evidence`) dos
/// arquivos alterados por um passo já concluído: `git diff --name-status`
/// entre seus dois snapshots-sombra (6.1). `[]` quando o passo ainda não
/// tem os dois snapshots gravados — nunca um erro, o mesmo padrão de
/// degradação de `evidence::build_evidence_package`. Base do diff viewer
/// (6.3); ainda sem consumidor na UI.
#[tauri::command]
pub async fn get_step_diff(
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    step_id: String,
) -> Result<Vec<DiffEntry>, String> {
    let step = store.get_step(&step_id).await.map_err(command_error)?;
    let (Some(before), Some(after)) = (&step.snapshot_before, &step.snapshot_after) else {
        return Ok(Vec::new());
    };
    let cwd = store
        .get_node_cwd(&step.node_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| format!("cwd do nó {} não encontrado", step.node_id))?;
    vcs.diff(std::path::Path::new(&cwd), before, after)
        .await
        .map_err(command_error)
}

/// Teto de segurança do diff viewer humano (6.3): bem maior que o da 5.3
/// (`EvidenceLimits::max_patch_lines_per_file`, 60), porque aqui quem olha
/// quer o arquivo inteiro, não uma amostra para um supervisor headless.
const FILE_PATCH_MAX_LINES: usize = 4_000;

/// Patch completo de um arquivo alterado por um passo já concluído — a base
/// do diff viewer lado a lado (6.3). Ao contrário de `get_step_evidence`,
/// não resume: `FILE_PATCH_MAX_LINES` só protege contra um patch
/// patologicamente grande.
#[tauri::command]
pub async fn get_file_patch(
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    step_id: String,
    path: String,
) -> Result<FilePatch, String> {
    let step = store.get_step(&step_id).await.map_err(command_error)?;
    let (Some(before), Some(after)) = (&step.snapshot_before, &step.snapshot_after) else {
        return Err("o passo ainda não possui os dois snapshots-sombra".to_owned());
    };
    let cwd = store
        .get_node_cwd(&step.node_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| format!("cwd do nó {} não encontrado", step.node_id))?;
    vcs.file_patch(
        std::path::Path::new(&cwd),
        before,
        after,
        &path,
        FILE_PATCH_MAX_LINES,
    )
    .await
    .map_err(command_error)
}

/// Cauda do transcript de um passo (6.4), bem mais generosa que a do
/// pacote de evidências (`EvidenceLimits::max_transcript_bytes`, 8 KB): o
/// step detail é para um humano ler o que aconteceu, não para caber no
/// contexto de um supervisor headless.
const STEP_TRANSCRIPT_MAX_BYTES: usize = 200_000;

#[tauri::command]
pub async fn get_step_transcript(
    store: State<'_, Store>,
    step_id: String,
) -> Result<TranscriptEvidence, String> {
    let step = store.get_step(&step_id).await.map_err(command_error)?;
    tokio::task::spawn_blocking(move || {
        evidence::read_transcript_tail(step.transcript_path, STEP_TRANSCRIPT_MAX_BYTES)
    })
    .await
    .map_err(command_error)?
    .map_err(command_error)
}

/// Reverte o workspace de um nó para um SHA de snapshot-sombra específico
/// (6.6). Recebe o SHA diretamente, não um `stepId` + fase, para cobrir os
/// dois casos de uso com o mesmo comando: reverter para `snapshotBefore`/
/// `snapshotAfter` de um passo (a UI já tem esses SHAs em mãos, via
/// `HistoryEntry`), e reverter para o `safetySha` devolvido por um revert
/// anterior — desfazendo-o, já que nenhum revert é uma via de mão única
/// (`VcsService::revert_to_snapshot` sempre cria seu próprio snapshot de
/// segurança antes de sobrescrever qualquer coisa). `runId` é opcional só
/// para correlacionar o evento a um run quando existir um óbvio (o passo de
/// origem); desfazer um revert não tem um run associado tão diretamente.
/// A confirmação do usuário é responsabilidade da UI — este comando
/// executa assim que chamado, sem perguntar de novo.
#[tauri::command]
pub async fn revert_workspace_to_sha(
    store: State<'_, Store>,
    vcs: State<'_, VcsService>,
    node_id: String,
    target_sha: String,
    run_id: Option<String>,
) -> Result<RevertOutcome, String> {
    let cwd = store
        .get_node_cwd(&node_id)
        .await
        .map_err(command_error)?
        .ok_or_else(|| format!("cwd do nó {node_id} não encontrado"))?;
    let outcome = vcs
        .revert_to_snapshot(std::path::Path::new(&cwd), &target_sha)
        .await
        .map_err(command_error)?;
    store
        .append_event(
            run_id.as_deref(),
            "vcs.workspace_reverted",
            serde_json::json!({
                "nodeId": node_id,
                "targetSha": outcome.reverted_to_sha,
                "safetySha": outcome.safety_sha,
            }),
        )
        .await
        .map_err(command_error)?;
    Ok(outcome)
}

/// Timeline global de histórico (6.2): todos os passos de todos os fluxos,
/// mais recente primeiro, já com nome do fluxo e status/horário do run.
/// Filtro por fluxo/run/agente/data/arquivo é feito na UI sobre esta lista.
#[tauri::command]
pub async fn list_history_entries(store: State<'_, Store>) -> Result<Vec<HistoryEntry>, String> {
    store.list_history_entries().await.map_err(command_error)
}

/// Operações git (10.x) rodam num diretório real do usuário, síncronas e
/// rápidas na imensa maioria dos casos — `spawn_blocking` evita bloquear a
/// runtime async enquanto o processo `git` roda, mesmo padrão de
/// `verification::run_verification_commands`.
async fn run_git_blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn git_init(repo_path: PathBuf) -> Result<(), String> {
    run_git_blocking(move || git::init_repo(&repo_path)).await
}

#[tauri::command]
pub async fn git_status(repo_path: PathBuf) -> Result<Vec<git::FileStatus>, String> {
    run_git_blocking(move || git::status(&repo_path)).await
}

#[tauri::command]
pub async fn git_diff(repo_path: PathBuf, staged: bool) -> Result<String, String> {
    run_git_blocking(move || git::diff(&repo_path, staged)).await
}

#[tauri::command]
pub async fn git_log(repo_path: PathBuf, limit: u32) -> Result<Vec<git::CommitEntry>, String> {
    run_git_blocking(move || git::log(&repo_path, limit)).await
}

#[tauri::command]
pub async fn git_show(repo_path: PathBuf, sha: String) -> Result<String, String> {
    run_git_blocking(move || git::show(&repo_path, &sha)).await
}

#[tauri::command]
pub async fn git_branches(repo_path: PathBuf) -> Result<Vec<git::BranchInfo>, String> {
    run_git_blocking(move || git::branches(&repo_path)).await
}

#[tauri::command]
pub async fn git_current_branch(repo_path: PathBuf) -> Result<String, String> {
    run_git_blocking(move || git::current_branch(&repo_path)).await
}

#[tauri::command]
pub async fn git_create_branch(repo_path: PathBuf, name: String) -> Result<(), String> {
    run_git_blocking(move || git::create_branch(&repo_path, &name)).await
}

#[tauri::command]
pub async fn git_checkout_branch(repo_path: PathBuf, name: String) -> Result<(), String> {
    run_git_blocking(move || git::checkout_branch(&repo_path, &name)).await
}

#[tauri::command]
pub async fn git_stage(repo_path: PathBuf, paths: Option<Vec<String>>) -> Result<(), String> {
    run_git_blocking(move || match paths {
        Some(paths) if !paths.is_empty() => git::stage_paths(&repo_path, &paths),
        _ => git::stage_all(&repo_path),
    })
    .await
}

#[tauri::command]
pub async fn git_commit(repo_path: PathBuf, message: String) -> Result<String, String> {
    run_git_blocking(move || git::commit(&repo_path, &message)).await
}

#[tauri::command]
pub async fn git_add_remote(repo_path: PathBuf, name: String, url: String) -> Result<(), String> {
    run_git_blocking(move || git::add_remote(&repo_path, &name, &url)).await
}

#[tauri::command]
pub async fn git_push(repo_path: PathBuf, remote: String, branch: String) -> Result<(), String> {
    let token = crate::github::resolve_token();
    run_git_blocking(move || git::push(&repo_path, &remote, &branch, token.as_deref())).await
}

#[tauri::command]
pub fn set_github_token(value: String) -> Result<(), String> {
    crate::github::set_token(&value)
}

#[tauri::command]
pub fn delete_github_token() -> Result<(), String> {
    crate::github::delete_token()
}

#[tauri::command]
pub fn github_token_configured() -> bool {
    crate::github::token_configured()
}

fn require_github_token() -> Result<String, String> {
    crate::github::resolve_token()
        .ok_or_else(|| "nenhum token do GitHub configurado".to_owned())
}

#[tauri::command]
pub async fn github_create_repo(
    name: String,
    private: bool,
    description: Option<String>,
) -> Result<crate::github::RepoInfo, String> {
    let token = require_github_token()?;
    crate::github::create_repo(&token, &name, private, description.as_deref()).await
}

#[tauri::command]
pub async fn github_create_pull_request(
    owner: String,
    repo: String,
    base: String,
    head: String,
    title: String,
    body: Option<String>,
) -> Result<crate::github::PrInfo, String> {
    let token = require_github_token()?;
    crate::github::create_pull_request(&token, &owner, &repo, &base, &head, &title, body.as_deref()).await
}

#[tauri::command]
pub async fn github_list_repos() -> Result<Vec<crate::github::RepoSummary>, String> {
    let token = require_github_token()?;
    crate::github::list_repos(&token).await
}

#[tauri::command]
pub async fn ide_list_directory(path: PathBuf) -> Result<Vec<ide::DirEntry>, String> {
    tokio::task::spawn_blocking(move || ide::list_directory(&path))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_read_file(root: PathBuf, path: PathBuf) -> Result<String, String> {
    tokio::task::spawn_blocking(move || ide::read_text_file(&root, &path))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_write_file(root: PathBuf, path: PathBuf, content: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || ide::write_text_file(&root, &path, &content))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_read_file_base64(root: PathBuf, path: PathBuf) -> Result<String, String> {
    tokio::task::spawn_blocking(move || ide::read_binary_file_base64(&root, &path))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_create_file(root: PathBuf, path: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || ide::create_file(&root, &path))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_create_directory(root: PathBuf, path: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || ide::create_directory(&root, &path))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_rename(root: PathBuf, from: PathBuf, to: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || ide::rename_entry(&root, &from, &to))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_delete(root: PathBuf, path: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || ide::delete_entry(&root, &path))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub async fn ide_copy(root: PathBuf, from: PathBuf, to: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || ide::copy_entry(&root, &from, &to))
        .await
        .map_err(command_error)?
}

#[tauri::command]
pub fn codeserver_installed() -> bool {
    crate::codeserver::is_installed()
}

#[tauri::command]
pub fn codeserver_start(
    service: State<'_, crate::codeserver::CodeServerService>,
    session_id: String,
    root: PathBuf,
    jailed: bool,
) -> Result<crate::codeserver::CodeServerSession, String> {
    // Sem `spawn_blocking`: `Command::spawn()` só faz fork+exec e retorna,
    // não espera o filho terminar — as partes que rodam aqui (criar
    // diretórios, montar o perfil do jail) são operações rápidas de
    // string/filesystem, não justificam o custo de uma thread dedicada
    // (e `State` não é `'static`, não daria pra mover pra dentro de
    // `spawn_blocking` de qualquer forma).
    service.start(session_id, &root, jailed)
}

#[tauri::command]
pub fn codeserver_stop(
    service: State<'_, crate::codeserver::CodeServerService>,
    session_id: String,
) {
    service.stop(&session_id);
}

fn codeserver_session_label(session_id: &str) -> String {
    format!("codeserver-{session_id}")
}

/// Login sem intervenção manual: preenche e submete o formulário real do
/// próprio code-server (`input[name="password"]` + `form`) via
/// `initialization_script`, nunca manipulando cookie/cabeçalho à mão — a
/// senha só existe no processo do app (nunca em log, nunca em disco) e
/// nesta string injetada na janela recém-criada, que ninguém fora do
/// processo tem acesso. Poll com limite (não `setInterval` infinito) porque
/// o mesmo script roda de novo em toda navegação da janela (inclusive já
/// autenticado, onde não há mais formulário de senha pra achar).
fn codeserver_login_script(password: &str) -> String {
    let escaped = password.replace('\\', "\\\\").replace('\'', "\\'");
    format!(
        r#"(function() {{
    var attempts = 0;
    function tryLogin() {{
        attempts += 1;
        var input = document.querySelector('input[name="password"]');
        var form = document.querySelector('form');
        if (input && form) {{
            input.value = '{escaped}';
            form.submit();
        }} else if (attempts < 100) {{
            setTimeout(tryLogin, 100);
        }}
    }}
    tryLogin();
}})();"#
    )
}

fn codeserver_rect(x: f64, y: f64, width: f64, height: f64) -> tauri::Rect {
    tauri::Rect {
        position: tauri::LogicalPosition::new(x, y).into(),
        size: tauri::LogicalSize::new(width, height).into(),
    }
}

/// Abre (ou reancora, se já existir) um webview-FILHO da janela principal
/// para o code-server desta sessão, posicionado sobre a área do nó de IDE
/// no canvas — nunca `<iframe>` (cookie `SameSite=Lax` do code-server,
/// confirmado por teste direto com `curl` contra o processo real, não
/// sobrevive a navegação iframe-interna cross-site) nem uma janela do SO
/// separada (design anterior, revertido: o usuário quer o VS Code completo
/// dentro do espaço do canvas). `x`/`y`/`width`/`height` em pixels lógicos
/// (mesma unidade de `getBoundingClientRect()`), calculados no frontend a
/// partir do retângulo real do elemento-placeholder no DOM — sincronizados
/// depois via `codeserver_embed_bounds` a cada frame relevante (pan/zoom/
/// resize do canvas), já que um webview nativo não segue layout de CSS
/// sozinho.
#[tauri::command]
pub fn codeserver_embed_open(
    app: AppHandle,
    service: State<'_, crate::codeserver::CodeServerService>,
    embeds: State<'_, crate::codeserver::CodeServerEmbedRegistry>,
    session_id: String,
    root: PathBuf,
    jailed: bool,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<crate::codeserver::CodeServerSession, String> {
    // Diagnóstico temporário (bug de tamanho/posição do webview embutido
    // ainda sendo isolado) — compara com o rótulo de debug equivalente no
    // frontend (`IdeWorkspace.tsx`, `.ide-codeserver-debug`) e com o
    // `scale_factor`/`inner_size` reais da janela abaixo.
    eprintln!("[codeserver] embed_open recebido: x={x} y={y} width={width} height={height}");
    if let Some(window) = app.get_window("main") {
        eprintln!(
            "[codeserver] janela principal: scale_factor={:?} inner_size={:?}",
            window.scale_factor(),
            window.inner_size(),
        );
    }

    // Webview já existe (nó ficou "VS Code completo" e só mudou de bounds,
    // ex.: voltou de tela cheia): só reancora e mostra, não reinicia o
    // processo — evita derrubar uma sessão de verdade rodando. Trocar de
    // pasta com o embed já aberto exige fechá-lo primeiro
    // (`codeserver_embed_close`), pelo mesmo motivo já documentado quando
    // isto era uma janela: a senha só é aplicada na criação do webview.
    if let Some(webview) = embeds.get(&session_id) {
        let _ = webview.set_bounds(codeserver_rect(x, y, width, height));
        let _ = webview.show();
        return service
            .info(&session_id)
            .ok_or_else(|| "sessão do code-server não encontrada".to_owned());
    }

    let window = app
        .get_window("main")
        .ok_or_else(|| "janela principal não encontrada".to_owned())?;
    let session = service.start(session_id.clone(), &root, jailed)?;
    let url = format!("http://127.0.0.1:{}/login", session.port)
        .parse()
        .map_err(|error| format!("URL do code-server inválida: {error}"))?;
    let label = codeserver_session_label(&session_id);
    let webview_builder = tauri::webview::WebviewBuilder::new(label, tauri::WebviewUrl::External(url))
        .initialization_script(&codeserver_login_script(&session.password));
    let webview = window
        .add_child(webview_builder, tauri::LogicalPosition::new(x, y), tauri::LogicalSize::new(width, height))
        .map_err(|error| format!("falha ao criar webview do code-server: {error}"))?;
    embeds.insert(session_id, webview);
    Ok(session)
}

/// Reancora um embed já aberto — chamado a cada frame relevante enquanto o
/// nó está em modo "VS Code completo" (pan/zoom do canvas, arraste do nó,
/// redimensionamento, entrada/saída de tela cheia), lendo sempre o
/// `getBoundingClientRect()` real do placeholder no frontend em vez de
/// tentar prever cada gesto que pode mover o nó.
#[tauri::command]
pub fn codeserver_embed_bounds(
    embeds: State<'_, crate::codeserver::CodeServerEmbedRegistry>,
    session_id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) {
    eprintln!("[codeserver] embed_bounds recebido: x={x} y={y} width={width} height={height}");
    if let Some(webview) = embeds.get(&session_id) {
        let _ = webview.set_bounds(codeserver_rect(x, y, width, height));
    }
}

/// Esconde/reexibe o embed sem destruí-lo nem parar o processo — usado
/// quando o nó de IDE é minimizado (o placeholder no DOM desaparece, mas a
/// sessão do code-server continua rodando de propósito, igual um terminal
/// de agente minimizado continua vivo).
#[tauri::command]
pub fn codeserver_embed_set_visible(
    embeds: State<'_, crate::codeserver::CodeServerEmbedRegistry>,
    session_id: String,
    visible: bool,
) {
    if let Some(webview) = embeds.get(&session_id) {
        let _ = if visible { webview.show() } else { webview.hide() };
    }
}

/// Fecha o webview embutido e encerra o processo code-server desta sessão —
/// chamado ao sair do modo "VS Code completo", trocar de pasta, ou
/// desmontar o nó de IDE.
#[tauri::command]
pub fn codeserver_embed_close(
    service: State<'_, crate::codeserver::CodeServerService>,
    embeds: State<'_, crate::codeserver::CodeServerEmbedRegistry>,
    session_id: String,
) {
    if let Some(webview) = embeds.remove(&session_id) {
        let _ = webview.close();
    }
    service.stop(&session_id);
}
