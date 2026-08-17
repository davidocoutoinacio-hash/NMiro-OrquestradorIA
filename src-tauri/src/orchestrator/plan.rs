use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::domain::{CanvasEdgeLayout, CanvasLayout};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionDirection {
    Forward,
    Reverse,
    Bidirectional,
    Loop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionLeg {
    pub edge_id: String,
    pub order: u32,
    pub from_node_id: String,
    pub to_node_id: String,
    pub direction: ExecutionDirection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionPlan {
    pub flow_id: String,
    pub legs: Vec<ExecutionLeg>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphDiagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub edge_ids: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanCompilation {
    pub plan: Option<ExecutionPlan>,
    pub diagnostics: Vec<GraphDiagnostic>,
}

impl PlanCompilation {
    pub fn executable(&self) -> bool {
        self.plan.is_some()
            && !self
                .diagnostics
                .iter()
                .any(|item| item.severity == DiagnosticSeverity::Error)
    }
}

pub fn compile_execution_plan(layout: &CanvasLayout) -> PlanCompilation {
    let mut diagnostics = Vec::new();
    let execution_edges: Vec<_> = layout
        .edges
        .iter()
        .filter(|edge| edge.kind == "execution")
        .collect();

    if execution_edges.is_empty() {
        diagnostics.push(error(
            "empty_execution_graph",
            vec![],
            "O fluxo não possui arestas de execução.",
        ));
        return PlanCompilation {
            plan: None,
            diagnostics,
        };
    }

    let mut by_order: BTreeMap<u32, Vec<&CanvasEdgeLayout>> = BTreeMap::new();
    for edge in execution_edges {
        match edge.execution_order {
            Some(order) if order > 0 => by_order.entry(order).or_default().push(edge),
            _ => diagnostics.push(error(
                "missing_execution_order",
                vec![edge.id.clone()],
                format!(
                    "A aresta {} precisa de uma ordem de execução maior que zero.",
                    edge.id
                ),
            )),
        }
    }

    for (order, edges) in &by_order {
        if edges.len() > 1 {
            diagnostics.push(error(
                "duplicate_execution_order",
                edges.iter().map(|edge| edge.id.clone()).collect(),
                format!("A ordem de execução {order} é usada por mais de uma aresta."),
            ));
        }
    }
    if let Some(max_order) = by_order.keys().next_back().copied() {
        for order in 1..=max_order {
            if !by_order.contains_key(&order) {
                diagnostics.push(error(
                    "execution_order_gap",
                    vec![],
                    format!("A sequência de execução não possui a ordem {order}."),
                ));
            }
        }
    }

    if diagnostics
        .iter()
        .any(|item| item.severity == DiagnosticSeverity::Error)
    {
        return PlanCompilation {
            plan: None,
            diagnostics,
        };
    }

    let ordered: Vec<_> = by_order.into_values().map(|edges| edges[0]).collect();
    let mut candidates: Vec<Vec<ExecutionLeg>> = orientations(ordered[0], layout)
        .into_iter()
        .map(|leg| vec![leg])
        .collect();
    for edge in ordered.iter().skip(1) {
        let next = orientations(edge, layout);
        candidates = candidates
            .into_iter()
            .flat_map(|path| {
                next.iter().filter_map(move |leg| {
                    (path
                        .last()
                        .is_some_and(|last| last.to_node_id == leg.from_node_id))
                    .then(|| {
                        let mut extended = path.clone();
                        extended.push(leg.clone());
                        extended
                    })
                })
            })
            .collect();
        if candidates.is_empty() {
            diagnostics.push(error(
                "unreachable_execution_edge",
                vec![edge.id.clone()],
                format!(
                    "A aresta {} não é alcançável a partir da etapa anterior.",
                    edge.id
                ),
            ));
            return PlanCompilation {
                plan: None,
                diagnostics,
            };
        }
    }

    candidates.sort_by_key(|path| {
        path.iter()
            .map(|leg| format!("{}>{}", leg.from_node_id, leg.to_node_id))
            .collect::<Vec<_>>()
            .join("|")
    });
    let legs = candidates.remove(0);
    let mut visited = HashSet::new();
    if let Some(first) = legs.first() {
        visited.insert(first.from_node_id.as_str());
    }
    let mut cycle_edges = Vec::new();
    for leg in &legs {
        if !visited.insert(leg.to_node_id.as_str()) {
            cycle_edges.push(leg.edge_id.clone());
        }
    }
    if !cycle_edges.is_empty() {
        diagnostics.push(GraphDiagnostic {
            code: "execution_cycle".into(),
            severity: DiagnosticSeverity::Warning,
            edge_ids: cycle_edges,
            message: "O caminho revisita um nó; a execução exige orçamento global ativo.".into(),
        });
    }

    PlanCompilation {
        plan: Some(ExecutionPlan {
            flow_id: layout.flow_id.clone(),
            legs,
        }),
        diagnostics,
    }
}

fn orientations(edge: &CanvasEdgeLayout, layout: &CanvasLayout) -> Vec<ExecutionLeg> {
    let direction = match edge.direction.as_deref().unwrap_or("forward") {
        "reverse" => ExecutionDirection::Reverse,
        "bidirectional" => ExecutionDirection::Bidirectional,
        "loop" => ExecutionDirection::Loop,
        _ => ExecutionDirection::Forward,
    };
    let order = edge.execution_order.expect("validated order");
    let effective_source = condition_source(layout, &edge.source).unwrap_or(&edge.source);
    let leg = |from: &str, to: &str| ExecutionLeg {
        edge_id: edge.id.clone(),
        order,
        from_node_id: from.into(),
        to_node_id: to.into(),
        direction,
    };
    match direction {
        ExecutionDirection::Forward => vec![leg(effective_source, &edge.target)],
        ExecutionDirection::Reverse => vec![leg(&edge.target, &edge.source)],
        ExecutionDirection::Bidirectional => vec![
            leg(&edge.source, &edge.target),
            leg(&edge.target, &edge.source),
        ],
        ExecutionDirection::Loop => vec![leg(effective_source, &edge.target)],
    }
}

fn condition_source<'a>(layout: &'a CanvasLayout, node_id: &str) -> Option<&'a String> {
    let is_condition = layout
        .nodes
        .iter()
        .any(|node| node.id == node_id && node.kind == "condition");
    if !is_condition {
        return None;
    }
    layout.edges.iter().find_map(|edge| {
        (edge.kind != "execution" && edge.target == node_id)
            .then(|| {
                layout
                    .nodes
                    .iter()
                    .find(|node| node.id == edge.source && node.kind == "agent")
                    .map(|node| &node.id)
            })
            .flatten()
    })
}

fn error(code: &str, edge_ids: Vec<String>, message: impl Into<String>) -> GraphDiagnostic {
    GraphDiagnostic {
        code: code.into(),
        severity: DiagnosticSeverity::Error,
        edge_ids,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{CanvasNodeLayout, CanvasViewport};

    fn node(id: &str) -> CanvasNodeLayout {
        CanvasNodeLayout {
            id: id.into(),
            kind: "agent".into(),
            label: id.into(),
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

    fn edge(id: &str, source: &str, target: &str, order: u32, direction: &str) -> CanvasEdgeLayout {
        CanvasEdgeLayout {
            id: id.into(),
            source: source.into(),
            target: target.into(),
            source_handle: None,
            target_handle: None,
            kind: "execution".into(),
            directed: true,
            direction: Some(direction.into()),
            execution_order: Some(order),
        supervisor_role: None,
        relay_instruction: None,
        relay_direction: None,
        }
    }

    fn layout(edges: Vec<CanvasEdgeLayout>) -> CanvasLayout {
        CanvasLayout {
            schema_version: 1,
            flow_id: "flow".into(),
            viewport: CanvasViewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            nodes: ["a", "b", "c", "d"].into_iter().map(node).collect(),
            edges,
        }
    }

    #[test]
    fn condition_bridges_completed_agent_to_reviewer() {
        let mut condition = node("condition");
        condition.kind = "condition".into();
        let mut document = layout(vec![
            edge("first", "prompt", "executor", 1, "forward"),
            CanvasEdgeLayout {
                id: "observes".into(),
                source: "executor".into(),
                target: "condition".into(),
                source_handle: None,
                target_handle: None,
                kind: "context".into(),
                directed: true,
                direction: None,
                execution_order: None,
            supervisor_role: None,
            relay_instruction: None,
            relay_direction: None,
            },
            edge("review", "condition", "reviewer", 2, "forward"),
        ]);
        document.nodes = vec![
            node("prompt"),
            node("executor"),
            condition,
            node("reviewer"),
        ];
        let compiled = compile_execution_plan(&document);
        assert!(compiled.executable(), "{:?}", compiled.diagnostics);
        let legs = compiled.plan.unwrap().legs;
        assert_eq!(legs[1].from_node_id, "executor");
        assert_eq!(legs[1].to_node_id, "reviewer");
    }

    #[test]
    fn compiles_a_contiguous_forward_path() {
        let result = compile_execution_plan(&layout(vec![
            edge("e2", "b", "c", 2, "forward"),
            edge("e1", "a", "b", 1, "forward"),
        ]));
        assert!(result.executable());
        let legs = result.plan.unwrap().legs;
        assert_eq!(
            (legs[0].from_node_id.as_str(), legs[1].to_node_id.as_str()),
            ("a", "c")
        );
    }

    #[test]
    fn reverse_and_bidirectional_choose_a_connected_orientation() {
        let result = compile_execution_plan(&layout(vec![
            edge("e1", "b", "a", 1, "reverse"),
            edge("e2", "c", "b", 2, "bidirectional"),
        ]));
        assert!(result.executable());
        let legs = result.plan.unwrap().legs;
        assert_eq!(
            (legs[0].from_node_id.as_str(), legs[0].to_node_id.as_str()),
            ("a", "b")
        );
        assert_eq!(
            (legs[1].from_node_id.as_str(), legs[1].to_node_id.as_str()),
            ("b", "c")
        );
    }

    #[test]
    fn rejects_duplicates_gaps_and_disconnected_paths() {
        let duplicate = compile_execution_plan(&layout(vec![
            edge("e1", "a", "b", 1, "forward"),
            edge("e2", "b", "c", 1, "forward"),
            edge("e3", "c", "d", 3, "forward"),
        ]));
        assert!(!duplicate.executable());
        assert!(
            duplicate
                .diagnostics
                .iter()
                .any(|d| d.code == "duplicate_execution_order")
        );
        assert!(
            duplicate
                .diagnostics
                .iter()
                .any(|d| d.code == "execution_order_gap")
        );

        let disconnected = compile_execution_plan(&layout(vec![
            edge("e1", "a", "b", 1, "forward"),
            edge("e2", "c", "d", 2, "forward"),
        ]));
        assert!(
            disconnected
                .diagnostics
                .iter()
                .any(|d| d.code == "unreachable_execution_edge")
        );
    }

    #[test]
    fn reports_cycles_without_hiding_the_budgeted_plan() {
        let result = compile_execution_plan(&layout(vec![
            edge("e1", "a", "b", 1, "forward"),
            edge("e2", "b", "a", 2, "forward"),
        ]));
        assert!(result.executable());
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "execution_cycle")
        );
    }
}
