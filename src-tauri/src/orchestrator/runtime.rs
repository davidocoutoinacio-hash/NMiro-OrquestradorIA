use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::{
    AgentExecutionState, AgentStateMachine, CompletionDetector, CompletionDetectorError,
    CompletionResult, CompletionStrategy, StateTransitionError,
    state_machine::AgentStateTransition,
};

#[derive(Debug)]
pub enum RuntimeInput<'a> {
    TerminalOutput {
        terminal_id: &'a str,
        bytes: &'a [u8],
    },
    ProcessExited {
        terminal_id: &'a str,
        exit_code: i32,
    },
    FilesystemActivity,
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepCompletion {
    pub run_id: String,
    pub step_id: String,
    pub node_id: String,
    pub terminal_id: String,
    pub result: CompletionResult,
    pub transition: AgentStateTransition,
}

#[derive(Debug)]
pub struct ActiveStepRuntime {
    run_id: String,
    step_id: String,
    node_id: String,
    terminal_id: String,
    machine: AgentStateMachine,
    detector: CompletionDetector,
}

impl ActiveStepRuntime {
    pub fn new(
        run_id: impl Into<String>,
        step_id: impl Into<String>,
        node_id: impl Into<String>,
        terminal_id: impl Into<String>,
        strategy: CompletionStrategy,
        now: Instant,
    ) -> Result<Self, CompletionDetectorError> {
        let node_id = node_id.into();
        Ok(Self {
            run_id: run_id.into(),
            step_id: step_id.into(),
            terminal_id: terminal_id.into(),
            machine: AgentStateMachine::new(node_id.clone()),
            node_id,
            detector: CompletionDetector::new(strategy, now)?,
        })
    }

    pub fn state(&self) -> AgentExecutionState {
        self.machine.state()
    }

    pub fn terminal_id(&self) -> &str {
        &self.terminal_id
    }

    pub fn resume_detector(&mut self, now: Instant) {
        self.detector.resume(now);
    }

    /// Avança até Prompting. O executor só deve chamar `prompt_sent` depois
    /// que a escrita completa tiver sido aceita pela fila do PTY.
    pub fn prepare(&mut self) -> Result<Vec<AgentStateTransition>, RuntimeError> {
        Ok(vec![
            self.machine
                .transition(AgentExecutionState::Preparing, "step selected")?,
            self.machine
                .transition(AgentExecutionState::Prompting, "prompt resolved")?,
        ])
    }

    /// Arma a detecção imediatamente após a escrita atômica do prompt. Assim
    /// um processo headless muito curto não consegue encerrar entre o envio e
    /// a instalação do detector.
    pub fn prompt_sent(&mut self) -> Result<Vec<AgentStateTransition>, RuntimeError> {
        Ok(vec![
            self.machine
                .transition(AgentExecutionState::Executing, "prompt write accepted")?,
            self.machine.transition(
                AgentExecutionState::DetectingCompletion,
                "completion detector armed",
            )?,
        ])
    }

    pub fn handle(
        &mut self,
        input: RuntimeInput<'_>,
        now: Instant,
    ) -> Result<Option<StepCompletion>, RuntimeError> {
        if self.machine.state() == AgentExecutionState::Supervising {
            return Ok(None);
        }
        if self.machine.state() != AgentExecutionState::DetectingCompletion {
            return Err(RuntimeError::DetectorNotArmed {
                state: self.machine.state(),
            });
        }

        let result = match input {
            RuntimeInput::TerminalOutput { terminal_id, bytes } => {
                if terminal_id != self.terminal_id {
                    return Ok(None);
                }
                self.detector.terminal_output(bytes, now)
            }
            RuntimeInput::ProcessExited {
                terminal_id,
                exit_code,
            } => {
                if terminal_id != self.terminal_id {
                    return Ok(None);
                }
                self.detector.process_exited(exit_code)
            }
            RuntimeInput::FilesystemActivity => {
                self.detector.filesystem_activity(now);
                None
            }
            RuntimeInput::Tick => self.detector.tick(now),
        };

        result.map(|result| self.complete(result)).transpose()
    }

