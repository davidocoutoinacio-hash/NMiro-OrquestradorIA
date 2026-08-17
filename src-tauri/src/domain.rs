use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::orchestrator::CompletionStrategy;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub event_id: String,
    pub run_id: Option<String>,
    pub sequence: i64,
    pub kind: String,
    pub payload: serde_json::Value,
    pub occurred_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub core: &'static str,
    pub database: &'static str,
    pub journal_mode: String,
    pub event_count: i64,
    pub workspace_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FlowSummary {
    pub id: String,
    pub name: String,
    pub schema_version: u16,
    pub node_count: i64,
    pub updated_at: String,
}

/// Linha da timeline de histórico global (6.2): um `Step` já projetado com o
/// nome do fluxo e o status/horário do seu run, para a UI não precisar de
/// uma segunda consulta por linha. Não é `StepRecord` porque a timeline
/// atravessa runs e fluxos — `StepRecord` sozinho não sabe de qual fluxo
/// veio. Data/hora exibida vem de `run_started_at`, não de uma coluna nova
/// em `steps` (ADR-028): granularidade por run, não por passo.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub step_id: String,
    pub run_id: String,
    pub flow_id: String,
    pub flow_name: String,
    pub node_id: String,
    pub node_label: String,
    pub index: u32,
    pub status: String,
    pub prompt_sent: String,
    pub duration_ms: u64,
    pub inferred_completion: bool,
    pub snapshot_before: Option<String>,
    pub snapshot_after: Option<String>,
    pub supervisor_verdict_json: Option<String>,
    /// Pacote de evidências (5.3/5.4) exatamente como o supervisor o viu ao
    /// produzir `supervisor_verdict_json` (6.4) — não uma reconstrução ao
    /// vivo, que poderia divergir se comandos de verificação forem
    /// re-executados. `None` no mesmo caso que `supervisor_verdict_json`.
    pub supervisor_evidence_json: Option<String>,
    pub run_status: String,
    pub run_started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub id: String,
    pub flow_id: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub budget: crate::orchestrator::RunBudget,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StepRecord {
    pub id: String,
    pub run_id: String,
    pub node_id: String,
    pub index: u32,
    pub prompt_sent: String,
    pub transcript_path: Option<String>,
    pub status: String,
    pub duration_ms: u64,
    pub inferred_completion: bool,
    pub snapshot_before: Option<String>,
    pub snapshot_after: Option<String>,
    /// Veredito do supervisor (5.5/5.6) serializado como JSON, quando o
    /// passo já foi avaliado. `None` antes da avaliação ou quando o passo
    /// não tem supervisor configurado.
    pub supervisor_verdict_json: Option<String>,
    /// Pacote de evidências (5.3/5.4) congelado no momento do veredito
    /// (6.4) — ver `HistoryEntry::supervisor_evidence_json`.
    pub supervisor_evidence_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasViewport {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasNodeLayout {
    pub id: String,
    #[serde(default = "default_canvas_kind")]
    pub kind: String,
    pub label: String,
    pub cwd: String,
    #[serde(default = "default_writable_globs")]
    pub writable_globs: Vec<String>,
    #[serde(default = "default_canvas_provider")]
    pub provider_id: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub trigger: Option<serde_json::Value>,
    #[serde(default)]
    pub completion: Option<CompletionStrategy>,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default = "default_expanded_width")]
    pub expanded_width: f64,
    #[serde(default = "default_expanded_height")]
    pub expanded_height: f64,
    #[serde(default)]
    pub collapsed_position_x: Option<f64>,
    #[serde(default)]
    pub collapsed_position_y: Option<f64>,
    #[serde(default)]
    pub expansion_mode: Option<String>,
    /// Só tem efeito em nós do tipo "folder" (9.x): habilita o jail real
    /// via `sandbox::build_profile` (macOS) pro agente vinculado a esta
    /// pasta. Ignorado silenciosamente em outros tipos de nó.
    #[serde(default)]
    pub jail_enabled: bool,
    pub position_x: f64,
    pub position_y: f64,
    pub width: f64,
    pub height: f64,
}

fn default_canvas_provider() -> String {
    "shell".to_owned()
}

fn default_writable_globs() -> Vec<String> {
    vec!["**/*".to_owned()]
}

fn default_canvas_kind() -> String {
    "agent".to_owned()
}

fn default_expanded_width() -> f64 {
    260.0
}

