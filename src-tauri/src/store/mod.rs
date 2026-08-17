use std::{path::Path, str::FromStr};

use sqlx::{
    Row, SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteRow},
};
use uuid::Uuid;

use crate::{
    domain::{
        CanvasLayout, EventEnvelope, FlowSummary, HistoryEntry, RunRecord, StepRecord, SystemStatus,
    },
    orchestrator::RunBudget,
};

/// Colunas de `steps` compartilhadas por `get_step`/`list_run_steps`/
/// `list_node_steps` (6.1): cada uma só acrescenta seu próprio `WHERE`/
/// `ORDER BY`, para não repetir a lista de colunas em três lugares.
const STEP_SELECT_SQL: &str = "SELECT id, run_id, node_id, step_index, prompt_sent, \
     transcript_path, status, duration_ms, inferred_completion, snapshot_before, \
     snapshot_after, supervisor_verdict_json, supervisor_evidence_json FROM steps";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("payload is not valid JSON: {0}")]
    InvalidPayload(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .synchronous(sqlx::sqlite::SqliteSynchronous::Normal);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;
        sqlx::migrate!().run(&pool).await?;
        Ok(Self { pool })
    }

    #[cfg(test)]
    async fn in_memory() -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?
            .foreign_keys(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Memory);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        sqlx::migrate!().run(&pool).await?;
        Ok(Self { pool })
    }

    pub async fn append_event(
        &self,
        run_id: Option<&str>,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<EventEnvelope, StoreError> {
        let mut transaction = self.pool.begin().await?;
        let event_id = Uuid::now_v7().to_string();
        let payload_json = serde_json::to_string(&payload)?;
        let row = sqlx::query(
            "INSERT INTO events (id, run_id, sequence, kind, payload_json)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(sequence), 0) + 1 FROM events WHERE run_id IS ?2), ?3, ?4)
             RETURNING sequence, occurred_at",
        )
        .bind(&event_id)
        .bind(run_id)
        .bind(kind)
        .bind(payload_json)
        .fetch_one(&mut *transaction)
        .await?;
        let sequence: i64 = row.try_get("sequence")?;
        let occurred_at: String = row.try_get("occurred_at")?;
        transaction.commit().await?;
        Ok(EventEnvelope {
            event_id,
            run_id: run_id.map(ToOwned::to_owned),
            sequence,
            kind: kind.to_owned(),
            payload,
            occurred_at,
        })
    }

    pub async fn create_run(
        &self,
        flow_id: &str,
        budget: RunBudget,
    ) -> Result<RunRecord, StoreError> {
        let run_id = Uuid::now_v7().to_string();
        let budget_json = serde_json::to_string(&budget)?;
        let mut transaction = self.pool.begin().await?;
        let row = sqlx::query(
            "INSERT INTO runs (id, flow_id, status, started_at, budget_json)
             VALUES (?1, ?2, 'running', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?3)
             RETURNING started_at",
        )
        .bind(&run_id)
        .bind(flow_id)
        .bind(budget_json)
        .fetch_one(&mut *transaction)
        .await?;
        insert_run_event(
            &mut transaction,
            &run_id,
            "run.started",
            serde_json::json!({ "flowId": flow_id, "budget": budget }),
        )
        .await?;
        transaction.commit().await?;
        Ok(RunRecord {
            id: run_id,
            flow_id: flow_id.to_owned(),
            status: "running".into(),
            started_at: row.try_get("started_at")?,
            finished_at: None,
            budget,
        })
    }

    pub async fn create_step(
        &self,
        run_id: &str,
        node_id: &str,
        index: u32,
        prompt_sent: &str,
        transcript_path: Option<&str>,
    ) -> Result<StepRecord, StoreError> {
        let step_id = Uuid::now_v7().to_string();
        let mut transaction = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO steps
             (id, run_id, node_id, step_index, prompt_sent, transcript_path, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running')",
        )
        .bind(&step_id)
        .bind(run_id)
        .bind(node_id)
        .bind(i64::from(index))
        .bind(prompt_sent)
        .bind(transcript_path)
        .execute(&mut *transaction)
        .await?;
        insert_run_event(
            &mut transaction,
            run_id,
            "step.started",
            serde_json::json!({
                "stepId": &step_id,
                "nodeId": node_id,
                "index": index,
                "promptSent": prompt_sent,
                "transcriptPath": transcript_path,
            }),
        )
        .await?;
        transaction.commit().await?;
        Ok(StepRecord {
            id: step_id,
            run_id: run_id.to_owned(),
            node_id: node_id.to_owned(),
            index,
            prompt_sent: prompt_sent.to_owned(),
            transcript_path: transcript_path.map(ToOwned::to_owned),
            status: "running".into(),
            duration_ms: 0,
            inferred_completion: false,
            snapshot_before: None,
            snapshot_after: None,
            supervisor_verdict_json: None,
            supervisor_evidence_json: None,
        })
    }

    /// Persiste o SHA do snapshot-sombra criado imediatamente antes da
    /// injeção do prompt do passo. Falha em criar o snapshot nunca chega
    /// aqui: o chamador pausa o run antes de tentar persistir qualquer SHA.
    pub async fn set_step_snapshot_before(
        &self,
        step_id: &str,
        sha: &str,
    ) -> Result<(), StoreError> {
        sqlx::query("UPDATE steps SET snapshot_before = ?2 WHERE id = ?1")
            .bind(step_id)
            .bind(sha)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Persiste o SHA do snapshot-sombra criado após a conclusão observada
    /// do passo, já com o lote pendente do watcher estabilizado.
    pub async fn set_step_snapshot_after(
        &self,
        step_id: &str,
        sha: &str,
    ) -> Result<(), StoreError> {
        sqlx::query("UPDATE steps SET snapshot_after = ?2 WHERE id = ?1")
            .bind(step_id)
            .bind(sha)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Lê o estado persistido de um Step, incluindo os SHAs de snapshot
    /// quando já foram gravados. Base para o montador de evidências da 5.3.
    pub async fn get_step(&self, step_id: &str) -> Result<StepRecord, StoreError> {
        let row = sqlx::query(&format!("{STEP_SELECT_SQL} WHERE id = ?1"))
            .bind(step_id)
            .fetch_one(&self.pool)
            .await?;
        step_record_from_row(&row)
    }

    /// Passos de um run, na ordem em que o plano os executou. Base para a
    /// timeline de histórico por run (6.2) — nenhuma tela reconstrói essa
    /// ordem a partir do event log, os dois só ficam correlacionados pelos
    /// mesmos IDs (contrato de atribuição do histórico, Fase 6 do Plano).
    pub async fn list_run_steps(&self, run_id: &str) -> Result<Vec<StepRecord>, StoreError> {
        let rows = sqlx::query(&format!(
            "{STEP_SELECT_SQL} WHERE run_id = ?1 ORDER BY step_index ASC"
        ))
        .bind(run_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(step_record_from_row).collect()
    }

    /// Passos atribuídos a um nó (agente), do mais recente para o mais
    /// antigo, atravessando runs diferentes. Base para a aba Histórico do
    /// inspector (6.2a). `step_index` só é comparável dentro do mesmo run,
    /// então a ordem usa a ordem de inserção (`rowid`) em vez dele.
    pub async fn list_node_steps(&self, node_id: &str) -> Result<Vec<StepRecord>, StoreError> {
        let rows = sqlx::query(&format!(
            "{STEP_SELECT_SQL} WHERE node_id = ?1 ORDER BY rowid DESC"
        ))
        .bind(node_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(step_record_from_row).collect()
    }

    /// Todos os passos de todos os fluxos, mais recente primeiro — a fonte
    /// do botão global Histórico (6.2), que precisa atravessar fluxos, algo
    /// que nem `list_run_steps` nem `list_node_steps` fazem sozinhos. Cada
    /// linha já vem com o nome do fluxo e o status/horário do run, para a UI
    /// não precisar de uma segunda consulta por linha; filtro por
    /// fluxo/run/agente/data/arquivo é responsabilidade da tela (nenhum
    /// deles reduz o volume o bastante hoje para justificar parâmetros de
    /// filtro no SQL, ADR-029). `node_label` usa `LEFT JOIN` porque nada
    /// impede, em tese, que o nó associado não exista mais.
    pub async fn list_history_entries(&self) -> Result<Vec<HistoryEntry>, StoreError> {
        let rows = sqlx::query(
            "SELECT s.id AS step_id, s.run_id, r.flow_id, f.name AS flow_name, s.node_id, \
             COALESCE(n.label, s.node_id) AS node_label, s.step_index, s.status, \
             s.prompt_sent, s.duration_ms, s.inferred_completion, s.snapshot_before, \
             s.snapshot_after, s.supervisor_verdict_json, s.supervisor_evidence_json, \
             r.status AS run_status, r.started_at AS run_started_at \
             FROM steps s \
             JOIN runs r ON r.id = s.run_id \
             JOIN flows f ON f.id = r.flow_id \
             LEFT JOIN nodes n ON n.id = s.node_id \
             ORDER BY s.rowid DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(HistoryEntry {
                    step_id: row.try_get("step_id")?,
                    run_id: row.try_get("run_id")?,
                    flow_id: row.try_get("flow_id")?,
                    flow_name: row.try_get("flow_name")?,
                    node_id: row.try_get("node_id")?,
                    node_label: row.try_get("node_label")?,
                    index: row.try_get::<i64, _>("step_index")? as u32,
                    status: row.try_get("status")?,
                    prompt_sent: row.try_get("prompt_sent")?,
                    duration_ms: row.try_get::<i64, _>("duration_ms")? as u64,
                    inferred_completion: row.try_get("inferred_completion")?,
                    snapshot_before: row.try_get("snapshot_before")?,
                    snapshot_after: row.try_get("snapshot_after")?,
                    supervisor_verdict_json: row.try_get("supervisor_verdict_json")?,
                    supervisor_evidence_json: row.try_get("supervisor_evidence_json")?,
                    run_status: row.try_get("run_status")?,
                    run_started_at: row.try_get("run_started_at")?,
                })
            })
            .collect()
    }

    /// Persiste o veredito do supervisor (5.5) e o pacote de evidências
    /// (5.3/5.4) que o produziu (6.4) para o passo, e ajusta seu `status`:
    /// aplicar o veredito (5.6) é responsabilidade do chamador, que já
    /// decidiu avançar/corrigir/escalar antes de chamar isto. `evidence_json`
    /// fica congelado como foi visto na hora — reconstruí-lo depois poderia
    /// divergir se comandos de verificação forem re-executados.
    pub async fn record_supervisor_verdict(
        &self,
        step_id: &str,
        verdict_json: &str,
        evidence_json: &str,
        status: &str,
    ) -> Result<(), StoreError> {
        let mut transaction = self.pool.begin().await?;
        let run_id: String = sqlx::query_scalar("SELECT run_id FROM steps WHERE id = ?1")
            .bind(step_id)
            .fetch_one(&mut *transaction)
            .await?;
        sqlx::query(
            "UPDATE steps SET supervisor_verdict_json = ?2, supervisor_evidence_json = ?3, \
             status = ?4 WHERE id = ?1",
        )
        .bind(step_id)
        .bind(verdict_json)
        .bind(evidence_json)
        .bind(status)
        .execute(&mut *transaction)
        .await?;
        insert_run_event(
            &mut transaction,
            &run_id,
            "step.supervisor_verdict_set",
            serde_json::json!({ "stepId": step_id, "status": status }),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Rótulo do nó persistido no documento do fluxo, usado para compor os
    /// trailers do snapshot-sombra e o pacote de evidências.
    pub async fn get_node_label(&self, node_id: &str) -> Result<Option<String>, StoreError> {
        let label: Option<String> = sqlx::query_scalar("SELECT label FROM nodes WHERE id = ?1")
            .bind(node_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(label)
    }

    /// `cwd` persistido no `config_json` do nó, usado pelo montador de
    /// evidências para reabrir o mesmo workspace do repositório-sombra sem
    /// exigir que o chamador já o conheça.
    pub async fn get_node_cwd(&self, node_id: &str) -> Result<Option<String>, StoreError> {
        let config_json: Option<String> =
            sqlx::query_scalar("SELECT config_json FROM nodes WHERE id = ?1")
                .bind(node_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some(config_json) = config_json else {
            return Ok(None);
        };
        #[derive(serde::Deserialize)]
        struct NodeCwd {
            #[serde(default)]
            cwd: String,
        }
        let parsed: NodeCwd = serde_json::from_str(&config_json)?;
        Ok((!parsed.cwd.is_empty()).then_some(parsed.cwd))
    }

    pub async fn complete_step(
        &self,
        step_id: &str,
        succeeded: bool,
        duration_ms: u64,
        inferred: bool,
    ) -> Result<(), StoreError> {
        let status = if succeeded { "passed" } else { "failed" };
        let mut transaction = self.pool.begin().await?;
        let run_id: String = sqlx::query_scalar("SELECT run_id FROM steps WHERE id = ?1")
            .bind(step_id)
            .fetch_one(&mut *transaction)
            .await?;
        sqlx::query(
            "UPDATE steps SET status = ?2, duration_ms = ?3, inferred_completion = ?4
             WHERE id = ?1 AND status = 'running'",
        )
        .bind(step_id)
        .bind(status)
        .bind(i64::try_from(duration_ms).unwrap_or(i64::MAX))
        .bind(inferred)
        .execute(&mut *transaction)
        .await?;
        insert_run_event(
            &mut transaction,
            &run_id,
            "step.completed",
            serde_json::json!({
                "stepId": step_id,
                "status": status,
                "durationMs": duration_ms,
                "inferredCompletion": inferred,
            }),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn set_run_status(&self, run_id: &str, status: &str) -> Result<(), StoreError> {
        let terminal = matches!(status, "done" | "failed" | "aborted");
        let mut transaction = self.pool.begin().await?;
        sqlx::query(
            "UPDATE runs SET status = ?2,
             finished_at = CASE WHEN ?3 THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') ELSE NULL END
             WHERE id = ?1",
        )
        .bind(run_id)
        .bind(status)
        .bind(terminal)
        .execute(&mut *transaction)
        .await?;
        insert_run_event(
            &mut transaction,
            run_id,
            "run.status_changed",
            serde_json::json!({ "status": status }),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn status(&self) -> Result<SystemStatus, StoreError> {
        let event_count = sqlx::query_scalar("SELECT COUNT(*) FROM events")
            .fetch_one(&self.pool)
            .await?;
        let row = sqlx::query("PRAGMA journal_mode")
            .fetch_one(&self.pool)
            .await?;
        let journal_mode: String = row.try_get(0)?;
        Ok(SystemStatus {
            core: "ready",
            database: "ready",
            journal_mode,
            event_count,
            workspace_dir: crate::workspace::default_workspace()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
        })
    }

    pub async fn load_canvas_layout(
        &self,
        flow_id: &str,
    ) -> Result<Option<CanvasLayout>, StoreError> {
        let definition: Option<String> =
            sqlx::query_scalar("SELECT definition_json FROM flows WHERE id = ?1")
                .bind(flow_id)
                .fetch_optional(&self.pool)
                .await?;
        definition
            .map(|json| serde_json::from_str(&json).map_err(StoreError::from))
            .transpose()
    }

    pub async fn list_flows(&self) -> Result<Vec<FlowSummary>, StoreError> {
        let rows = sqlx::query(
            "SELECT f.id, f.name, f.schema_version, f.updated_at, COUNT(n.id) AS node_count
             FROM flows f LEFT JOIN nodes n ON n.flow_id = f.id
             GROUP BY f.id ORDER BY f.updated_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(FlowSummary {
                    id: row.try_get("id")?,
                    name: row.try_get("name")?,
                    schema_version: u16::try_from(row.try_get::<i64, _>("schema_version")?)
                        .unwrap_or(0),
                    node_count: row.try_get("node_count")?,
                    updated_at: row.try_get("updated_at")?,
                })
            })
            .collect()
    }

    pub async fn create_flow(&self, id: &str, name: &str) -> Result<CanvasLayout, StoreError> {
        let layout = CanvasLayout {
            schema_version: 1,
            flow_id: id.to_owned(),
            viewport: crate::domain::CanvasViewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            edges: vec![],
            nodes: vec![],
        };
        let definition = serde_json::to_string(&layout)?;
        sqlx::query(
            "INSERT INTO flows (id, name, schema_version, definition_json) VALUES (?1, ?2, 1, ?3)",
        )
        .bind(id)
        .bind(name)
        .bind(definition)
        .execute(&self.pool)
        .await?;
        Ok(layout)
    }

    pub async fn rename_flow(&self, id: &str, name: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE flows SET name = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1")
            .bind(id).bind(name).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn active_flow_id(&self) -> Result<String, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key = 'active_flow_id'")
                .fetch_optional(&self.pool)
                .await?
                .unwrap_or_else(|| "default".to_owned()),
        )
    }

    pub async fn set_active_flow_id(&self, id: &str) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO app_settings (key, value) VALUES ('active_flow_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn save_canvas_layout(&self, layout: &CanvasLayout) -> Result<(), StoreError> {
        let mut transaction = self.pool.begin().await?;
        let definition = serde_json::to_string(layout)?;
        sqlx::query(
            "INSERT INTO flows (id, name, schema_version, definition_json)
             VALUES (?1, 'Fluxo principal', ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET schema_version = excluded.schema_version,
             definition_json = excluded.definition_json,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
        )
        .bind(&layout.flow_id)
        .bind(i64::from(layout.schema_version))
        .bind(definition)
        .execute(&mut *transaction)
        .await?;
        sqlx::query("DELETE FROM nodes WHERE flow_id = ?1")
            .bind(&layout.flow_id)
            .execute(&mut *transaction)
            .await?;
        for node in &layout.nodes {
            let config = serde_json::json!({
                "cwd": node.cwd,
                "writableGlobs": node.writable_globs,
                "providerId": node.provider_id,
                "content": node.content,
                "trigger": node.trigger,
                "completion": node.completion,
                "collapsed": node.collapsed,
                "expandedWidth": node.expanded_width,
                "expandedHeight": node.expanded_height,
                "collapsedPositionX": node.collapsed_position_x,
                "collapsedPositionY": node.collapsed_position_y,
                "expansionMode": node.expansion_mode,
                "width": node.width,
                "height": node.height,
            });
            sqlx::query(
                "INSERT INTO nodes (id, flow_id, kind, label, config_json, position_x, position_y)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .bind(&node.id)
            .bind(&layout.flow_id)
            .bind(&node.kind)
            .bind(&node.label)
            .bind(serde_json::to_string(&config)?)
            .bind(node.position_x)
            .bind(node.position_y)
            .execute(&mut *transaction)
            .await?;
        }
        for edge in &layout.edges {
            sqlx::query(
                "INSERT INTO edges (id, flow_id, source_node_id, target_node_id, kind, config_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .bind(&edge.id)
            .bind(&layout.flow_id)
            .bind(&edge.source)
            .bind(&edge.target)
            .bind(&edge.kind)
            .bind(serde_json::to_string(&serde_json::json!({
                "sourceHandle": edge.source_handle,
                "targetHandle": edge.target_handle,
                "directed": edge.directed,
                "direction": edge.direction,
                "executionOrder": edge.execution_order,
            }))?)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

fn step_record_from_row(row: &SqliteRow) -> Result<StepRecord, StoreError> {
    Ok(StepRecord {
        id: row.try_get("id")?,
        run_id: row.try_get("run_id")?,
        node_id: row.try_get("node_id")?,
        index: row.try_get::<i64, _>("step_index")? as u32,
        prompt_sent: row.try_get("prompt_sent")?,
        transcript_path: row.try_get("transcript_path")?,
        status: row.try_get("status")?,
        duration_ms: row.try_get::<i64, _>("duration_ms")? as u64,
        inferred_completion: row.try_get("inferred_completion")?,
        snapshot_before: row.try_get("snapshot_before")?,
        snapshot_after: row.try_get("snapshot_after")?,
        supervisor_verdict_json: row.try_get("supervisor_verdict_json")?,
        supervisor_evidence_json: row.try_get("supervisor_evidence_json")?,
    })
}

async fn insert_run_event(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    run_id: &str,
    kind: &str,
    payload: serde_json::Value,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO events (id, run_id, sequence, kind, payload_json)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(sequence), 0) + 1 FROM events WHERE run_id IS ?2), ?3, ?4)",
    )
    .bind(Uuid::now_v7().to_string())
    .bind(run_id)
    .bind(kind)
    .bind(serde_json::to_string(&payload)?)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn appends_events_with_monotonic_sequences() {
        let store = Store::in_memory().await.unwrap();
        let first = store
            .append_event(Some("run-1"), "run.started", serde_json::json!({}))
            .await
            .unwrap();
        let second = store
            .append_event(
                Some("run-1"),
                "node.preparing",
                serde_json::json!({"nodeId":"a"}),
            )
            .await
            .unwrap();
        assert_eq!((first.sequence, second.sequence), (1, 2));
        assert_eq!(store.status().await.unwrap().event_count, 2);
    }

    #[tokio::test]
    async fn database_rejects_event_mutation() {
        let store = Store::in_memory().await.unwrap();
        let event = store
            .append_event(None, "system.ready", serde_json::json!({}))
            .await
            .unwrap();
        let result = sqlx::query("DELETE FROM events WHERE id = ?1")
            .bind(event.event_id)
            .execute(&store.pool)
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn creates_lists_and_remembers_the_active_flow() {
        let store = Store::in_memory().await.unwrap();
        let created = store.create_flow("flow-2", "Revisão").await.unwrap();
        assert_eq!(created.flow_id, "flow-2");
        store.set_active_flow_id("flow-2").await.unwrap();
        assert_eq!(store.active_flow_id().await.unwrap(), "flow-2");
        let flows = store.list_flows().await.unwrap();
        assert_eq!(flows.len(), 1);
        assert_eq!(
            (&flows[0].id, &flows[0].name, flows[0].node_count),
            (&"flow-2".to_owned(), &"Revisão".to_owned(), 0)
        );
    }

    #[tokio::test]
    async fn persists_run_and_step_lifecycle() {
        let store = Store::in_memory().await.unwrap();
        store.create_flow("flow-run", "Execução").await.unwrap();
        let mut layout = store.load_canvas_layout("flow-run").await.unwrap().unwrap();
        layout.nodes.push(crate::domain::CanvasNodeLayout {
            id: "agent-1".into(),
            kind: "agent".into(),
            label: "Executor".into(),
            cwd: "/tmp".into(),
            writable_globs: vec!["**/*".into()],
            provider_id: "shell".into(),
            content: String::new(),
            trigger: None,
            completion: None,
            collapsed: false,
            expanded_width: 520.0,
            expanded_height: 312.0,
            collapsed_position_x: None,
            collapsed_position_y: None,
            expansion_mode: None,
            jail_enabled: false,
            position_x: 0.0,
            position_y: 0.0,
            width: 520.0,
            height: 312.0,
        });
        store.save_canvas_layout(&layout).await.unwrap();
        let run = store
            .create_run(
                "flow-run",
                RunBudget {
                    max_steps: 10,
                    max_wall_clock_ms: 60_000,
                    max_corrections: 3,
                },
            )
            .await
            .unwrap();
        let step = store
            .create_step(&run.id, "agent-1", 1, "faça", Some("/tmp/transcript"))
            .await
            .unwrap();
        store.complete_step(&step.id, true, 42, true).await.unwrap();
        store.set_run_status(&run.id, "done").await.unwrap();

        let row = sqlx::query("SELECT r.status AS run_status, r.finished_at, s.status AS step_status, s.duration_ms, s.inferred_completion FROM runs r JOIN steps s ON s.run_id = r.id WHERE r.id = ?1")
            .bind(&run.id).fetch_one(&store.pool).await.unwrap();
        assert_eq!(row.try_get::<String, _>("run_status").unwrap(), "done");
        assert!(
            row.try_get::<Option<String>, _>("finished_at")
                .unwrap()
                .is_some()
        );
        assert_eq!(row.try_get::<String, _>("step_status").unwrap(), "passed");
        assert_eq!(row.try_get::<i64, _>("duration_ms").unwrap(), 42);
        assert_eq!(row.try_get::<i64, _>("inferred_completion").unwrap(), 1);
        let event_kinds: Vec<String> =
            sqlx::query_scalar("SELECT kind FROM events WHERE run_id = ?1 ORDER BY sequence")
                .bind(&run.id)
                .fetch_all(&store.pool)
                .await
                .unwrap();
        assert_eq!(
            event_kinds,
            [
                "run.started",
                "step.started",
                "step.completed",
                "run.status_changed"
            ]
        );
    }

    fn agent_node(id: &str) -> crate::domain::CanvasNodeLayout {
        crate::domain::CanvasNodeLayout {
            id: id.into(),
            kind: "agent".into(),
            label: "Executor".into(),
            cwd: "/tmp".into(),
            writable_globs: vec!["**/*".into()],
            provider_id: "shell".into(),
            content: String::new(),
            trigger: None,
            completion: None,
            collapsed: false,
            expanded_width: 520.0,
            expanded_height: 312.0,
            collapsed_position_x: None,
            collapsed_position_y: None,
            expansion_mode: None,
            jail_enabled: false,
            position_x: 0.0,
            position_y: 0.0,
            width: 520.0,
            height: 312.0,
        }
    }

    fn budget() -> RunBudget {
        RunBudget {
            max_steps: 10,
            max_wall_clock_ms: 60_000,
            max_corrections: 3,
        }
    }

    /// Base da timeline de histórico (6.1/6.2/6.2a): `list_run_steps`
    /// preserva a ordem do plano dentro de um run; `list_node_steps`
    /// atravessa runs diferentes do mesmo agente, mais recente primeiro,
    /// e nunca mistura passos de outro agente.
    #[tokio::test]
    async fn lists_steps_by_run_in_plan_order_and_by_node_most_recent_first() {
        let store = Store::in_memory().await.unwrap();
        store
            .create_flow("flow-history", "Histórico")
            .await
            .unwrap();
        let mut layout = store
            .load_canvas_layout("flow-history")
            .await
            .unwrap()
            .unwrap();
        layout.nodes.push(agent_node("agent-1"));
        layout.nodes.push(agent_node("agent-2"));
        store.save_canvas_layout(&layout).await.unwrap();

        let run_a = store.create_run("flow-history", budget()).await.unwrap();
        let step_a1 = store
            .create_step(&run_a.id, "agent-1", 1, "primeiro", None)
            .await
            .unwrap();
        let step_a2 = store
            .create_step(&run_a.id, "agent-2", 2, "segundo", None)
            .await
            .unwrap();

        let run_b = store.create_run("flow-history", budget()).await.unwrap();
        let step_b1 = store
            .create_step(&run_b.id, "agent-1", 1, "terceiro", None)
            .await
            .unwrap();

        let run_a_steps = store.list_run_steps(&run_a.id).await.unwrap();
        assert_eq!(
            run_a_steps.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
            [step_a1.id.clone(), step_a2.id.clone()]
        );

        let agent_1_steps = store.list_node_steps("agent-1").await.unwrap();
        assert_eq!(
            agent_1_steps
                .iter()
                .map(|s| s.id.clone())
                .collect::<Vec<_>>(),
            [step_b1.id.clone(), step_a1.id.clone()],
            "mais recente primeiro, sem passos de agent-2"
        );

        let agent_2_steps = store.list_node_steps("agent-2").await.unwrap();
        assert_eq!(
            agent_2_steps
                .iter()
                .map(|s| s.id.clone())
                .collect::<Vec<_>>(),
            [step_a2.id]
        );
    }

    /// Base do botão global Histórico (6.2): `list_history_entries`
    /// atravessa fluxos diferentes (nem `list_run_steps` nem
    /// `list_node_steps` fazem isso sozinhos) e cada linha já chega com o
    /// nome do fluxo e o status/horário do run, sem exigir uma segunda
    /// consulta por linha.
    #[tokio::test]
    async fn lists_history_entries_across_flows_most_recent_first_with_flow_and_run_context() {
        let store = Store::in_memory().await.unwrap();

        store.create_flow("flow-1", "Primeiro fluxo").await.unwrap();
        let mut layout_1 = store.load_canvas_layout("flow-1").await.unwrap().unwrap();
        layout_1.nodes.push(agent_node("agent-1"));
        store.save_canvas_layout(&layout_1).await.unwrap();
        let run_1 = store.create_run("flow-1", budget()).await.unwrap();
        let step_1 = store
            .create_step(&run_1.id, "agent-1", 1, "primeiro fluxo", None)
            .await
            .unwrap();

        store.create_flow("flow-2", "Segundo fluxo").await.unwrap();
        let mut layout_2 = store.load_canvas_layout("flow-2").await.unwrap().unwrap();
        layout_2.nodes.push(agent_node("agent-2"));
        store.save_canvas_layout(&layout_2).await.unwrap();
        let run_2 = store.create_run("flow-2", budget()).await.unwrap();
        let step_2 = store
            .create_step(&run_2.id, "agent-2", 1, "segundo fluxo", None)
            .await
            .unwrap();

        let entries = store.list_history_entries().await.unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|e| e.step_id.clone())
                .collect::<Vec<_>>(),
            [step_2.id, step_1.id],
            "mais recente primeiro, atravessando fluxos"
        );
        let second_entry = &entries[1];
        assert_eq!(second_entry.flow_id, "flow-1");
        assert_eq!(second_entry.flow_name, "Primeiro fluxo");
        assert_eq!(second_entry.node_label, "Executor");
        assert_eq!(second_entry.run_status, "running");
        assert_eq!(second_entry.prompt_sent, "primeiro fluxo");
    }

    /// A 6.4 explica um veredito sem reconstruir a evidência ao vivo: o
    /// pacote precisa ficar congelado junto do veredito, recuperável tanto
    /// por `get_step` (um passo) quanto por `list_history_entries` (a
    /// timeline), sem exigir uma segunda consulta.
    #[tokio::test]
    async fn record_supervisor_verdict_freezes_the_evidence_package_with_the_verdict() {
        let store = Store::in_memory().await.unwrap();
        store.create_flow("flow-verdict", "Fluxo").await.unwrap();
        let mut layout = store
            .load_canvas_layout("flow-verdict")
            .await
            .unwrap()
            .unwrap();
        layout.nodes.push(agent_node("agent-1"));
        store.save_canvas_layout(&layout).await.unwrap();
        let run = store.create_run("flow-verdict", budget()).await.unwrap();
        let step = store
            .create_step(&run.id, "agent-1", 1, "faça algo", None)
            .await
            .unwrap();
        assert!(step.supervisor_evidence_json.is_none());

        store
            .record_supervisor_verdict(
                &step.id,
                r#"{"verdict":"approve","summary":"tudo certo"}"#,
                r#"{"stepId":"congelado"}"#,
                "passed",
            )
            .await
            .unwrap();

        let persisted = store.get_step(&step.id).await.unwrap();
        assert_eq!(
            persisted.supervisor_verdict_json.as_deref(),
            Some(r#"{"verdict":"approve","summary":"tudo certo"}"#)
        );
        assert_eq!(
            persisted.supervisor_evidence_json.as_deref(),
            Some(r#"{"stepId":"congelado"}"#)
        );
        assert_eq!(persisted.status, "passed");

        let entries = store.list_history_entries().await.unwrap();
        assert_eq!(
            entries[0].supervisor_evidence_json.as_deref(),
            Some(r#"{"stepId":"congelado"}"#)
        );
    }

    #[tokio::test]
    async fn canvas_layout_round_trip_preserves_geometry_and_viewport() {
        use crate::domain::{CanvasEdgeLayout, CanvasNodeLayout, CanvasViewport};
        use crate::orchestrator::CompletionStrategy;

        let store = Store::in_memory().await.unwrap();
        let layout = CanvasLayout {
            schema_version: 1,
            flow_id: "flow-layout".into(),
            viewport: CanvasViewport {
                x: -812.25,
                y: 347.5,
                zoom: 0.17,
            },
            edges: vec![CanvasEdgeLayout {
                id: "edge-a".into(),
                source: "agent-a".into(),
                target: "agent-a".into(),
                source_handle: Some("right".into()),
                target_handle: Some("left".into()),
                kind: "execution".into(),
                directed: true,
                direction: Some("forward".into()),
                execution_order: Some(1),
            supervisor_role: None,
            relay_instruction: None,
            relay_direction: None,
            }],
            nodes: vec![CanvasNodeLayout {
                id: "agent-a".into(),
                kind: "agent".into(),
                label: "Executor".into(),
                cwd: "/workspace".into(),
                writable_globs: vec!["**/*".into()],
                provider_id: "codex".into(),
                content: String::new(),
                trigger: None,
                completion: Some(CompletionStrategy::IdleTimeout { quiet_ms: 30_000 }),
                collapsed: false,
                expanded_width: 731.0,
                expanded_height: 488.0,
                collapsed_position_x: Some(120.0),
                collapsed_position_y: Some(240.0),
                expansion_mode: Some("floating".into()),
                jail_enabled: false,
                position_x: 9134.75,
                position_y: -4302.5,
                width: 731.0,
                height: 488.0,
            }],
        };
        store.save_canvas_layout(&layout).await.unwrap();
        assert_eq!(
            store.load_canvas_layout("flow-layout").await.unwrap(),
            Some(layout)
        );
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes WHERE flow_id = ?1")
            .bind("flow-layout")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let edge_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM edges WHERE flow_id = ?1")
            .bind("flow-layout")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(edge_count, 1);
    }
}
