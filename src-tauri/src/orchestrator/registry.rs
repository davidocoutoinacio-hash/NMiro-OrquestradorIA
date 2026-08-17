use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::daemon::protocol::DaemonEvent;

use super::{ActiveStepRuntime, RuntimeError, RuntimeInput, StepCompletion};

#[derive(Debug, Default)]
pub struct ActiveStepRegistry {
    by_terminal: HashMap<String, ActiveStepRuntime>,
    paused_terminals: HashSet<String>,
}

impl ActiveStepRegistry {
    pub fn insert(&mut self, runtime: ActiveStepRuntime) -> Result<(), RegistryError> {
        let terminal_id = runtime.terminal_id().to_owned();
        if self.by_terminal.contains_key(&terminal_id) {
            return Err(RegistryError::TerminalAlreadyActive { terminal_id });
        }
        self.by_terminal.insert(terminal_id, runtime);
        Ok(())
    }

    pub fn handle_daemon_event(
        &mut self,
        event: &DaemonEvent,
        now: Instant,
    ) -> Result<Option<StepCompletion>, RegistryError> {
        let (terminal_id, input) = match event {
            DaemonEvent::Output {
                terminal_id,
                data_base64,
                ..
            } => {
                let bytes = STANDARD.decode(data_base64)?;
                (terminal_id.as_str(), RegistryOwnedInput::Output(bytes))
            }
            DaemonEvent::Exited {
                terminal_id,
                exit_code,
                ..
            } => {
                let exit_code = i32::try_from(*exit_code).unwrap_or(i32::MAX);
                (terminal_id.as_str(), RegistryOwnedInput::Exited(exit_code))
            }
            DaemonEvent::SessionChanged { .. } | DaemonEvent::SecurityAlert { .. } => {
                return Ok(None);
            }
        };
        let Some(runtime) = self.by_terminal.get_mut(terminal_id) else {
            return Ok(None);
        };
        if self.paused_terminals.contains(terminal_id) {
            return Ok(None);
        }
        let completion = match &input {
            RegistryOwnedInput::Output(bytes) => {
                runtime.handle(RuntimeInput::TerminalOutput { terminal_id, bytes }, now)?
            }
            RegistryOwnedInput::Exited(exit_code) => runtime.handle(
                RuntimeInput::ProcessExited {
                    terminal_id,
                    exit_code: *exit_code,
                },
                now,
            )?,
        };
        if completion.is_some() {
            self.by_terminal.remove(terminal_id);
        }
        Ok(completion)
    }

    pub fn filesystem_activity(
        &mut self,
        terminal_id: &str,
        now: Instant,
    ) -> Result<(), RegistryError> {
        if let Some(runtime) = self.by_terminal.get_mut(terminal_id) {
            runtime.handle(RuntimeInput::FilesystemActivity, now)?;
        }
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) -> Result<Vec<StepCompletion>, RegistryError> {
        let terminal_ids = self.by_terminal.keys().cloned().collect::<Vec<_>>();
        let mut completed = Vec::new();
        for terminal_id in terminal_ids {
            if self.paused_terminals.contains(&terminal_id) {
                continue;
            }
            if let Some(runtime) = self.by_terminal.get_mut(&terminal_id)
                && let Some(completion) = runtime.handle(RuntimeInput::Tick, now)?
            {
                completed.push(completion);
                self.by_terminal.remove(&terminal_id);
            }
        }
        Ok(completed)
    }

    pub fn len(&self) -> usize {
        self.by_terminal.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_terminal.is_empty()
    }

    pub fn pause(&mut self, terminal_id: &str) {
        if self.by_terminal.contains_key(terminal_id) {
            self.paused_terminals.insert(terminal_id.to_owned());
        }
    }

    pub fn resume(&mut self, terminal_id: &str, now: Instant) {
        self.paused_terminals.remove(terminal_id);
        if let Some(runtime) = self.by_terminal.get_mut(terminal_id) {
            runtime.resume_detector(now);
        }
    }

