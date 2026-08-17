use std::collections::HashSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PromptTrigger {
    Manual,
    Delay { delay_ms: u64 },
    Hierarchy { execution_order: u32 },
    TerminalCompletion { after_agent_id: String },
}

impl Default for PromptTrigger {
    fn default() -> Self {
        Self::Manual
    }
}

impl PromptTrigger {
    pub fn validate(&self) -> Result<(), TriggerError> {
        match self {
            Self::Delay { delay_ms: 0 } => Err(TriggerError::ZeroDelay),
            Self::Hierarchy { execution_order: 0 } => Err(TriggerError::ZeroExecutionOrder),
            Self::TerminalCompletion { after_agent_id } if after_agent_id.trim().is_empty() => {
                Err(TriggerError::EmptyAgentId)
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledPrompt {
    pub prompt_id: String,
    pub trigger: PromptTrigger,
    pub fired: bool,
    pub deadline_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct TriggerScheduler {
    run_started_at_ms: u64,
    prompts: Vec<ScheduledPrompt>,
    completed_agents: HashSet<String>,
}

impl TriggerScheduler {
    pub fn new(
        run_started_at_ms: u64,
        prompts: impl IntoIterator<Item = (String, PromptTrigger)>,
    ) -> Result<Self, TriggerError> {
        let prompts = prompts
            .into_iter()
            .map(|(prompt_id, trigger)| {
                if prompt_id.trim().is_empty() {
                    return Err(TriggerError::EmptyPromptId);
                }
                trigger.validate()?;
                let deadline_ms = match trigger {
                    PromptTrigger::Delay { delay_ms } => {
                        Some(run_started_at_ms.saturating_add(delay_ms))
                    }
                    _ => None,
                };
                Ok(ScheduledPrompt {
                    prompt_id,
                    trigger,
                    fired: false,
                    deadline_ms,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            run_started_at_ms,
            prompts,
            completed_agents: HashSet::new(),
        })
    }

    pub fn record_agent_completion(&mut self, agent_id: impl Into<String>) {
        self.completed_agents.insert(agent_id.into());
    }

    pub fn reset_cycle(&mut self) {
        self.completed_agents.clear();
        for prompt in &mut self.prompts {
            prompt.fired = false;
        }
    }

    pub fn take_ready(&mut self, now_ms: u64, hierarchy_cursor: u32) -> Vec<String> {
        let completed_agents = &self.completed_agents;
        self.prompts
            .iter_mut()
            .filter_map(|prompt| {
                if prompt.fired {
                    return None;
                }
                let ready = match &prompt.trigger {
                    PromptTrigger::Manual => false,
                    PromptTrigger::Delay { .. } => prompt
                        .deadline_ms
                        .is_some_and(|deadline| now_ms >= deadline),
                    PromptTrigger::Hierarchy { execution_order } => {
                        hierarchy_cursor == *execution_order
                    }
                    PromptTrigger::TerminalCompletion { after_agent_id } => {
                        completed_agents.contains(after_agent_id)
                    }
                };
                ready.then(|| {
                    prompt.fired = true;
                    prompt.prompt_id.clone()
                })
            })
            .collect()
    }

    pub fn run_started_at_ms(&self) -> u64 {
        self.run_started_at_ms
    }

    pub fn snapshot(&self) -> &[ScheduledPrompt] {
        &self.prompts
    }

    pub fn is_fired(&self, prompt_id: &str) -> bool {
        self.prompts
            .iter()
            .any(|prompt| prompt.prompt_id == prompt_id && prompt.fired)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TriggerError {
    #[error("prompt id cannot be empty")]
    EmptyPromptId,
    #[error("delay must be greater than zero")]
    ZeroDelay,
    #[error("execution order must be greater than zero")]
    ZeroExecutionOrder,
    #[error("terminal completion requires an agent id")]
    EmptyAgentId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_uses_an_absolute_deadline_and_fires_once() {
        let mut scheduler = TriggerScheduler::new(
            10_000,
            [("prompt".into(), PromptTrigger::Delay { delay_ms: 500 })],
        )
        .unwrap();
        assert_eq!(scheduler.snapshot()[0].deadline_ms, Some(10_500));
        assert!(scheduler.take_ready(10_499, 0).is_empty());
        assert_eq!(scheduler.take_ready(10_500, 0), ["prompt"]);
        assert!(scheduler.take_ready(20_000, 0).is_empty());
    }

    #[test]
    fn hierarchy_and_terminal_completion_require_correlated_state() {
        let mut scheduler = TriggerScheduler::new(
            0,
            [
                (
                    "ordered".into(),
                    PromptTrigger::Hierarchy { execution_order: 2 },
                ),
                (
                    "after".into(),
                    PromptTrigger::TerminalCompletion {
                        after_agent_id: "agent-1".into(),
                    },
                ),
                ("manual".into(), PromptTrigger::Manual),
            ],
        )
        .unwrap();
        assert!(scheduler.take_ready(0, 1).is_empty());
        assert_eq!(scheduler.take_ready(0, 2), ["ordered"]);
        scheduler.record_agent_completion("other");
        assert!(scheduler.take_ready(0, 3).is_empty());
        scheduler.record_agent_completion("agent-1");
        assert_eq!(scheduler.take_ready(0, 3), ["after"]);
        assert!(!scheduler.snapshot()[2].fired);
    }

    #[test]
    fn rejects_ambiguous_zero_and_empty_configuration() {
        assert!(matches!(
            TriggerScheduler::new(0, [("p".into(), PromptTrigger::Delay { delay_ms: 0 })]),
            Err(TriggerError::ZeroDelay)
        ));
        assert!(matches!(
            TriggerScheduler::new(
                0,
                [(
                    "p".into(),
                    PromptTrigger::TerminalCompletion {
                        after_agent_id: "".into()
                    }
                )]
            ),
            Err(TriggerError::EmptyAgentId)
        ));
    }
}
