use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::{
    daemon::{protocol::DaemonEvent, service::DaemonService},
    domain::{CanvasLayout, RunRecord, StepRecord},
    evidence::{self, EvidenceLimits, EvidencePackage},
    proxy::{DomainBlockedEvent, ProxyService},
    store::Store,
    supervisor::{self, SupervisorCall, SupervisorLimits, SupervisorVerdict},
    vcs::{StepTrailers, VcsService},
    verification::VerificationCommand,
    watcher::{FsChangeBatch, WatcherService},
};

use super::{
    ActiveStepRegistry, CompletionStrategy, ExecutionPlan, PromptTrigger, RunBudget, SequentialRun,
    StepCompletion, TriggerScheduler, compile_execution_plan,
};

/// Janela extra aguardada após a conclusão do passo antes de parar o watcher
/// e congelar o snapshot posterior, para dar tempo ao lote pendente do
/// `notify` (debounce de 300 ms) de estabilizar.
const WATCHER_STABILIZE_MS: u64 = 350;

/// Configuração opcional do supervisor headless (5.5) para um passo. Quando
/// ausente, o passo é aprovado implicitamente ao concluir — o comportamento
/// anterior à 5.6, preservado para fluxos que ainda não configuram supervisão.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorStepConfig {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub verification_commands: Vec<VerificationCommand>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedStep {
    pub edge_id: String,
    pub prompt_id: String,
    pub node_id: String,
    pub terminal_id: String,
    pub cwd: String,
    #[serde(default = "default_writable_globs")]
    pub writable_globs: Vec<String>,
    pub prompt: String,
    pub transcript_path: Option<String>,
    pub completion: CompletionStrategy,
    #[serde(default)]
    pub trigger: PromptTrigger,
    #[serde(default)]
    pub supervisor: Option<SupervisorStepConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionRunRequest {
    pub layout: CanvasLayout,
    pub budget: RunBudget,
    pub steps: Vec<PreparedStep>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionRunStarted {
    pub run: RunRecord,
    pub first_step: Option<StepRecord>,
    pub plan: ExecutionPlan,
}

struct ManagedRun {
    sequential: SequentialRun,
    prepared: HashMap<String, PreparedStep>,
    scheduler: TriggerScheduler,
    node_labels: HashMap<String, String>,
    /// Cópia do orçamento do run: `SequentialRun`/`BudgetTracker` só expõem
    /// `before_correction`/`record_correction` (o orçamento global da 4.4),
    /// não o limite configurado. A 5.7 precisa do número em si para aplicar
    /// o mesmo teto por etapa, então guarda a cópia aqui em vez de expandir
    /// a API do budget por um valor que ele já valida internamente.
    budget: RunBudget,
    /// Correções já aplicadas a cada leg (`edge_id`), separado do orçamento
    /// global de correções do run (4.4/ADR-025). Zerado quando aquele leg é
    /// aprovado, para que uma próxima volta de `Loop` comece do zero.
    step_corrections: HashMap<String, u32>,
    active_started_at: Instant,
    active_step_id: Option<String>,
    active_terminal_id: Option<String>,
    active_cwd: Option<String>,
    active_step_index: Option<u32>,
    /// `edge_id` do leg em execução, usado ao concluir o passo para
    /// reencontrar seu `PreparedStep` (e a configuração do supervisor) sem
    /// depender do cursor do plano, que uma correção (5.6) não avança.
    active_edge_id: Option<String>,
    /// Conta quantos passos este run já lançou, independente da posição no
    /// plano. Vira `step_index` no banco: `cursor + 1` colidiria em ciclos
    /// (`Loop`) e em correções, que relançam o mesmo leg sem avançar o
    /// cursor.
    steps_launched: u32,
    paused: bool,
}

#[derive(Default)]
struct ServiceInner {
    registry: ActiveStepRegistry,
    runs: HashMap<String, ManagedRun>,
}

#[derive(Default)]
pub struct OrchestrationService {
    inner: Mutex<ServiceInner>,
    ticker_running: AtomicBool,
}

impl OrchestrationService {
    pub async fn start(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        request: ExecutionRunRequest,
    ) -> Result<ExecutionRunStarted, String> {
        request.layout.validate()?;
        let compilation = compile_execution_plan(&request.layout);
        if !compilation.executable() {
            return Err(serde_json::to_string(&compilation.diagnostics).map_err(display)?);
        }
        let plan = compilation.plan.expect("executable plan");
        let node_labels: HashMap<String, String> = request
            .layout
            .nodes
            .iter()
            .map(|node| (node.id.clone(), node.label.clone()))
            .collect();
        let prepared: HashMap<_, _> = request
            .steps
            .into_iter()
            .map(|step| (step.edge_id.clone(), step))
            .collect();
        for leg in &plan.legs {
            let Some(step) = prepared.get(&leg.edge_id) else {
                return Err(format!(
                    "a etapa {} não possui prompt e terminal preparados",
                    leg.order
                ));
            };
            if step.prompt.trim().is_empty() || step.terminal_id.trim().is_empty() {
                return Err(format!(
                    "a etapa {} possui prompt ou terminal vazio",
                    leg.order
                ));
            }
            if step.node_id != leg.to_node_id {
                return Err(format!(
                    "a etapa {} termina em {}, mas o terminal preparado pertence a {}",
                    leg.order, leg.to_node_id, step.node_id
                ));
            }
        }

        let run = store
            .create_run(&request.layout.flow_id, request.budget)
            .await
            .map_err(display)?;
        let scheduler = TriggerScheduler::new(
            epoch_ms(),
            prepared
                .values()
                .map(|step| (step.prompt_id.clone(), step.trigger.clone())),
        )
        .map_err(display)?;
        for scheduled in scheduler.snapshot() {
            store
                .append_event(
                    Some(&run.id),
                    "prompt.trigger_scheduled",
                    serde_json::to_value(scheduled).map_err(display)?,
                )
                .await
                .map_err(display)?;
        }
        let sequential = SequentialRun::new(&run.id, plan.clone(), request.budget, Instant::now())
            .map_err(display)?;
        self.inner.lock().map_err(display)?.runs.insert(
            run.id.clone(),
            ManagedRun {
                sequential,
                prepared,
                scheduler,
                node_labels,
                budget: request.budget,
                step_corrections: HashMap::new(),
                active_started_at: Instant::now(),
                active_step_id: None,
                active_terminal_id: None,
                active_cwd: None,
                active_step_index: None,
                active_edge_id: None,
                steps_launched: 0,
                paused: false,
            },
        );
        let first_step = self
            .launch_next(app, store, daemon, vcs, &run.id, true)
            .await?;
        self.ensure_ticker(app.clone());
        let _ = app.emit(
            "orq://run",
            serde_json::json!({ "runId": run.id, "status": "running", "step": first_step }),
        );
        Ok(ExecutionRunStarted {
            run,
            first_step,
            plan,
        })
    }

    async fn launch_next(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        run_id: &str,
        allow_manual: bool,
    ) -> Result<Option<StepRecord>, String> {
        self.launch_leg(app, store, daemon, vcs, run_id, allow_manual, None)
            .await
    }

    /// Relança o mesmo leg em execução com um prompt de correção (5.6),
    /// ignorando o gatilho original: cada gatilho dispara no máximo uma vez
    /// por run (`docs` Fase 3, contrato das arestas), então uma correção
    /// nunca seria elegível de novo pela via normal de `launch_next`.
    async fn launch_correction(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        run_id: &str,
        prompt: String,
    ) -> Result<Option<StepRecord>, String> {
        self.launch_leg(app, store, daemon, vcs, run_id, true, Some(prompt))
            .await
    }

    async fn launch_leg(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        run_id: &str,
        allow_manual: bool,
        prompt_override: Option<String>,
    ) -> Result<Option<StepRecord>, String> {
        let forced = prompt_override.is_some();
        let (leg, prepared, index) = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(run_id)
                .ok_or("run ativo não encontrado")?;
            let leg = managed
                .sequential
                .next_leg(Instant::now())
                .map_err(display)?
                .cloned()
                .ok_or("run já concluído")?;
            let prepared = managed
                .prepared
                .get(&leg.edge_id)
                .cloned()
                .ok_or("etapa preparada não encontrada")?;
            managed
                .scheduler
                .take_ready(epoch_ms(), managed.sequential.cursor() as u32 + 1);
            let eligible = forced
                || matches!(prepared.trigger, PromptTrigger::Manual) && allow_manual
                || managed.scheduler.is_fired(&prepared.prompt_id);
            if !eligible {
                return Ok(None);
            }
            let index = managed.steps_launched + 1;
            managed.steps_launched = index;
            (leg, prepared, index)
        };
        let prompt = prompt_override.unwrap_or_else(|| prepared.prompt.clone());
        let step = store
            .create_step(
                run_id,
                &leg.to_node_id,
                index,
                &prompt,
                prepared.transcript_path.as_deref(),
            )
            .await
            .map_err(display)?;

        let node_label = {
            let inner = self.inner.lock().map_err(display)?;
            let managed = inner.runs.get(run_id).ok_or("run ativo não encontrado")?;
            managed
                .node_labels
                .get(&leg.to_node_id)
                .cloned()
                .unwrap_or_else(|| leg.to_node_id.clone())
        };
        let snapshot_trailers = StepTrailers {
            run_id: run_id.to_owned(),
            step_index: index,
            node_id: leg.to_node_id.clone(),
            node_label,
            verdict: None,
        };
        match vcs
            .snapshot_before(std::path::Path::new(&prepared.cwd), snapshot_trailers)
            .await
        {
            Ok(outcome) => {
                store
                    .set_step_snapshot_before(&step.id, &outcome.sha)
                    .await
                    .map_err(display)?;
            }
            Err(error) => {
                return Err(self
                    .fail_snapshot(
                        app,
                        store,
                        run_id,
                        &step.id,
                        "before",
                        0,
                        false,
                        &error.to_string(),
                    )
                    .await?);
            }
        }

        let strategy = match prepared.completion.clone() {
            CompletionStrategy::Sentinel { .. } => CompletionStrategy::Sentinel {
                step_id: step.id.clone(),
            },
            other => other,
        };
        let (_, mut runtime) = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(run_id)
                .ok_or("run ativo não encontrado")?;
            managed.active_started_at = Instant::now();
            managed.active_step_id = Some(step.id.clone());
            managed.active_terminal_id = Some(prepared.terminal_id.clone());
            managed.active_cwd = Some(prepared.cwd.clone());
            managed.active_step_index = Some(index);
            managed.active_edge_id = Some(leg.edge_id.clone());
            managed
                .sequential
                .launch_step(
                    &step.id,
                    &prepared.terminal_id,
                    &prompt,
                    strategy,
                    Instant::now(),
                )
                .map_err(display)?
        };
        let normalized = prompt.replace("\r\n", "\n").replace('\r', "\n");
        let paste_bytes = format!("\x1b[200~{normalized}\x1b[201~").into_bytes();
        self.start_watcher(app, &prepared)?;
        if let Err(error) = daemon.write(prepared.terminal_id.clone(), paste_bytes) {
            app.state::<WatcherService>().stop(&prepared.terminal_id);
            store
                .complete_step(&step.id, false, 0, false)
                .await
                .map_err(display)?;
            store
                .set_run_status(run_id, "paused")
                .await
                .map_err(display)?;
            return Err(format!("falha ao injetar prompt; run pausado: {error}"));
        }
        runtime.prompt_sent().map_err(display)?;
        self.inner
            .lock()
            .map_err(display)?
            .registry
            .insert(runtime)
            .map_err(display)?;
        tokio::time::sleep(Duration::from_millis(80)).await;
        if let Err(error) = daemon.write(prepared.terminal_id.clone(), vec![b'\r']) {
            app.state::<WatcherService>().stop(&prepared.terminal_id);
            self.inner
                .lock()
                .map_err(display)?
                .registry
                .remove(&prepared.terminal_id);
            store
                .complete_step(&step.id, false, 0, false)
                .await
                .map_err(display)?;
            store
                .set_run_status(run_id, "paused")
                .await
                .map_err(display)?;
            return Err(format!("falha ao confirmar prompt; run pausado: {error}"));
        }
        Ok(Some(step))
    }

    /// Marca o passo como falho e pausa o run explicitamente após uma falha
    /// de snapshot-sombra. Nunca continua silenciosamente: `before` impede a
    /// injeção do prompt e `after` impede o avanço para o próximo passo.
    async fn fail_snapshot(
        &self,
        app: &AppHandle,
        store: &Store,
        run_id: &str,
        step_id: &str,
        phase: &str,
        duration_ms: u64,
        inferred: bool,
        error: &str,
    ) -> Result<String, String> {
        store
            .append_event(
                Some(run_id),
                "vcs.snapshot_failed",
                serde_json::json!({
                    "stepId": step_id,
                    "phase": phase,
                    "error": error,
                }),
            )
            .await
            .map_err(display)?;
        store
            .complete_step(step_id, false, duration_ms, inferred)
            .await
            .map_err(display)?;
        store
            .set_run_status(run_id, "paused")
            .await
            .map_err(display)?;
        if let Ok(mut inner) = self.inner.lock()
            && let Some(managed) = inner.runs.get_mut(run_id)
        {
            managed.paused = true;
        }
        let _ = app.emit(
            "orq://run",
            serde_json::json!({ "runId": run_id, "status": "paused" }),
        );
        Ok(format!(
            "falha ao criar snapshot ({phase}) do repositório-sombra; run pausado: {error}"
        ))
    }

    fn start_watcher(&self, app: &AppHandle, prepared: &PreparedStep) -> Result<(), String> {
        let callback_app = app.clone();
        let callback = std::sync::Arc::new(move |batch: FsChangeBatch| {
            let app = callback_app.clone();
            tauri::async_runtime::spawn(async move {
                let service = app.state::<OrchestrationService>();
                service.handle_filesystem_batch(&app, batch).await;
            });
        });
        app.state::<WatcherService>().watch(
            prepared.terminal_id.clone(),
            prepared.cwd.clone().into(),
            prepared.writable_globs.clone(),
            callback,
        )
    }

    /// Diferente de `start_watcher` (privado, só chamado ao lançar um passo
    /// orquestrado), esta é pública: `commands::spawn_pty` chama para TODO
    /// terminal, orquestrado ou iniciado manualmente pelo botão "Iniciar" —
    /// a política de rede de um nó é uma propriedade do processo, não de um
    /// passo específico. Devolve a porta local para o chamador injetar em
    /// `HTTP_PROXY`/`HTTPS_PROXY` antes de nascer o processo.
    pub fn start_domain_proxy(
        &self,
        app: &AppHandle,
        terminal_id: String,
        allowed_domains: Vec<String>,
    ) -> Result<u16, String> {
        let callback_app = app.clone();
        let callback = std::sync::Arc::new(move |event: DomainBlockedEvent| {
            let app = callback_app.clone();
            tauri::async_runtime::spawn(async move {
                let service = app.state::<OrchestrationService>();
                service.handle_domain_blocked(&app, event).await;
            });
        });
        app.state::<ProxyService>()
            .start(terminal_id, allowed_domains, callback)
    }

    /// Mesmo padrão de `start_domain_proxy`: pública, chamada por
    /// `commands::spawn_pty` pra TODO terminal (não só passos orquestrados).
    /// Camada "detectar + encerrar" pra plataformas sem o jail Seatbelt
    /// (`sandbox::build_profile`, só macOS) e pra pastas vinculadas sem jail
    /// habilitado — mais fraca que o jail (não impede a escrita, só reage
    /// depois que ela já aconteceu), documentado como tal em
    /// `docs/SECURITY.md`. `writable_globs` vazio ou ausente cai no padrão
    /// (`default_writable_globs`, hoje `**/*` = sem restrição efetiva).
    pub fn start_manual_watcher(
        &self,
        app: &AppHandle,
        terminal_id: String,
        cwd: PathBuf,
        writable_globs: Vec<String>,
    ) -> Result<(), String> {
        let globs = if writable_globs.is_empty() {
            default_writable_globs()
        } else {
            writable_globs
        };
        let callback_app = app.clone();
        let callback = std::sync::Arc::new(move |batch: FsChangeBatch| {
            let app = callback_app.clone();
            tauri::async_runtime::spawn(async move {
                let service = app.state::<OrchestrationService>();
                service.handle_filesystem_batch(&app, batch).await;
            });
        });
        app.state::<WatcherService>()
            .watch(terminal_id, cwd, globs, callback)
    }

    async fn handle_domain_blocked(&self, app: &AppHandle, event: DomainBlockedEvent) {
        let store = app.state::<Store>();
        let run_id = self.inner.lock().ok().and_then(|inner| {
            inner.runs.iter().find_map(|(run_id, run)| {
                (run.active_terminal_id.as_deref() == Some(event.terminal_id.as_str()))
                    .then(|| run_id.clone())
            })
        });
        let payload = serde_json::to_value(&event).unwrap_or_default();
        let _ = store
            .append_event(
                run_id.as_deref(),
                "security.domain_blocked",
                payload.clone(),
            )
            .await;
        let _ = app.emit("orq://security", &event);
        // Só um run ativo pode ser pausado; um terminal iniciado manualmente
        // (fora de um run) já teve a conexão recusada pelo proxy — o
        // bloqueio em si já aconteceu, isto só decide se também pausa a
        // orquestração, mesmo padrão de `handle_filesystem_batch`.
        if let Some(run_id) = run_id {
            let _ = self.pause_run(app, &store, &run_id, false).await;
        }
    }

    async fn handle_filesystem_batch(&self, app: &AppHandle, batch: FsChangeBatch) {
        if let Ok(mut inner) = self.inner.lock() {
            let _ = inner
                .registry
                .filesystem_activity(&batch.terminal_id, Instant::now());
        }
        let run_id = self.inner.lock().ok().and_then(|inner| {
            inner.runs.iter().find_map(|(run_id, run)| {
                (run.active_terminal_id.as_deref() == Some(batch.terminal_id.as_str()))
                    .then(|| run_id.clone())
            })
        });
        let store = app.state::<Store>();
        let Some(run_id) = run_id else {
            // Terminal iniciado manualmente (fora de um run orquestrado) —
            // sem run pra pausar, mas ainda registra e reage: essa era a
            // lacuna que fazia um terminal manual escrever fora do escopo em
            // silêncio total. Camada "detectar + encerrar" (mais fraca que o
            // jail Seatbelt de macOS, que impede a escrita de verdade): não
            // há snapshot-sombra pra reverter aqui (só passos orquestrados
            // tiram snapshot antes/depois, ver `VcsService::snapshot_before`)
            // — a resposta possível é registrar o evento, avisar a UI e
            // encerrar o processo antes que ele escreva mais.
            if batch.outside_scope {
                let payload = serde_json::to_value(&batch).unwrap_or_default();
                let _ = store
                    .append_event(None, "security.write_scope_violation", payload)
                    .await;
                let _ = app.emit("orq://security", &batch);
                let _ = app.state::<DaemonService>().kill(batch.terminal_id.clone());
            }
            return;
        };
        let payload = serde_json::to_value(&batch).unwrap_or_default();
        let _ = store
            .append_event(Some(&run_id), "filesystem.changed", payload)
            .await;
        let _ = app.emit("orq://fs", &batch);
        if batch.outside_scope {
            let _ = store
                .append_event(
                    Some(&run_id),
                    "security.write_scope_violation",
                    serde_json::to_value(&batch).unwrap_or_default(),
                )
                .await;
            let _ = self.pause_run(app, &store, &run_id, false).await;
        }
    }

    pub async fn pause_run(
        &self,
        app: &AppHandle,
        store: &Store,
        run_id: &str,
        human_control: bool,
    ) -> Result<(), String> {
        let terminal_id = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(run_id)
                .ok_or("run ativo não encontrado")?;
            managed.paused = true;
            managed.active_terminal_id.clone()
        };
        if let Some(ref terminal_id) = terminal_id {
            self.inner
                .lock()
                .map_err(display)?
                .registry
                .pause(terminal_id);
        }
        store
            .set_run_status(run_id, "paused")
            .await
            .map_err(display)?;
        if human_control {
            store
                .append_event(
                    Some(run_id),
                    "run.human_control_taken",
                    serde_json::json!({ "terminalId": terminal_id }),
                )
                .await
                .map_err(display)?;
        }
        let _ = app.emit(
            "orq://run",
            serde_json::json!({
                "runId": run_id,
                "status": "paused",
                "humanControl": human_control,
            }),
        );
        Ok(())
    }

    pub async fn resume_run(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        run_id: &str,
    ) -> Result<(), String> {
        let (terminal_id, has_active) = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(run_id)
                .ok_or("run ativo não encontrado")?;
            managed.paused = false;
            (
                managed.active_terminal_id.clone(),
                managed.sequential.has_active_step(),
            )
        };
        if let Some(terminal_id) = terminal_id {
            self.inner
                .lock()
                .map_err(display)?
                .registry
                .resume(&terminal_id, Instant::now());
        }
        store
            .set_run_status(run_id, "running")
            .await
            .map_err(display)?;
        let step = if has_active {
            None
        } else {
            self.launch_next(app, store, daemon, vcs, run_id, true)
                .await?
        };
        self.ensure_ticker(app.clone());
        let _ = app.emit(
            "orq://run",
            serde_json::json!({ "runId": run_id, "status": "running", "step": step }),
        );
        Ok(())
    }

    pub async fn abort_run(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        run_id: &str,
    ) -> Result<(), String> {
        let managed = self
            .inner
            .lock()
            .map_err(display)?
            .runs
            .remove(run_id)
            .ok_or("run ativo não encontrado")?;
        if let Some(terminal_id) = &managed.active_terminal_id {
            app.state::<WatcherService>().stop(terminal_id);
            self.inner
                .lock()
                .map_err(display)?
                .registry
                .remove(terminal_id);
            let _ = daemon.kill(terminal_id.clone());
        }
        if let Some(step_id) = managed.active_step_id {
            let duration = Instant::now().saturating_duration_since(managed.active_started_at);
            store
                .complete_step(
                    &step_id,
                    false,
                    duration.as_millis().try_into().unwrap_or(u64::MAX),
                    false,
                )
                .await
                .map_err(display)?;
        }
        store
            .set_run_status(run_id, "aborted")
            .await
            .map_err(display)?;
        let _ = app.emit(
            "orq://run",
            serde_json::json!({ "runId": run_id, "status": "aborted" }),
        );
        Ok(())
    }

    pub fn handle_daemon_event(&self, app: AppHandle, event: DaemonEvent) {
        let completion = self
            .inner
            .lock()
            .ok()
            .and_then(|mut inner| {
                inner
                    .registry
                    .handle_daemon_event(&event, Instant::now())
                    .ok()
            })
            .flatten();
        if let Some(completion) = completion {
            tauri::async_runtime::spawn(async move {
                let service = app.state::<OrchestrationService>();
                let store = app.state::<Store>();
                let daemon = app.state::<DaemonService>();
                let vcs = app.state::<VcsService>();
                let _ = service
                    .finish_step(&app, &store, &daemon, &vcs, completion)
                    .await;
            });
        }
    }

    fn ensure_ticker(&self, app: AppHandle) {
        if self
            .ticker_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let service = app.state::<OrchestrationService>();
                let completions = service
                    .inner
                    .lock()
                    .ok()
                    .and_then(|mut inner| inner.registry.tick(Instant::now()).ok())
                    .unwrap_or_default();
                for completion in completions {
                    let store = app.state::<Store>();
                    let daemon = app.state::<DaemonService>();
                    let vcs = app.state::<VcsService>();
                    let _ = service
                        .finish_step(&app, &store, &daemon, &vcs, completion)
                        .await;
                }
                let waiting_runs = service
                    .inner
                    .lock()
                    .map(|inner| {
                        inner
                            .runs
                            .iter()
                            .filter(|(_, run)| !run.sequential.has_active_step())
                            .filter(|(_, run)| !run.paused)
                            .map(|(id, _)| id.clone())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                for run_id in waiting_runs {
                    let store = app.state::<Store>();
                    let daemon = app.state::<DaemonService>();
                    let vcs = app.state::<VcsService>();
                    if let Ok(Some(step)) = service
                        .launch_next(&app, &store, &daemon, &vcs, &run_id, false)
                        .await
                    {
                        let _ = app.emit(
                            "orq://run",
                            serde_json::json!({ "runId": run_id, "status": "running", "step": step }),
                        );
                    }
                }
                let has_runs = service
                    .inner
                    .lock()
                    .map(|inner| !inner.runs.is_empty())
                    .unwrap_or(false);
                if !has_runs {
                    service.ticker_running.store(false, Ordering::Release);
                    // Fecha a corrida em que um Run foi inserido entre a
                    // observação e o reset do flag.
                    let restarted = service
                        .inner
                        .lock()
                        .map(|inner| !inner.runs.is_empty())
                        .unwrap_or(false);
                    if restarted {
                        service.ensure_ticker(app.clone());
                    }
                    break;
                }
            }
        });
    }

    async fn finish_step(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        completion: StepCompletion,
    ) -> Result<(), String> {
        // A conclusão do plano (avançar o cursor ou relançar o mesmo leg
        // como correção) só é decidida depois do veredito do supervisor
        // (5.6); até lá `SequentialRun` continua com o passo marcado como
        // ativo, então só liberamos aqui o estado que não depende disso.
        let (duration_ms, cwd, step_index, node_label, prepared) = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(&completion.run_id)
                .ok_or("run da conclusão não está ativo")?;
            let duration = Instant::now().saturating_duration_since(managed.active_started_at);
            let cwd = managed.active_cwd.take();
            let step_index = managed.active_step_index.take();
            let prepared = managed
                .active_edge_id
                .take()
                .and_then(|edge_id| managed.prepared.get(&edge_id).cloned());
            let node_label = managed
                .node_labels
                .get(&completion.node_id)
                .cloned()
                .unwrap_or_else(|| completion.node_id.clone());
            managed.active_step_id = None;
            managed.active_terminal_id = None;
            (
                duration.as_millis().try_into().unwrap_or(u64::MAX),
                cwd,
                step_index,
                node_label,
                prepared,
            )
        };

        // Dá tempo ao lote pendente do watcher (debounce de 300 ms) de
        // estabilizar antes de parar a observação e congelar o snapshot
        // posterior; evita capturar um estado de disco ainda em trânsito.
        tokio::time::sleep(Duration::from_millis(WATCHER_STABILIZE_MS)).await;
        app.state::<WatcherService>().stop(&completion.terminal_id);

        let succeeded = completion.result.succeeded().unwrap_or(true);

        let snapshot_result = match (cwd, step_index) {
            (Some(cwd), Some(step_index)) => {
                let trailers = StepTrailers {
                    run_id: completion.run_id.clone(),
                    step_index,
                    node_id: completion.node_id.clone(),
                    node_label,
                    verdict: None,
                };
                vcs.snapshot_after(std::path::Path::new(&cwd), trailers)
                    .await
                    .map_err(|error| error.to_string())
            }
            _ => Err("cwd ou índice do passo ausente no estado do run".to_owned()),
        };
        match snapshot_result {
            Ok(outcome) => {
                store
                    .set_step_snapshot_after(&completion.step_id, &outcome.sha)
                    .await
                    .map_err(display)?;
            }
            Err(error) => {
                return Err(self
                    .fail_snapshot(
                        app,
                        store,
                        &completion.run_id,
                        &completion.step_id,
                        "after",
                        duration_ms,
                        completion.result.inferred,
                        &error,
                    )
                    .await?);
            }
        }

        store
            .complete_step(
                &completion.step_id,
                succeeded,
                duration_ms,
                completion.result.inferred,
            )
            .await
            .map_err(display)?;

        if !succeeded {
            // Falha técnica (exit code != 0): nunca chega ao supervisor,
            // que avalia qualidade de um resultado, não se o processo
            // rodou. Comportamento inalterado desde antes da 5.6.
            store
                .set_run_status(&completion.run_id, "failed")
                .await
                .map_err(display)?;
            self.inner
                .lock()
                .map_err(display)?
                .runs
                .remove(&completion.run_id);
            let _ = app.emit(
                "orq://run",
                serde_json::json!({ "runId": completion.run_id, "status": "failed" }),
            );
            return Ok(());
        }

        // Só é `String::default()` (vazio) se `prepared` for `None`, o que já
        // faz `supervisor_config` ser `None` logo abaixo — nesse caso
        // `edge_id` nunca chega a ser usado por `apply_correction`/
        // `escalate_step`, só por `advance_after_approval` (onde serve
        // apenas para limpar uma entrada de `step_corrections` que não
        // existiria de qualquer forma).
        let edge_id = prepared
            .as_ref()
            .map(|step| step.edge_id.clone())
            .unwrap_or_default();
        let supervisor_config = prepared.as_ref().and_then(|step| step.supervisor.clone());
        let Some(supervisor_config) = supervisor_config else {
            // Sem supervisor configurado para este passo: aprovação
            // implícita, o comportamento anterior à 5.6.
            return self
                .advance_after_approval(app, store, daemon, vcs, &completion, &edge_id)
                .await;
        };

        let (evidence_package, outcome) = match self
            .evaluate_step(store, vcs, &completion.step_id, &supervisor_config)
            .await
        {
            Ok(result) => result,
            Err(error) => {
                // Nunca assume aprovação silenciosa quando o supervisor
                // falha em produzir um veredito utilizável: pausa e
                // exige intervenção, igual a uma falha de snapshot.
                let _ = store
                    .append_event(
                        Some(&completion.run_id),
                        "supervisor.call_failed",
                        serde_json::json!({
                            "stepId": completion.step_id,
                            "error": error,
                        }),
                    )
                    .await;
                store
                    .set_run_status(&completion.run_id, "paused")
                    .await
                    .map_err(display)?;
                let _ = app.emit(
                    "orq://run",
                    serde_json::json!({ "runId": completion.run_id, "status": "paused" }),
                );
                return Err(format!(
                    "falha ao chamar o supervisor; run pausado: {error}"
                ));
            }
        };
        store
            .record_supervisor_verdict(
                &completion.step_id,
                &serde_json::to_string(&outcome.verdict).map_err(display)?,
                &serde_json::to_string(&evidence_package).map_err(display)?,
                verdict_status(&outcome.verdict),
            )
            .await
            .map_err(display)?;
        store
            .append_event(
                Some(&completion.run_id),
                "supervisor.verdict_recorded",
                serde_json::json!({
                    "stepId": completion.step_id,
                    "verdict": outcome.verdict,
                    "attempts": outcome.attempts,
                }),
            )
            .await
            .map_err(display)?;

        match outcome.verdict {
            SupervisorVerdict::Approve { .. } => {
                self.advance_after_approval(app, store, daemon, vcs, &completion, &edge_id)
                    .await
            }
            SupervisorVerdict::RequestChanges {
                correction_instructions,
                ..
            } => {
                let original_prompt = prepared.map(|step| step.prompt).unwrap_or_default();
                self.apply_correction(
                    app,
                    store,
                    daemon,
                    vcs,
                    &completion,
                    &edge_id,
                    &original_prompt,
                    &correction_instructions,
                )
                .await
            }
            SupervisorVerdict::Escalate {
                escalation_reason, ..
            } => {
                self.escalate_step(app, store, &completion, &edge_id, &escalation_reason)
                    .await
            }
        }
    }

    /// Avança o cursor do plano após aprovação (explícita do supervisor, ou
    /// implícita quando o passo não tem supervisor configurado) e lança o
    /// próximo passo elegível, se houver.
    async fn advance_after_approval(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        completion: &StepCompletion,
        edge_id: &str,
    ) -> Result<(), String> {
        let (done, wrapped_cycle) = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(&completion.run_id)
                .ok_or("run ativo não encontrado")?;
            let done = managed
                .sequential
                .accept_completion(completion)
                .map_err(display)?;
            // Uma futura volta de `Loop` pelo mesmo leg começa o contador de
            // correções por etapa (5.7) do zero.
            managed.step_corrections.remove(edge_id);
            let wrapped_cycle = !done && managed.sequential.cursor() == 0;
            if wrapped_cycle {
                managed.scheduler.reset_cycle();
            } else {
                managed
                    .scheduler
                    .record_agent_completion(completion.node_id.clone());
            }
            (done, wrapped_cycle)
        };
        if done {
            store
                .set_run_status(&completion.run_id, "done")
                .await
                .map_err(display)?;
            self.inner
                .lock()
                .map_err(display)?
                .runs
                .remove(&completion.run_id);
            let _ = app.emit(
                "orq://run",
                serde_json::json!({ "runId": completion.run_id, "status": "done" }),
            );
            return Ok(());
        }
        let next = self
            .launch_next(app, store, daemon, vcs, &completion.run_id, wrapped_cycle)
            .await?;
        if next.is_none() {
            let waits_for_manual = {
                let inner = self.inner.lock().map_err(display)?;
                let managed = inner
                    .runs
                    .get(&completion.run_id)
                    .ok_or("run ativo não encontrado")?;
                managed
                    .sequential
                    .next_leg(Instant::now())
                    .map_err(display)?
                    .and_then(|leg| managed.prepared.get(&leg.edge_id))
                    .is_some_and(|step| matches!(step.trigger, PromptTrigger::Manual))
            };
            if waits_for_manual {
                store
                    .set_run_status(&completion.run_id, "awaiting_human")
                    .await
                    .map_err(display)?;
                let _ = app.emit(
                    "orq://run",
                    serde_json::json!({ "runId": completion.run_id, "status": "awaiting_human" }),
                );
            }
            return Ok(());
        }
        let _ = app.emit(
            "orq://run",
            serde_json::json!({ "runId": completion.run_id, "status": "running", "step": next }),
        );
        Ok(())
    }

    /// Monta o pacote de evidências do passo já concluído e chama o
    /// supervisor headless (5.3/5.4/5.5) com ele. Devolve o pacote junto
    /// com o veredito para o chamador poder congelá-lo tal como foi visto
    /// (6.4) — reconstruí-lo depois poderia divergir se os comandos de
    /// verificação forem re-executados.
    async fn evaluate_step(
        &self,
        store: &Store,
        vcs: &VcsService,
        step_id: &str,
        config: &SupervisorStepConfig,
    ) -> Result<(EvidencePackage, supervisor::SupervisorOutcome), String> {
        let package = evidence::build_evidence_package(
            store,
            vcs,
            step_id,
            EvidenceLimits::default(),
            &config.verification_commands,
        )
        .await
        .map_err(display)?;
        let cwd = store
            .get_node_cwd(&package.node_id)
            .await
            .map_err(display)?
            .ok_or_else(|| format!("cwd do nó {} não encontrado", package.node_id))?;
        let prompt = supervisor::build_prompt(&package);
        let call = SupervisorCall {
            program: config.program.clone(),
            args: config.args.clone(),
        };
        let outcome = supervisor::call_supervisor(
            &call,
            std::path::Path::new(&cwd),
            &prompt,
            SupervisorLimits::default(),
        )
        .await
        .map_err(display)?;
        Ok((package, outcome))
    }

    /// Aplica um veredito `request_changes`: sob dois orçamentos
    /// independentes — quantas correções essa etapa específica já recebeu
    /// (5.7, `ManagedRun::step_corrections`) e quantas o run já gastou no
    /// total (4.4/budget.rs, ADR-025) — relança o mesmo leg com um prompt de
    /// correção sem avançar o cursor do plano; no limite de qualquer um dos
    /// dois, escala para o humano em vez de corrigir para sempre — o
    /// critério de aceite nº4 da spec.
    async fn apply_correction(
        &self,
        app: &AppHandle,
        store: &Store,
        daemon: &DaemonService,
        vcs: &VcsService,
        completion: &StepCompletion,
        edge_id: &str,
        original_prompt: &str,
        correction_instructions: &str,
    ) -> Result<(), String> {
        let (step_corrections, step_limit, run_budget_reason) = {
            let inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get(&completion.run_id)
                .ok_or("run ativo não encontrado")?;
            (
                managed.step_corrections.get(edge_id).copied().unwrap_or(0),
                managed.budget.max_corrections,
                managed.sequential.before_correction(Instant::now()),
            )
        };
        // O limite por etapa (5.7) é checado antes do orçamento global: é o
        // sinal mais específico ("este agente está preso nesta tarefa") e
        // produz uma mensagem de escalonamento mais acionável para o humano.
        if step_corrections >= step_limit {
            return self
                .escalate_step(
                    app,
                    store,
                    completion,
                    edge_id,
                    &format!(
                        "limite de correções desta etapa atingido ({step_corrections}/{step_limit})"
                    ),
                )
                .await;
        }
        if let Some(reason) = run_budget_reason {
            return self
                .escalate_step(
                    app,
                    store,
                    completion,
                    edge_id,
                    &format!("limite de correções do run atingido ({reason:?})"),
                )
                .await;
        }
        let step_corrections = {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(&completion.run_id)
                .ok_or("run ativo não encontrado")?;
            managed
                .sequential
                .retry_active_step(completion)
                .map_err(display)?;
            managed.sequential.record_correction();
            let count = managed
                .step_corrections
                .entry(edge_id.to_owned())
                .or_insert(0);
            *count += 1;
            *count
        };
        store
            .append_event(
                Some(&completion.run_id),
                "supervisor.correction_requested",
                serde_json::json!({
                    "stepId": completion.step_id,
                    "edgeId": edge_id,
                    "correctionInstructions": correction_instructions,
                    "stepCorrectionCount": step_corrections,
                    "stepCorrectionLimit": step_limit,
                }),
            )
            .await
            .map_err(display)?;
        let correction_prompt = build_correction_prompt(original_prompt, correction_instructions);
        let next = self
            .launch_correction(
                app,
                store,
                daemon,
                vcs,
                &completion.run_id,
                correction_prompt,
            )
            .await?;
        let Some(next) = next else {
            return Err(
                "falha ao relançar o passo com a correção do supervisor: nenhum passo lançado"
                    .to_owned(),
            );
        };
        let _ = app.emit(
            "orq://run",
            serde_json::json!({ "runId": completion.run_id, "status": "running", "step": next }),
        );
        Ok(())
    }

    /// Pausa o run para intervenção humana: veredito `escalate` explícito
    /// do supervisor, ou correção forçada pelo orçamento (por etapa ou do
    /// run) esgotado. Libera o passo ativo sem avançar o cursor, para que um
    /// humano possa retomar no mesmo ponto depois de agir.
    async fn escalate_step(
        &self,
        app: &AppHandle,
        store: &Store,
        completion: &StepCompletion,
        edge_id: &str,
        reason: &str,
    ) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().map_err(display)?;
            let managed = inner
                .runs
                .get_mut(&completion.run_id)
                .ok_or("run ativo não encontrado")?;
            managed
                .sequential
                .retry_active_step(completion)
                .map_err(display)?;
        }
        store
            .append_event(
                Some(&completion.run_id),
                "supervisor.escalated",
                serde_json::json!({
                    "stepId": completion.step_id,
                    "edgeId": edge_id,
                    "reason": reason,
                }),
            )
            .await
            .map_err(display)?;
        store
            .set_run_status(&completion.run_id, "awaiting_human")
            .await
            .map_err(display)?;
        let _ = app.emit(
            "orq://run",
            serde_json::json!({
                "runId": completion.run_id,
                "status": "awaiting_human",
                "reason": reason,
            }),
        );
        Ok(())
    }
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn default_writable_globs() -> Vec<String> {
    vec!["**/*".to_owned()]
}

/// `passed` para aprovação; `needs_fix` para os outros dois vereditos — o
/// passo terminou de executar, mas seu resultado não é a palavra final.
fn verdict_status(verdict: &SupervisorVerdict) -> &'static str {
    match verdict {
        SupervisorVerdict::Approve { .. } => "passed",
        SupervisorVerdict::RequestChanges { .. } | SupervisorVerdict::Escalate { .. } => {
            "needs_fix"
        }
    }
}

/// Usa o prompt original do nó como contexto fixo em toda correção, em vez
/// de encadear correções sobre correções: o histórico completo já fica no
/// event log e no transcript, então o próximo prompt do agente não precisa
/// carregá-lo para não crescer sem limite a cada rodada.
fn build_correction_prompt(original_prompt: &str, correction_instructions: &str) -> String {
    format!(
        "O supervisor revisou o resultado do seu último passo e pediu uma correção antes de \
         prosseguir.\n\nInstrução do supervisor:\n{correction_instructions}\n\nPrompt original \
         deste passo, para contexto:\n{original_prompt}"
    )
}
