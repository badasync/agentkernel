use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! define_id {
    ($name:ident) => {
        #[derive(
            Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
        )]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            #[must_use]
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            #[must_use]
            pub const fn from_uuid(value: Uuid) -> Self {
                Self(value)
            }

            #[must_use]
            pub const fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(formatter)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(value).map(Self)
            }
        }
    };
}

define_id!(RunId);
define_id!(EventId);
define_id!(CorrelationId);

impl CorrelationId {
    #[must_use]
    pub fn for_run(run_id: RunId) -> Self {
        Self::from_uuid(run_id.as_uuid())
    }
}

define_id!(WorkflowId);
define_id!(TaskId);
define_id!(ActionId);
define_id!(AttemptId);
define_id!(CheckpointId);
define_id!(WorkerId);
define_id!(LeaseToken);

/// Workflow-scoped identity. Compare the canonical action parameter digest
/// separately on reuse so that a parameter change cannot turn into a cache miss.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IdempotencyKey {
    pub workflow_id: WorkflowId,
    pub key_digest: [u8; 32],
}

impl IdempotencyKey {
    pub fn new(workflow_id: WorkflowId, key_material: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        Self {
            workflow_id,
            key_digest: Sha256::digest(key_material).into(),
        }
    }
}