fn default_expanded_height() -> f64 {
    130.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasLayout {
    pub schema_version: u16,
    pub flow_id: String,
    pub viewport: CanvasViewport,
    #[serde(default)]
    pub edges: Vec<CanvasEdgeLayout>,
    pub nodes: Vec<CanvasNodeLayout>,
}

impl CanvasLayout {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!(
                "schemaVersion {} não suportado; esperado 1",
                self.schema_version
            ));
        }
        if self.flow_id.trim().is_empty() {
            return Err("flowId não pode ser vazio".to_owned());
        }
        if !self.viewport.x.is_finite()
            || !self.viewport.y.is_finite()
            || !self.viewport.zoom.is_finite()
            || self.viewport.zoom <= 0.0
        {
            return Err("viewport possui coordenadas ou zoom inválidos".to_owned());
        }
        let allowed_kinds = [
            "agent",
            "identity",
            "prompt",
            "condition",
            "rule",
            "artifact",
            "context",
            "supervisor",
            "gate",
            "command",
            "folder",
            "unifier",
            "ide",
        ];
        let allowed_providers = [
            "shell", "codex", "claude", "gemini", "aider", "grok", "kimi", "opencode", "glm",
            "deepseek",
        ];
        let mut node_ids = HashSet::new();
        for node in &self.nodes {
            if node.id.trim().is_empty() || !node_ids.insert(node.id.as_str()) {
                return Err(format!("ID de nó vazio ou duplicado: {:?}", node.id));
            }
            if !allowed_kinds.contains(&node.kind.as_str()) {
                return Err(format!("tipo de nó não suportado: {}", node.kind));
            }
            if !allowed_providers.contains(&node.provider_id.as_str()) {
                return Err(format!("providerId não suportado: {}", node.provider_id));
            }
            let geometry = [
                node.position_x,
                node.position_y,
                node.width,
                node.height,
                node.expanded_width,
                node.expanded_height,
            ];
            if geometry.iter().any(|value| !value.is_finite())
                || node.width <= 0.0
                || node.height <= 0.0
                || node.expanded_width <= 0.0
                || node.expanded_height <= 0.0
            {
                return Err(format!("geometria inválida no nó {}", node.id));
            }
            if let Some(mode) = &node.expansion_mode
                && mode != "floating"
                && mode != "spatial"
            {
                return Err(format!("expansionMode inválido no nó {}", node.id));
            }
        }
        let mut edge_ids = HashSet::new();
        for edge in &self.edges {
            if edge.id.trim().is_empty() || !edge_ids.insert(edge.id.as_str()) {
                return Err(format!("ID de aresta vazio ou duplicado: {:?}", edge.id));
            }
            if !node_ids.contains(edge.source.as_str()) || !node_ids.contains(edge.target.as_str())
            {
                return Err(format!("aresta {} referencia nó inexistente", edge.id));
            }
            if !["execution", "supervision", "context", "relay"].contains(&edge.kind.as_str()) {
                return Err(format!("tipo de aresta inválido: {}", edge.kind));
            }
            if let Some(direction) = &edge.direction
                && !["forward", "reverse", "bidirectional", "loop"].contains(&direction.as_str())
            {
                return Err(format!("direção inválida na aresta {}", edge.id));
            }
            if edge.kind == "execution" && edge.execution_order == Some(0) {
                return Err(format!("ordem de execução inválida na aresta {}", edge.id));
            }
            if let Some(role) = &edge.supervisor_role
                && !["source", "target"].contains(&role.as_str())
            {
                return Err(format!("supervisorRole inválido na aresta {}", edge.id));
            }
            if let Some(direction) = &edge.relay_direction
                && !["sourceToTarget", "targetToSource"].contains(&direction.as_str())
            {
                return Err(format!("relayDirection inválido na aresta {}", edge.id));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasEdgeLayout {
    pub id: String,
    pub source: String,
    pub target: String,
    #[serde(default)]
    pub source_handle: Option<String>,
    #[serde(default)]
    pub target_handle: Option<String>,
    #[serde(default = "default_edge_kind")]
    pub kind: String,
    #[serde(default)]
    pub directed: bool,
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub execution_order: Option<u32>,
    /// Só tem efeito em arestas `kind == "supervision"` (9.x): qual ponta
    /// supervisiona qual, escolhido explicitamente no menu da aresta em vez
    /// de inferido do tipo de nó. `"source"` = a ponta de origem supervisiona
    /// a de destino; `"target"` é o inverso. `None` = ainda não escolhido —
    /// `App.tsx`'s `startRun` cai de volta pra inferência antiga por tipo de
    /// nó nesse caso, por compatibilidade com fluxos já salvos.
    #[serde(default)]
    pub supervisor_role: Option<String>,
    /// Só tem efeito em arestas `kind == "relay"` (9.x): instrução livre
    /// enviada automaticamente ao agente "receptor" sempre que o agente
    /// "emissor" (conforme `relay_direction`) termina uma resposta — ver
    /// `App.tsx`'s efeito de relay (o backend só guarda/valida o dado, o
    /// disparo em si é client-side, igual `resolveAgentContextBundle`).
    #[serde(default)]
    pub relay_instruction: Option<String>,
    #[serde(default)]
    pub relay_direction: Option<String>,
}

fn default_edge_kind() -> String {
    "execution".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_layout() -> CanvasLayout {
        CanvasLayout {
            schema_version: 1,
            flow_id: "default".to_owned(),
            viewport: CanvasViewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            nodes: vec![CanvasNodeLayout {
                id: "agent-1".to_owned(),
                kind: "agent".to_owned(),
                label: "Agente".to_owned(),
                cwd: "/tmp".to_owned(),
                writable_globs: vec!["**/*".into()],
                provider_id: "shell".to_owned(),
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
                position_x: 10.0,
                position_y: 20.0,
                width: 520.0,
                height: 312.0,
            }],
            edges: vec![],
        }
    }

    #[test]
    fn accepts_a_valid_canvas_document() {
        assert_eq!(valid_layout().validate(), Ok(()));
    }

    #[test]
    fn rejects_an_edge_to_a_missing_node() {
        let mut layout = valid_layout();
        layout.edges.push(CanvasEdgeLayout {
            id: "edge-1".to_owned(),
            source: "agent-1".to_owned(),
            target: "missing".to_owned(),
            source_handle: None,
            target_handle: None,
            kind: "execution".to_owned(),
            directed: true,
            direction: Some("forward".to_owned()),
            execution_order: Some(1),
        supervisor_role: None,
        relay_instruction: None,
        relay_direction: None,
        });
        assert!(layout.validate().unwrap_err().contains("nó inexistente"));
    }

    #[test]
    fn rejects_unknown_schema_versions() {
        let mut layout = valid_layout();
        layout.schema_version = 2;
        assert!(layout.validate().unwrap_err().contains("não suportado"));
    }
}
