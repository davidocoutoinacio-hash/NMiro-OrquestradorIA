use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentExecutionState {
    Idle,
    Preparing,
    Prompting,
    Executing,
    DetectingCompletion,
    Supervising,
    Approved,
    NeedsFix,
    NextStep,
    Escalated,
    AwaitingHuman,
    Paused,
    Done,
    Failed,
    Aborted,
}

impl AgentExecutionState {
    pub fn can_transition_to(self, next: Self) -> bool {
        use AgentExecutionState::*;
        matches!(
            (self, next),
            (Idle, Preparing)
                | (Preparing, Prompting | Failed | Paused | Aborted)
                | (Prompting, Executing | Failed | Paused | Aborted)
                | (Executing, DetectingCompletion | Failed | Paused | Aborted)
                | (DetectingCompletion, Supervising | Failed | Paused | Aborted)
                | (
                    Supervising,
                    Approved | NeedsFix | Escalated | Failed | Paused | Aborted
                )
                | (Approved, NextStep | Done)
                | (NeedsFix, Prompting | Escalated | Paused | Aborted)
                | (NextStep, Preparing | Done | Paused | Aborted)
                | (Escalated, AwaitingHuman)
                | (AwaitingHuman, Preparing | Paused | Aborted)
                | (Paused, Preparing | Aborted)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateTransition {
    pub node_id: String,
    pub from: AgentExecutionState,
    pub to: AgentExecutionState,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct AgentStateMachine {
    node_id: String,
    state: AgentExecutionState,
}

impl AgentStateMachine {
    pub fn new(node_id: impl Into<String>) -> Self {
        Self {
            node_id: node_id.into(),
            state: AgentExecutionState::Idle,
        }
    }

    pub fn state(&self) -> AgentExecutionState {
        self.state
    }

    pub fn prepare_transition(
        &self,
        next: AgentExecutionState,
        reason: impl Into<String>,
    ) -> Result<AgentStateTransition, StateTransitionError> {
        if !self.state.can_transition_to(next) {
            return Err(StateTransitionError {
                node_id: self.node_id.clone(),
                from: self.state,
                to: next,
            });
        }
        Ok(AgentStateTransition {
            node_id: self.node_id.clone(),
            from: self.state,
            to: next,
            reason: reason.into(),
        })
    }

    pub(crate) fn apply(&mut self, transition: AgentStateTransition) {
        debug_assert_eq!(self.node_id, transition.node_id);
        debug_assert_eq!(self.state, transition.from);
        self.state = transition.to;
    }

    pub fn transition(
        &mut self,
        next: AgentExecutionState,
        reason: impl Into<String>,
    ) -> Result<AgentStateTransition, StateTransitionError> {
        let transition = self.prepare_transition(next, reason)?;
        self.apply(transition.clone());
        Ok(transition)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid agent transition for {node_id}: {from:?} -> {to:?}")]
pub struct StateTransitionError {
    pub node_id: String,
    pub from: AgentExecutionState,
    pub to: AgentExecutionState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_executor_and_supervisor_happy_path() {
        let mut machine = AgentStateMachine::new("agent-1");
        for next in [
            AgentExecutionState::Preparing,
            AgentExecutionState::Prompting,
            AgentExecutionState::Executing,
            AgentExecutionState::DetectingCompletion,
            AgentExecutionState::Supervising,
            AgentExecutionState::Approved,
            AgentExecutionState::NextStep,
            AgentExecutionState::Done,
        ] {
            let event = machine.transition(next, "test").unwrap();
            assert_eq!(event.to, next);
        }
        assert_eq!(machine.state(), AgentExecutionState::Done);
    }

    #[test]
    fn correction_loop_returns_to_prompting() {
        let mut machine = AgentStateMachine::new("agent-1");
        for next in [
            AgentExecutionState::Preparing,
            AgentExecutionState::Prompting,
            AgentExecutionState::Executing,
            AgentExecutionState::DetectingCompletion,
            AgentExecutionState::Supervising,
            AgentExecutionState::NeedsFix,
            AgentExecutionState::Prompting,
        ] {
            machine.transition(next, "test").unwrap();
        }
        assert_eq!(machine.state(), AgentExecutionState::Prompting);
    }

    #[test]
    fn rejects_skipping_directly_from_idle_to_execution() {
        let mut machine = AgentStateMachine::new("agent-1");
        let error = machine
            .transition(AgentExecutionState::Executing, "skip")
            .unwrap_err();
        assert_eq!(error.from, AgentExecutionState::Idle);
        assert_eq!(error.to, AgentExecutionState::Executing);
        assert_eq!(machine.state(), AgentExecutionState::Idle);
    }

    #[test]
    fn terminal_states_do_not_transition() {
        for state in [
            AgentExecutionState::Done,
            AgentExecutionState::Failed,
            AgentExecutionState::Aborted,
        ] {
            assert!(!state.can_transition_to(AgentExecutionState::Preparing));
        }
    }
}
