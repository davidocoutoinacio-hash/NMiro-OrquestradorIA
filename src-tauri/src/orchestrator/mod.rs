mod budget;
mod completion;
mod plan;
mod registry;
mod runtime;
mod sequential;
mod service;
mod state_machine;
mod trigger;

pub use budget::{BudgetError, BudgetPauseReason, BudgetTracker, RunBudget};
pub use completion::{
    CompletionDetector, CompletionDetectorError, CompletionResult, CompletionStrategy,
};
pub use plan::{
    DiagnosticSeverity, ExecutionDirection, ExecutionLeg, ExecutionPlan, GraphDiagnostic,
    PlanCompilation, compile_execution_plan,
};
pub use registry::{ActiveStepRegistry, RegistryError};
pub use runtime::{ActiveStepRuntime, RuntimeError, RuntimeInput, StepCompletion};
pub use sequential::{SequentialRun, SequentialRunError, StepLaunch};
pub use service::{ExecutionRunRequest, ExecutionRunStarted, OrchestrationService, PreparedStep};
pub use state_machine::{AgentExecutionState, AgentStateMachine, StateTransitionError};
pub use trigger::{PromptTrigger, ScheduledPrompt, TriggerError, TriggerScheduler};

use crate::{
    domain::EventEnvelope,
    store::{Store, StoreError},
};

/// Persiste a transição antes de alterar a projeção em memória. Se o event log
/// falhar, a máquina permanece no estado anterior e pode ser retomada com
/// segurança.
pub async fn transition_and_record(
    store: &Store,
    machine: &mut AgentStateMachine,
    run_id: &str,
    next: AgentExecutionState,
    reason: impl Into<String>,
) -> Result<EventEnvelope, TransitionRecordError> {
    let transition = machine.prepare_transition(next, reason)?;
    let event = store
        .append_event(
            Some(run_id),
            "agent.state.transitioned",
            serde_json::to_value(&transition)?,
        )
        .await?;
    machine.apply(transition);
    Ok(event)
}

#[derive(Debug, thiserror::Error)]
pub enum TransitionRecordError {
    #[error(transparent)]
    InvalidTransition(#[from] StateTransitionError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("transition payload could not be serialized: {0}")]
    Serialization(#[from] serde_json::Error),
}
