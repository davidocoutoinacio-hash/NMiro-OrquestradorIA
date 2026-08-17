use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunBudget {
    pub max_steps: u32,
    pub max_wall_clock_ms: u64,
    pub max_corrections: u32,
}

impl RunBudget {
    pub fn validate(self) -> Result<Self, BudgetError> {
        if self.max_steps == 0 {
            return Err(BudgetError::ZeroLimit("maxSteps"));
        }
        if self.max_wall_clock_ms == 0 {
            return Err(BudgetError::ZeroLimit("maxWallClockMs"));
        }
        if self.max_corrections == 0 {
            return Err(BudgetError::ZeroLimit("maxCorrections"));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetPauseReason {
    StepLimit,
    WallClockLimit,
    CorrectionLimit,
}

#[derive(Debug)]
pub struct BudgetTracker {
    budget: RunBudget,
    started_at: Instant,
    completed_steps: u32,
    corrections: u32,
}

impl BudgetTracker {
    pub fn new(budget: RunBudget, started_at: Instant) -> Result<Self, BudgetError> {
        Ok(Self {
            budget: budget.validate()?,
            started_at,
            completed_steps: 0,
            corrections: 0,
        })
    }

    pub fn before_next_step(&self, now: Instant) -> Option<BudgetPauseReason> {
        self.time_limit(now).or_else(|| {
            (self.completed_steps >= self.budget.max_steps).then_some(BudgetPauseReason::StepLimit)
        })
    }

    pub fn before_correction(&self, now: Instant) -> Option<BudgetPauseReason> {
        self.time_limit(now).or_else(|| {
            (self.corrections >= self.budget.max_corrections)
                .then_some(BudgetPauseReason::CorrectionLimit)
        })
    }

    pub fn record_step_completed(&mut self) {
        self.completed_steps = self.completed_steps.saturating_add(1);
    }

    pub fn record_correction(&mut self) {
        self.corrections = self.corrections.saturating_add(1);
    }

    pub fn completed_steps(&self) -> u32 {
        self.completed_steps
    }

    pub fn corrections(&self) -> u32 {
        self.corrections
    }

    fn time_limit(&self, now: Instant) -> Option<BudgetPauseReason> {
        (now.saturating_duration_since(self.started_at)
            >= Duration::from_millis(self.budget.max_wall_clock_ms))
        .then_some(BudgetPauseReason::WallClockLimit)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BudgetError {
    #[error("run budget {0} must be greater than zero")]
    ZeroLimit(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker(now: Instant) -> BudgetTracker {
        BudgetTracker::new(
            RunBudget {
                max_steps: 2,
                max_wall_clock_ms: 1_000,
                max_corrections: 3,
            },
            now,
        )
        .unwrap()
    }

    #[test]
    fn pauses_before_exceeding_step_and_correction_limits() {
        let now = Instant::now();
        let mut tracker = tracker(now);
        tracker.record_step_completed();
        assert_eq!(tracker.before_next_step(now), None);
        tracker.record_step_completed();
        assert_eq!(
            tracker.before_next_step(now),
            Some(BudgetPauseReason::StepLimit)
        );

        tracker.record_correction();
        tracker.record_correction();
        assert_eq!(tracker.before_correction(now), None);
        tracker.record_correction();
        assert_eq!(
            tracker.before_correction(now),
            Some(BudgetPauseReason::CorrectionLimit)
        );
    }

    #[test]
    fn wall_clock_limit_has_priority() {
        let now = Instant::now();
        let tracker = tracker(now);
        assert_eq!(
            tracker.before_next_step(now + Duration::from_millis(1_000)),
            Some(BudgetPauseReason::WallClockLimit)
        );
    }

    #[test]
    fn rejects_zero_limits() {
        let now = Instant::now();
        let result = BudgetTracker::new(
            RunBudget {
                max_steps: 0,
                max_wall_clock_ms: 1,
                max_corrections: 1,
            },
            now,
        );
        assert!(matches!(result, Err(BudgetError::ZeroLimit("maxSteps"))));
    }
}