    pub fn remove(&mut self, terminal_id: &str) -> bool {
        self.paused_terminals.remove(terminal_id);
        self.by_terminal.remove(terminal_id).is_some()
    }
}

enum RegistryOwnedInput {
    Output(Vec<u8>),
    Exited(i32),
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("terminal already has an active step: {terminal_id}")]
    TerminalAlreadyActive { terminal_id: String },
    #[error(transparent)]
    InvalidBase64(#[from] base64::DecodeError),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
}

#[cfg(test)]
mod tests {
    use base64::engine::general_purpose::STANDARD;
    use std::time::Duration;

    use crate::orchestrator::CompletionStrategy;

    use super::*;

    fn runtime(strategy: CompletionStrategy, now: Instant) -> ActiveStepRuntime {
        let mut runtime =
            ActiveStepRuntime::new("run-1", "step-1", "agent-1", "pty-1", strategy, now).unwrap();
        runtime.prepare().unwrap();
        runtime.prompt_sent().unwrap();
        runtime
    }

    #[test]
    fn routes_real_daemon_output_and_removes_completed_step() {
        let now = Instant::now();
        let mut registry = ActiveStepRegistry::default();
        registry
            .insert(runtime(
                CompletionStrategy::Sentinel {
                    step_id: "step-1".into(),
                },
                now,
            ))
            .unwrap();
        let event = DaemonEvent::Output {
            terminal_id: "pty-1".into(),
            sequence: 1,
            data_base64: STANDARD.encode(b"<<<ORCH_DONE:0:step-1>>>"),
        };
        let completion = registry.handle_daemon_event(&event, now).unwrap().unwrap();
        assert_eq!(completion.step_id, "step-1");
        assert!(registry.is_empty());
    }

    #[test]
    fn ignores_events_for_terminals_without_active_steps() {
        let now = Instant::now();
        let mut registry = ActiveStepRegistry::default();
        let event = DaemonEvent::Exited {
            terminal_id: "other".into(),
            exit_code: 0,
            signal: None,
        };
        assert!(registry.handle_daemon_event(&event, now).unwrap().is_none());
    }

    #[test]
    fn ticks_all_idle_detectors() {
        let now = Instant::now();
        let mut registry = ActiveStepRegistry::default();
        registry
            .insert(runtime(
                CompletionStrategy::IdleTimeout { quiet_ms: 1_000 },
                now,
            ))
            .unwrap();
        assert!(
            registry
                .tick(now + Duration::from_millis(999))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            registry
                .tick(now + Duration::from_millis(1_000))
                .unwrap()
                .len(),
            1
        );
        assert!(registry.is_empty());
    }

    #[test]
    fn prevents_two_steps_from_owning_the_same_terminal() {
        let now = Instant::now();
        let mut registry = ActiveStepRegistry::default();
        registry
            .insert(runtime(CompletionStrategy::ProcessExit, now))
            .unwrap();
        assert!(matches!(
            registry.insert(runtime(CompletionStrategy::ProcessExit, now)),
            Err(RegistryError::TerminalAlreadyActive { .. })
        ));
    }

    #[test]
    fn pause_ignores_events_and_resume_rearms_idle_clock() {
        let now = Instant::now();
        let mut registry = ActiveStepRegistry::default();
        registry
            .insert(runtime(
                CompletionStrategy::IdleTimeout { quiet_ms: 1_000 },
                now,
            ))
            .unwrap();
        registry.pause("pty-1");
        assert!(
            registry
                .tick(now + Duration::from_secs(5))
                .unwrap()
                .is_empty()
        );
        registry.resume("pty-1", now + Duration::from_secs(5));
        assert!(
            registry
                .tick(now + Duration::from_millis(5_999))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            registry.tick(now + Duration::from_secs(6)).unwrap().len(),
            1
        );
    }
}
