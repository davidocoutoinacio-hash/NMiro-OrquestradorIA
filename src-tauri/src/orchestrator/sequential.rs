use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::{
    ActiveStepRuntime, BudgetPauseReason, BudgetTracker, CompletionDetectorError,
    CompletionStrategy, ExecutionLeg, ExecutionPlan, RunBudget, StepCompletion,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepLaunch {
    pub run_id: String,
    pub step_id: String,
    pub index: u32,
    pub node_id: String,
    pub terminal_id: String,
    pub prompt: String,
    pub leg: ExecutionLeg,
}

#[derive(Debug)]
pub struct SequentialRun {
    run_id: String,
    plan: ExecutionPlan,
    budget: BudgetTracker,
    cursor: usize,
    active_step_id: Option<String>,
}

impl SequentialRun {
    pub fn new(
        run_id: impl Into<String>,
        plan: ExecutionPlan,
        budget: RunBudget,
        started_at: Instant,
    ) -> Result<Self, SequentialRunError> {
        Ok(Self {
            run_id: run_id.into(),
            plan,
            budget: BudgetTracker::new(budget, started_at)?,
            cursor: 0,
            active_step_id: None,
        })
    }

    pub fn next_leg(&self, now: Instant) -> Result<Option<&ExecutionLeg>, SequentialRunError> {
        if self.active_step_id.is_some() {
            return Err(SequentialRunError::StepAlreadyActive);
        }
        if let Some(reason) = self.budget.before_next_step(now) {
            return Err(SequentialRunError::BudgetReached(reason));
        }
        Ok(self.plan.legs.get(self.cursor))
    }

    pub fn launch_step(
        &mut self,
        step_id: impl Into<String>,
        terminal_id: impl Into<String>,
        prompt: impl Into<String>,
        strategy: CompletionStrategy,
        now: Instant,
    ) -> Result<(StepLaunch, ActiveStepRuntime), SequentialRunError> {
        let leg = self
            .next_leg(now)?
            .cloned()
            .ok_or(SequentialRunError::RunAlreadyComplete)?;
        let step_id = step_id.into();
        let terminal_id = terminal_id.into();
        let prompt = prompt.into();
        if prompt.trim().is_empty() {
            return Err(SequentialRunError::EmptyPrompt);
        }
        let mut runtime = ActiveStepRuntime::new(
            &self.run_id,
            &step_id,
            &leg.to_node_id,
            &terminal_id,
            strategy,
            now,
        )?;
        runtime.prepare()?;
        self.active_step_id = Some(step_id.clone());
        Ok((
            StepLaunch {
                run_id: self.run_id.clone(),
                step_id,
                index: u32::try_from(self.cursor + 1).unwrap_or(u32::MAX),
                node_id: leg.to_node_id.clone(),
                terminal_id,
                prompt,
                leg,
            },
            runtime,
        ))
    }

    pub fn accept_completion(
        &mut self,
        completion: &StepCompletion,
    ) -> Result<bool, SequentialRunError> {
        if completion.run_id != self.run_id
            || self.active_step_id.as_deref() != Some(completion.step_id.as_str())
        {
            return Err(SequentialRunError::CompletionDoesNotMatch);
        }
        self.active_step_id = None;
        self.cursor += 1;
        self.budget.record_step_completed();
        if self.cursor >= self.plan.legs.len()
            && self
                .plan
                .legs
                .last()
                .is_some_and(|leg| leg.direction == super::ExecutionDirection::Loop)
        {
            self.cursor = 0;
            return Ok(false);
        }
        Ok(self.cursor >= self.plan.legs.len())
    }

    /// Libera o passo ativo sem avançar o cursor do plano: usado quando o
    /// supervisor pede correção (5.6). A próxima chamada a `launch_step`
    /// mira o mesmo leg, com um novo `step_id` e prompt corrigido.
    pub fn retry_active_step(
        &mut self,
        completion: &StepCompletion,
    ) -> Result<(), SequentialRunError> {
        if completion.run_id != self.run_id
            || self.active_step_id.as_deref() != Some(completion.step_id.as_str())
        {
            return Err(SequentialRunError::CompletionDoesNotMatch);
        }
        self.active_step_id = None;
        Ok(())
    }

    /// `None` quando ainda há orçamento para mais uma correção; caso
    /// contrário o motivo pelo qual o run deve pausar em vez de corrigir de
    /// novo. Repassa para `BudgetTracker::before_correction` (4.4).
    pub fn before_correction(&self, now: Instant) -> Option<BudgetPauseReason> {
        self.budget.before_correction(now)
    }

    pub fn record_correction(&mut self) {
        self.budget.record_correction();
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn has_active_step(&self) -> bool {
        self.active_step_id.is_some()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SequentialRunError {
    #[error(transparent)]
    InvalidBudget(#[from] super::BudgetError),
    #[error(transparent)]
    InvalidCompletion(#[from] CompletionDetectorError),
    #[error(transparent)]
    Runtime(#[from] super::RuntimeError),
    #[error("run is paused because its {0:?} budget was reached")]
    BudgetReached(BudgetPauseReason),
    #[error("a step is already active for this run")]
    StepAlreadyActive,
    #[error("the execution plan is already complete")]
    RunAlreadyComplete,
    #[error("resolved prompt cannot be empty")]
    EmptyPrompt,
    #[error("completion does not belong to the active step")]
    CompletionDoesNotMatch,
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::orchestrator::{ExecutionDirection, RuntimeInput};

    fn leg(order: u32, from: &str, to: &str) -> ExecutionLeg {
        ExecutionLeg {
            edge_id: format!("edge-{order}"),
            order,
            from_node_id: from.into(),
            to_node_id: to.into(),
            direction: ExecutionDirection::Forward,
        }
    }

    fn run(now: Instant, max_steps: u32) -> SequentialRun {
        SequentialRun::new(
            "run-1",
            ExecutionPlan {
                flow_id: "flow-1".into(),
                legs: vec![leg(1, "prompt-1", "agent-1"), leg(2, "agent-1", "agent-2")],
            },
            RunBudget {
                max_steps,
                max_wall_clock_ms: 10_000,
                max_corrections: 3,
            },
            now,
        )
        .unwrap()
    }

    #[test]
    fn advances_only_after_the_matching_completion() {
        let now = Instant::now();
        let mut run = run(now, 3);
        let (launch, mut runtime) = run
            .launch_step(
                "step-1",
                "pty-1",
                "implemente",
                CompletionStrategy::ProcessExit,
                now,
            )
            .unwrap();
        assert_eq!((launch.index, launch.node_id.as_str()), (1, "agent-1"));
        runtime.prompt_sent().unwrap();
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
        assert!(!run.accept_completion(&completion).unwrap());
        assert_eq!(run.cursor(), 1);
        assert_eq!(run.next_leg(now).unwrap().unwrap().to_node_id, "agent-2");
    }

    #[test]
    fn refuses_a_second_step_and_pauses_at_the_budget() {
        let now = Instant::now();
        let mut run = run(now, 1);
        let (_, mut runtime) = run
            .launch_step(
                "step-1",
                "pty-1",
                "execute",
                CompletionStrategy::ProcessExit,
                now,
            )
            .unwrap();
        assert!(matches!(
            run.launch_step("other", "pty-2", "x", CompletionStrategy::ProcessExit, now),
            Err(SequentialRunError::StepAlreadyActive)
        ));
        runtime.prompt_sent().unwrap();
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
        run.accept_completion(&completion).unwrap();
        assert!(matches!(
            run.next_leg(now + Duration::from_millis(1)),
            Err(SequentialRunError::BudgetReached(
                BudgetPauseReason::StepLimit
            ))
        ));
    }

    #[test]
    fn loop_edge_restarts_the_plan_until_the_budget_stops_it() {
        let now = Instant::now();
        let mut loop_leg = leg(1, "condition", "reviewer");
        loop_leg.direction = ExecutionDirection::Loop;
        let mut run = SequentialRun::new(
            "run-loop",
            ExecutionPlan {
                flow_id: "flow".into(),
                legs: vec![loop_leg],
            },
            RunBudget {
                max_steps: 2,
                max_wall_clock_ms: 10_000,
                max_corrections: 1,
            },
            now,
        )
        .unwrap();
        for index in 1..=2 {
            let (_, mut runtime) = run
                .launch_step(
                    format!("step-{index}"),
                    "pty",
                    "revise",
                    CompletionStrategy::ProcessExit,
                    now,
                )
                .unwrap();
            runtime.prompt_sent().unwrap();
            let completion = runtime
                .handle(
                    RuntimeInput::ProcessExited {
                        terminal_id: "pty",
                        exit_code: 0,
                    },
                    now,
                )
                .unwrap()
                .unwrap();
            assert!(!run.accept_completion(&completion).unwrap());
        }
        assert!(matches!(
            run.next_leg(now),
            Err(SequentialRunError::BudgetReached(
                BudgetPauseReason::StepLimit
            ))
        ));
    }

    #[test]
    fn retry_active_step_frees_the_step_without_moving_the_cursor() {
        let now = Instant::now();
        let mut run = run(now, 3);
        let (launch, mut runtime) = run
            .launch_step(
                "step-1",
                "pty-1",
                "implemente",
                CompletionStrategy::ProcessExit,
                now,
            )
            .unwrap();
        assert_eq!(launch.index, 1);
        runtime.prompt_sent().unwrap();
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
        run.retry_active_step(&completion).unwrap();
        assert_eq!(run.cursor(), 0);
        assert!(!run.has_active_step());
        assert_eq!(run.next_leg(now).unwrap().unwrap().to_node_id, "agent-1");

        // A tentativa seguinte mira o mesmo leg, com um novo step_id.
        let (retry_launch, _) = run
            .launch_step(
                "step-1-correction",
                "pty-1",
                "corrija conforme o supervisor",
                CompletionStrategy::ProcessExit,
                now,
            )
            .unwrap();
        assert_eq!(
            (retry_launch.index, retry_launch.node_id.as_str()),
            (1, "agent-1")
        );
    }

    #[test]
    fn retry_active_step_rejects_a_completion_that_does_not_match() {
        let now = Instant::now();
        let mut run = run(now, 3);
        let (_, mut runtime) = run
            .launch_step(
                "step-1",
                "pty-1",
                "implemente",
                CompletionStrategy::ProcessExit,
                now,
            )
            .unwrap();
        runtime.prompt_sent().unwrap();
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
        let mut mismatched = completion.clone();
        mismatched.step_id = "other-step".into();
        assert!(matches!(
            run.retry_active_step(&mismatched),
            Err(SequentialRunError::CompletionDoesNotMatch)
        ));
        // O passo original continua ativo; a correção correta ainda funciona.
        run.retry_active_step(&completion).unwrap();
        assert!(!run.has_active_step());
    }

    #[test]
    fn correction_budget_is_independent_from_the_step_budget() {
        let now = Instant::now();
        let mut run = SequentialRun::new(
            "run-corrections",
            ExecutionPlan {
                flow_id: "flow-1".into(),
                legs: vec![leg(1, "prompt-1", "agent-1")],
            },
            RunBudget {
                max_steps: 10,
                max_wall_clock_ms: 10_000,
                max_corrections: 2,
            },
            now,
        )
        .unwrap();
        assert_eq!(run.before_correction(now), None);
        run.record_correction();
        run.record_correction();
        assert_eq!(
            run.before_correction(now),
            Some(BudgetPauseReason::CorrectionLimit)
        );
    }
}
