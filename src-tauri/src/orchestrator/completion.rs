use std::time::{Duration, Instant};

use regex::bytes::Regex;
use serde::{Deserialize, Serialize};

const SENTINEL_PREFIX: &[u8] = b"<<<ORCH_DONE:";
const SENTINEL_SUFFIX: &[u8] = b">>>";
const MAX_PENDING_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CompletionStrategy {
    ProcessExit,
    Sentinel { step_id: String },
    PromptRegex { pattern: String },
    IdleTimeout { quiet_ms: u64 },
}

impl CompletionStrategy {
    pub fn inferred(&self) -> bool {
        matches!(self, Self::IdleTimeout { .. })
    }

    pub fn reliability_rank(&self) -> u8 {
        match self {
            Self::ProcessExit => 1,
            Self::Sentinel { .. } => 2,
            Self::PromptRegex { .. } => 3,
            Self::IdleTimeout { .. } => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionResult {
    pub strategy: CompletionStrategy,
    pub exit_code: Option<i32>,
    pub inferred: bool,
}

impl CompletionResult {
    pub fn succeeded(&self) -> Option<bool> {
        self.exit_code.map(|code| code == 0)
    }
}

#[derive(Debug)]
pub struct CompletionDetector {
    strategy: CompletionStrategy,
    pending: Vec<u8>,
    prompt_regex: Option<Regex>,
    last_terminal_activity: Instant,
    last_filesystem_activity: Instant,
    completed: bool,
}

impl CompletionDetector {
    pub fn new(
        strategy: CompletionStrategy,
        now: Instant,
    ) -> Result<Self, CompletionDetectorError> {
        let prompt_regex = match &strategy {
            CompletionStrategy::PromptRegex { pattern } => Some(Regex::new(pattern)?),
            CompletionStrategy::Sentinel { step_id } if step_id.trim().is_empty() => {
                return Err(CompletionDetectorError::EmptyStepId);
            }
            CompletionStrategy::IdleTimeout { quiet_ms: 0 } => {
                return Err(CompletionDetectorError::ZeroIdleTimeout);
            }
            _ => None,
        };
        Ok(Self {
            strategy,
            pending: Vec::new(),
            prompt_regex,
            last_terminal_activity: now,
            last_filesystem_activity: now,
            completed: false,
        })
    }

    pub fn strategy(&self) -> &CompletionStrategy {
        &self.strategy
    }

    pub fn terminal_output(&mut self, bytes: &[u8], now: Instant) -> Option<CompletionResult> {
        if self.completed || bytes.is_empty() {
            return None;
        }
        self.last_terminal_activity = now;
        match self.strategy.clone() {
            CompletionStrategy::Sentinel { step_id } => {
                self.push_bounded(bytes);
                let exit_code = find_sentinel(&self.pending, &step_id)?;
                self.finish(Some(exit_code))
            }
            CompletionStrategy::PromptRegex { .. } => {
                self.push_bounded(bytes);
                self.prompt_regex
                    .as_ref()?
                    .is_match(&self.pending)
                    .then(|| self.finish(None))
                    .flatten()
            }
            CompletionStrategy::ProcessExit | CompletionStrategy::IdleTimeout { .. } => None,
        }
    }

    pub fn filesystem_activity(&mut self, now: Instant) {
        if !self.completed {
            self.last_filesystem_activity = now;
        }
    }

    pub fn resume(&mut self, now: Instant) {
        if !self.completed {
            self.last_terminal_activity = now;
            self.last_filesystem_activity = now;
        }
    }

    pub fn tick(&mut self, now: Instant) -> Option<CompletionResult> {
        if self.completed {
            return None;
        }
        let CompletionStrategy::IdleTimeout { quiet_ms } = self.strategy else {
            return None;
        };
        let quiet_for = Duration::from_millis(quiet_ms);
        (now.saturating_duration_since(self.last_terminal_activity) >= quiet_for
            && now.saturating_duration_since(self.last_filesystem_activity) >= quiet_for)
            .then(|| self.finish(None))
            .flatten()
    }

    pub fn process_exited(&mut self, exit_code: i32) -> Option<CompletionResult> {
        if self.completed {
            return None;
        }
        match self.strategy {
            CompletionStrategy::ProcessExit => self.finish(Some(exit_code)),
            // Um processo que encerrou e não pode mais produzir o marcador/prompt
            // também finaliza a espera. O resultado conserva a estratégia ativa e
            // o exit code para que o executor classifique sucesso ou falha.
            CompletionStrategy::Sentinel { .. } | CompletionStrategy::PromptRegex { .. } => {
                self.finish(Some(exit_code))
            }
            CompletionStrategy::IdleTimeout { .. } => None,
        }
    }

    fn push_bounded(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
        if self.pending.len() > MAX_PENDING_BYTES {
            let remove = self.pending.len() - MAX_PENDING_BYTES;
            self.pending.drain(..remove);
        }
    }

    fn finish(&mut self, exit_code: Option<i32>) -> Option<CompletionResult> {
        self.completed = true;
        Some(CompletionResult {
            strategy: self.strategy.clone(),
            exit_code,
            inferred: self.strategy.inferred(),
        })
    }
}

fn find_sentinel(bytes: &[u8], expected_step_id: &str) -> Option<i32> {
    let mut cursor = 0;
    while cursor < bytes.len() {
        let relative_start = bytes[cursor..]
            .windows(SENTINEL_PREFIX.len())
            .position(|window| window == SENTINEL_PREFIX)?;
        let start = cursor + relative_start + SENTINEL_PREFIX.len();
        let remainder = &bytes[start..];
        let Some(end) = remainder
            .windows(SENTINEL_SUFFIX.len())
            .position(|window| window == SENTINEL_SUFFIX)
        else {
            return None;
        };
        if let Ok(payload) = std::str::from_utf8(&remainder[..end])
            && let Some((exit_code, step_id)) = payload.split_once(':')
            && step_id == expected_step_id
            && let Ok(exit_code) = exit_code.parse()
        {
            return Some(exit_code);
        }
        cursor = start + end + SENTINEL_SUFFIX.len();
    }
    None
}

#[derive(Debug, thiserror::Error)]
pub enum CompletionDetectorError {
    #[error("invalid prompt regex: {0}")]
    InvalidPromptRegex(#[from] regex::Error),
    #[error("sentinel stepId cannot be empty")]
    EmptyStepId,
    #[error("idle timeout must be greater than zero")]
    ZeroIdleTimeout,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_exit_is_authoritative_and_preserves_failure_code() {
        let now = Instant::now();
        let mut detector = CompletionDetector::new(CompletionStrategy::ProcessExit, now).unwrap();
        let result = detector.process_exited(7).unwrap();
        assert_eq!(result.exit_code, Some(7));
        assert_eq!(result.succeeded(), Some(false));
        assert!(!result.inferred);
        assert!(detector.process_exited(0).is_none());
    }

    #[test]
    fn detects_a_sentinel_split_at_arbitrary_byte_boundaries() {
        let now = Instant::now();
        let strategy = CompletionStrategy::Sentinel {
            step_id: "step-42".into(),
        };
        let mut detector = CompletionDetector::new(strategy, now).unwrap();
        assert!(
            detector
                .terminal_output(b"work\r\n<<<ORCH_DO", now)
                .is_none()
        );
        let result = detector
            .terminal_output(b"NE:0:step-42>>>\r\n", now)
            .unwrap();
        assert_eq!(result.exit_code, Some(0));
        assert_eq!(result.succeeded(), Some(true));
    }

    #[test]
    fn ignores_a_valid_sentinel_for_another_step() {
        let now = Instant::now();
        let strategy = CompletionStrategy::Sentinel {
            step_id: "expected".into(),
        };
        let mut detector = CompletionDetector::new(strategy, now).unwrap();
        assert!(
            detector
                .terminal_output(b"<<<ORCH_DONE:0:other>>>", now)
                .is_none()
        );
        assert!(
            detector
                .terminal_output(b"<<<ORCH_DONE:0:expected>>>", now)
                .is_some()
        );
    }

    #[test]
    fn prompt_regex_matches_across_reads() {
        let now = Instant::now();
        let strategy = CompletionStrategy::PromptRegex {
            pattern: r"fake-agent>\s*$".into(),
        };
        let mut detector = CompletionDetector::new(strategy, now).unwrap();
        assert!(detector.terminal_output(b"fake-ag", now).is_none());
        assert!(detector.terminal_output(b"ent> ", now).is_some());
    }

    #[test]
    fn idle_requires_terminal_and_filesystem_to_be_quiet() {
        let start = Instant::now();
        let strategy = CompletionStrategy::IdleTimeout { quiet_ms: 2_000 };
        let mut detector = CompletionDetector::new(strategy, start).unwrap();
        detector.filesystem_activity(start + Duration::from_secs(1));
        assert!(detector.tick(start + Duration::from_secs(2)).is_none());
        let result = detector.tick(start + Duration::from_secs(3)).unwrap();
        assert!(result.inferred);
    }

    #[test]
    fn rejects_invalid_configuration() {
        let now = Instant::now();
        assert!(
            CompletionDetector::new(CompletionStrategy::IdleTimeout { quiet_ms: 0 }, now).is_err()
        );
        assert!(
            CompletionDetector::new(
                CompletionStrategy::PromptRegex {
                    pattern: "[".into()
                },
                now
            )
            .is_err()
        );
        assert!(
            CompletionDetector::new(
                CompletionStrategy::Sentinel {
                    step_id: " ".into()
                },
                now
            )
            .is_err()
        );
    }
}
