//! Canonical, bounded input for the local mock executor. No arbitrary tool data.
use crate::{AttemptId, EventId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct MockAction {
    pub value: i64,
    pub non_idempotent: bool,
    pub transient_failures: u8,
    pub permanent_failure: bool,
}

impl MockAction {
    /// Versioned, fixed-width encoding independent of JSON field order.
    pub fn fingerprint(self) -> [u8; 32] {
        Sha256::new()
            .chain_update(b"ak.mock.v1\0")
            .chain_update(self.value.to_be_bytes())
            .chain_update([
                self.non_idempotent as u8,
                self.transient_failures,
                self.permanent_failure as u8,
            ])
            .finalize()
            .into()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ActionRecord {
    pub input: MockAction,
    pub attempts: u32,
    pub latest: Option<AttemptId>,
    pub completion: Option<EventId>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Outcome {
    Completed,
    Failed,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Resolution {
    Completed,
    Failed,
    Retry,
}