    fn complete(&mut self, result: CompletionResult) -> Result<StepCompletion, RuntimeError> {
        let reason = if result.inferred {
            "completion inferred after joint terminal/filesystem quietness"
        } else {
            "completion confirmed by configured strategy"
        };
        let transition = self
            .machine
            .transition(AgentExecutionState::Supervising, reason)?;
        Ok(StepCompletion {
            run_id: self.run_id.clone(),
            step_id: self.step_id.clone(),
            node_id: self.node_id.clone(),
            terminal_id: self.terminal_id.clone(),
            result,
            transition,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error(transparent)]
    InvalidTransition(#[from] StateTransitionError),
    #[error("completion detector is not armed while node is {state:?}")]
    DetectorNotArmed { state: AgentExecutionState },
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn armed(strategy: CompletionStrategy, now: Instant) -> ActiveStepRuntime {
        let mut runtime =
            ActiveStepRuntime::new("run-1", "step-1", "agent-1", "pty-1", strategy, now).unwrap();
        runtime.prepare().unwrap();
        runtime.prompt_sent().unwrap();
        runtime
    }

    #[test]
    fn routes_process_exit_to_the_matching_active_step() {
        let now = Instant::now();
        let mut runtime = armed(CompletionStrategy::ProcessExit, now);
        assert!(
            runtime
                .handle(
                    RuntimeInput::ProcessExited {
                        terminal_id: "other",
                        exit_code: 0
                    },
                    now
                )
                .unwrap()
                .is_none()
        );
        let completion = runtime
            .handle(
                RuntimeInput::ProcessExited {
                    terminal_id: "pty-1",
                    exit_code: 0,
                },
                now,
            )
            .unwrap()
            .unwrap();
        assert_eq!(completion.result.succeeded(), Some(true));
        assert_eq!(completion.transition.to, AgentExecutionState::Supervising);
        assert_eq!(runtime.state(), AgentExecutionState::Supervising);
    }

    #[test]
    fn terminal_chunks_complete_a_sentinel_once() {
        let now = Instant::now();
        let mut runtime = armed(
            CompletionStrategy::Sentinel {
                step_id: "step-1".into(),
            },
            now,
        );
        assert!(
            runtime
                .handle(
                    RuntimeInput::TerminalOutput {
                        terminal_id: "pty-1",
                        bytes: b"<<<ORCH_"
                    },
                    now
                )
                .unwrap()
                .is_none()
        );
        let completion = runtime
            .handle(
                RuntimeInput::TerminalOutput {
                    terminal_id: "pty-1",
                    bytes: b"DONE:0:step-1>>>",
                },
                now,
            )
            .unwrap()
            .unwrap();
        assert!(!completion.result.inferred);
        assert!(runtime.handle(RuntimeInput::Tick, now).unwrap().is_none());
    }

    #[test]
    fn filesystem_activity_postpones_idle_completion() {
        let start = Instant::now();
        let mut runtime = armed(CompletionStrategy::IdleTimeout { quiet_ms: 1_000 }, start);
        runtime
            .handle(
                RuntimeInput::FilesystemActivity,
                start + Duration::from_millis(800),
            )
            .unwrap();
        assert!(
            runtime
                .handle(RuntimeInput::Tick, start + Duration::from_millis(1_200))
                .unwrap()
                .is_none()
        );
        let completion = runtime
            .handle(RuntimeInput::Tick, start + Duration::from_millis(1_800))
            .unwrap()
            .unwrap();
        assert!(completion.result.inferred);
    }

    #[test]
    fn rejects_events_before_prompt_write_is_accepted() {
        let now = Instant::now();
        let mut runtime = ActiveStepRuntime::new(
            "run-1",
            "step-1",
            "agent-1",
            "pty-1",
            CompletionStrategy::ProcessExit,
            now,
        )
        .unwrap();
        runtime.prepare().unwrap();
        assert!(matches!(
            runtime.handle(
                RuntimeInput::ProcessExited {
                    terminal_id: "pty-1",
                    exit_code: 0
                },
                now
            ),
            Err(RuntimeError::DetectorNotArmed {
                state: AgentExecutionState::Prompting
            })
        ));
    }
}
