//! Pure retry decisions. Replay supplies the committed failure, counters,
//! time and accepted sample. No clock or random generator runs here.

use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime, UtcOffset};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PolicyFields")]
pub struct RetryPolicy {
    /// Includes the initial dispatch. One disables retries.
    pub max_attempts: u32,
    pub initial_delay_ms: u64,
    pub multiplier: u32,
    pub max_delay_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyFields {
    max_attempts: u32,
    initial_delay_ms: u64,
    multiplier: u32,
    max_delay_ms: u64,
}

impl TryFrom<PolicyFields> for RetryPolicy {
    type Error = RetryError;

    fn try_from(fields: PolicyFields) -> Result<Self, Self::Error> {
        let policy = Self {
            max_attempts: fields.max_attempts,
            initial_delay_ms: fields.initial_delay_ms,
            multiplier: fields.multiplier,
            max_delay_ms: fields.max_delay_ms,
        };
        policy.validate()?;
        Ok(policy)
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            initial_delay_ms: 100,
            multiplier: 2,
            max_delay_ms: 60_000,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Failure {
    Retryable { retry_after_ms: Option<u64> },
    Permanent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Decision {
    RetryAt(#[serde(with = "time::serde::rfc3339")] OffsetDateTime),
    Stop(StopReason),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum StopReason {
    CancellationRequested,
    Permanent,
    AttemptsExhausted,
    BudgetExhausted,
    DeadlineExceeded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RetryError {
    #[error(
        "retry policy requires 1..=256 attempts, positive multiplier and 1 <= initial_delay_ms <= max_delay_ms <= 86400000"
    )]
    InvalidPolicy,
    #[error("failed attempt must be within 1..=max_attempts")]
    InvalidAttempt,
    #[error("retry timestamps must be UTC and representable")]
    InvalidTime,
    #[error("sample outside the uniform range, draw another sample")]
    Resample,
}

impl RetryPolicy {
    pub fn validate(self) -> Result<(), RetryError> {
        if !(1..=256).contains(&self.max_attempts)
            || self.multiplier == 0
            || self.initial_delay_ms == 0
            || self.initial_delay_ms > self.max_delay_ms
            || self.max_delay_ms > 86_400_000
        {
            return Err(RetryError::InvalidPolicy);
        }
        Ok(())
    }

    /// `attempt` is the one-based number of the attempt that just failed.
    /// The caller must debit one workflow retry atomically with each RetryAt.
    /// Dispatch must check the deadline again, including after a restart.
    pub fn decide(
        self,
        failure: Failure,
        attempt: u32,
        remaining_retries: u32,
        now: OffsetDateTime,
        deadline: Option<OffsetDateTime>,
        sample: u64,
    ) -> Result<Decision, RetryError> {
        self.validate()?;
        if !(1..=self.max_attempts).contains(&attempt) {
            return Err(RetryError::InvalidAttempt);
        }
        if now.offset() != UtcOffset::UTC || deadline.is_some_and(|d| d.offset() != UtcOffset::UTC)
        {
            return Err(RetryError::InvalidTime);
        }
        let Failure::Retryable { retry_after_ms } = failure else {
            return Ok(Decision::Stop(StopReason::Permanent));
        };
        if attempt == self.max_attempts {
            return Ok(Decision::Stop(StopReason::AttemptsExhausted));
        }
        if remaining_retries == 0 {
            return Ok(Decision::Stop(StopReason::BudgetExhausted));
        }
        if deadline.is_some_and(|d| now >= d) {
            return Ok(Decision::Stop(StopReason::DeadlineExceeded));
        }

        let factor = u64::from(self.multiplier).saturating_pow(attempt - 1);
        let cap = self
            .initial_delay_ms
            .saturating_mul(factor)
            .min(self.max_delay_ms);
        // Discard the incomplete highest block of (cap + 1) values. Every
        // integer from zero through cap now has exactly as many preimages.
        let width = cap + 1;
        let excess = width.wrapping_neg() % width; // 2^64 modulo width
        if sample > u64::MAX - excess {
            return Err(RetryError::Resample);
        }
        let jitter = sample % width;
        let delay = jitter
            .max(retry_after_ms.unwrap_or(0))
            .min(self.max_delay_ms);
        let at = now
            .checked_add(Duration::milliseconds(delay as i64))
            .ok_or(RetryError::InvalidTime)?;
        if deadline.is_some_and(|d| at >= d) {
            return Ok(Decision::Stop(StopReason::DeadlineExceeded));
        }
        Ok(Decision::RetryAt(at))
    }
}

/// Immutable workflow limits inherited by every continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryConfig {
    pub policy: RetryPolicy,
    pub max_total_retries: u32,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub deadline_utc: Option<OffsetDateTime>,
}

impl RetryConfig {
    pub fn validate(self) -> Result<(), RetryError> {
        self.policy.validate()?;
        if self
            .deadline_utc
            .is_some_and(|t| t.offset() != UtcOffset::UTC)
        {
            return Err(RetryError::InvalidTime);
        }
        Ok(())
    }
}

/// Only the scheduler may classify an expired pure attempt as interrupted.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum RetryCause {
    Failed(Failure),
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailureReport {
    pub lease: crate::execution::Lease,
    pub attempt: crate::AttemptId,
    pub cause: RetryCause,
    pub sample: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
    const TRANSIENT: Failure = Failure::Retryable {
        retry_after_ms: None,
    };

    fn at(ms: i64) -> Decision {
        Decision::RetryAt(NOW + Duration::milliseconds(ms))
    }

    #[test]
    fn strict_policy_rejects_unsupported_values_and_fields() {
        let policy = RetryPolicy::default();
        let value = serde_json::to_value(policy).unwrap();
        assert_eq!(
            serde_json::from_value::<RetryPolicy>(value.clone()).unwrap(),
            policy
        );
        for (field, n) in [
            ("max_attempts", 0),
            ("max_attempts", 257),
            ("multiplier", 0),
            ("initial_delay_ms", 0),
            ("initial_delay_ms", 60_001),
            ("max_delay_ms", 86_400_001),
            ("unknown", 1),
        ] {
            let mut invalid = value.clone();
            invalid[field] = n.into();
            assert!(
                serde_json::from_value::<RetryPolicy>(invalid).is_err(),
                "{field}"
            );
        }
        let invalid = RetryPolicy {
            initial_delay_ms: 0,
            ..policy
        };
        assert_eq!(
            invalid.decide(TRANSIENT, 1, 1, NOW, None, 0),
            Err(RetryError::InvalidPolicy)
        );
        assert!(
            serde_json::from_str::<Failure>(r#"{"Retryable":{"retry_after_ms":1,"extra":1}}"#)
                .is_err()
        );
    }

    #[test]
    fn jitter_includes_both_endpoints_and_rejects_partial_block() {
        let policy = RetryPolicy {
            initial_delay_ms: 2,
            ..RetryPolicy::default()
        };
        let draw = |sample| policy.decide(TRANSIENT, 1, 1, NOW, None, sample);
        for sample in 0..6 {
            assert_eq!(draw(sample), Ok(at((sample % 3) as i64)));
        }
        assert_eq!(draw(u64::MAX - 1), Ok(at(2)));
        assert_eq!(draw(u64::MAX), Err(RetryError::Resample));
        let binary = RetryPolicy {
            initial_delay_ms: 1,
            ..policy
        };
        assert_eq!(
            binary.decide(TRANSIENT, 1, 1, NOW, None, u64::MAX),
            Ok(at(1))
        );
    }

    #[test]
    fn exponential_caps_and_retry_after_saturate_before_time_arithmetic() {
        let policy = RetryPolicy {
            max_attempts: 256,
            ..RetryPolicy::default()
        };
        let schedule = |attempt, hint, sample| {
            policy.decide(
                Failure::Retryable {
                    retry_after_ms: hint,
                },
                attempt,
                1,
                NOW,
                None,
                sample,
            )
        };
        assert_eq!(schedule(1, None, 101), Ok(at(0)));
        assert_eq!(schedule(2, None, 200), Ok(at(200)));
        assert_eq!(schedule(3, None, 400), Ok(at(400)));
        assert_eq!(schedule(255, None, 60_000), Ok(at(60_000)));
        assert_eq!(schedule(255, None, 60_001), Ok(at(0)));
        assert_eq!(schedule(1, Some(250), 0), Ok(at(250)));
        assert_eq!(schedule(1, Some(50), 100), Ok(at(100)));
        assert_eq!(schedule(1, Some(u64::MAX), 0), Ok(at(60_000)));
    }

    #[test]
    fn terminal_failures_and_exhaustion_do_not_request_another_draw() {
        let decide = |failure, attempt, budget| {
            RetryPolicy::default().decide(failure, attempt, budget, NOW, None, u64::MAX)
        };
        assert_eq!(
            decide(Failure::Permanent, 1, 1),
            Ok(Decision::Stop(StopReason::Permanent))
        );
        assert_eq!(
            decide(TRANSIENT, 1, 0),
            Ok(Decision::Stop(StopReason::BudgetExhausted))
        );
        assert_eq!(
            decide(TRANSIENT, 3, 1),
            Ok(Decision::Stop(StopReason::AttemptsExhausted))
        );
        for attempt in [0, 4] {
            assert_eq!(
                decide(TRANSIENT, attempt, 1),
                Err(RetryError::InvalidAttempt)
            );
        }
    }

    #[test]
    fn deadline_is_exclusive_and_invalid_times_fail_closed() {
        let decide =
            |now, deadline| RetryPolicy::default().decide(TRANSIENT, 1, 1, now, deadline, 100);
        for ms in [0, 99, 100] {
            assert_eq!(
                decide(NOW, Some(NOW + Duration::milliseconds(ms))),
                Ok(Decision::Stop(StopReason::DeadlineExceeded))
            );
        }
        assert_eq!(
            decide(NOW, Some(NOW + Duration::milliseconds(101))),
            Ok(at(100))
        );
        let non_utc = NOW.to_offset(time::macros::offset!(+01));
        assert_eq!(decide(non_utc, None), Err(RetryError::InvalidTime));
        assert_eq!(decide(NOW, Some(non_utc)), Err(RetryError::InvalidTime));
        assert_eq!(
            decide(time::PrimitiveDateTime::MAX.assume_utc(), None),
            Err(RetryError::InvalidTime)
        );
    }
}
