//! Live inputs to durable scheduling. Never invoke these during replay.
use ak_core::retry::{Decision, RetryError};
use time::OffsetDateTime;

pub trait Clock {
    fn now_utc(&self) -> OffsetDateTime;
}

pub trait RngSource {
    fn next_u64(&mut self) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_utc(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }
}

pub struct SystemRng;

impl RngSource for SystemRng {
    fn next_u64(&mut self) -> u64 {
        // UUIDv4 uses system randomness. Skip version and variant bits
        // entirely by omitting bytes 6 through 8.
        let b = uuid::Uuid::new_v4().into_bytes();
        u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[14], b[15]])
    }
}

/// Draw until an unbiased decision is available, with bounded work even
/// for a broken source. Use the same clock sample and counters for all draws.
/// Record the accepted sample and decision in one scheduler transaction.
pub fn sample_decision(
    rng: &mut impl RngSource,
    mut decide: impl FnMut(u64) -> Result<Decision, RetryError>,
) -> Result<(u64, Decision), RetryError> {
    for _ in 0..16 {
        let sample = rng.next_u64();
        match decide(sample) {
            Err(RetryError::Resample) => continue,
            result => return result.map(|decision| (sample, decision)),
        }
    }
    Err(RetryError::Resample)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ak_core::retry::{Failure, RetryPolicy};

    struct FixedClock;
    impl Clock for FixedClock {
        fn now_utc(&self) -> OffsetDateTime {
            OffsetDateTime::UNIX_EPOCH
        }
    }

    #[derive(Default)]
    struct Draws(u64);

    impl RngSource for Draws {
        fn next_u64(&mut self) -> u64 {
            self.0 += 1;
            if self.0 == 1 { u64::MAX } else { self.0 }
        }
    }

    #[test]
    fn rejected_draw_is_replaced_and_recorded_sample_replays_without_rng() {
        let now = FixedClock.now_utc();
        let decide = |sample| {
            RetryPolicy::default().decide(
                Failure::Retryable {
                    retry_after_ms: None,
                },
                1,
                1,
                now,
                None,
                sample,
            )
        };
        let (sample, decision) = sample_decision(&mut Draws::default(), decide).unwrap();
        assert_eq!(sample, 2);
        assert_eq!(
            decision,
            Decision::RetryAt(now + time::Duration::milliseconds(2))
        );
        assert_eq!(decide(sample), Ok(decision));
    }

    #[test]
    fn resampling_is_bounded_and_other_errors_propagate_immediately() {
        let mut rng = Draws::default();
        assert_eq!(
            sample_decision(&mut rng, |_| Err(RetryError::Resample)),
            Err(RetryError::Resample)
        );
        assert_eq!(rng.0, 16);
        assert_eq!(
            sample_decision(&mut rng, |_| Err(RetryError::InvalidAttempt)),
            Err(RetryError::InvalidAttempt)
        );
        assert_eq!(rng.0, 17);
    }
}
