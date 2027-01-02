//! Pure provider requests, context selection and normalized stream contracts.
use crate::{EventId, RunId, WorkflowId};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
mod stream;
pub use stream::*;

pub const MAX_REQUEST: usize = 65536;
pub const MAX_MESSAGES: usize = 128;
pub const MAX_HISTORY: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Invalid {
    #[error("provider or model capability mismatch")]
    Capability,
    #[error("invalid message history or reference")]
    History,
    #[error("protected context exceeds request limits")]
    Context,
    #[error("provider resource limit exceeded")]
    Limit,
    #[error("invalid tool proposal")]
    Tool,
    #[error("invalid stream order or terminal result")]
    Protocol,
    #[error("missing or inconsistent usage")]
    Usage,
    #[error("sensitive data cannot be recorded safely")]
    Sensitive,
}
fn valid_id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub provider: String,
    pub model: String,
    pub revision: u32,
    pub context_tokens: u64,
    pub max_output_tokens: u64,
    pub streaming: bool,
    pub tools: bool,
    pub usage: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageId {
    pub event: EventId,
    pub index: u16,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageRef {
    pub workflow: WorkflowId,
    pub run: RunId,
    pub id: MessageId,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub id: MessageId,
    pub content: Content,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(tag = "role", content = "body")]
pub enum Content {
    System(String),
    User(String),
    Assistant {
        text: String,
        proposal: Option<ToolProposal>,
    },
    Tool {
        call_id: String,
        result: String,
    },
}
/// The version pins the schema in the trusted registry.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSpec {
    pub name: String,
    pub version: u16,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub provider: String,
    pub model: String,
    pub revision: u32,
    pub messages: Vec<Message>,
    pub max_output_tokens: u64,
    pub streaming: bool,
    pub tools: Vec<ToolSpec>,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum ContextPolicy {
    #[default]
    Reject,
    TruncateOldestCompleteGroup,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub request: Request,
    pub policy: ContextPolicy,
    pub omitted_groups: u16,
    pub counter_revision: u32,
    pub input_bound: u64,
    pub digest: [u8; 32],
}
/// One token per encoded request byte, exclusively for the local fixture.
pub fn fixture_bound(request: &Request) -> Option<u64> {
    Some(serde_json::to_vec(request).ok()?.len() as u64)
}

impl Request {
    pub fn supports(&self, t: &ToolProposal) -> bool {
        self.tools
            .iter()
            .any(|s| s.name == t.name && s.version == t.version)
    }
    /// Resolve against a verified lineage, oldest first. The lookup must
    /// expose only committed blocks of the authorized prefix.
    pub fn resolve(
        workflow: WorkflowId,
        lineage: &[RunId],
        refs: &[MessageRef],
        mut lookup: impl FnMut(MessageRef) -> Option<Message>,
    ) -> Result<Vec<Message>, Invalid> {
        if refs.len() > MAX_HISTORY || lineage.len() > 65536 {
            return Err(Invalid::Limit);
        }
        if lineage.iter().collect::<BTreeSet<_>>().len() != lineage.len() {
            return Err(Invalid::History);
        }
        let mut allowed = lineage;
        let mut seen = BTreeSet::new();
        refs.iter()
            .map(|&r| {
                if r.workflow != workflow || !seen.insert(r.id) {
                    return Err(Invalid::History);
                }
                let i = allowed
                    .iter()
                    .position(|&id| id == r.run)
                    .ok_or(Invalid::History)?;
                allowed = &allowed[i..];
                lookup(r).filter(|m| m.id == r.id).ok_or(Invalid::History)
            })
            .collect()
    }

    fn groups(&self, caps: &Capabilities) -> Result<(usize, Vec<usize>), Invalid> {
        if !valid_id(&self.provider)
            || !valid_id(&self.model)
            || self.revision == 0
            || self.provider != caps.provider
            || self.model != caps.model
            || self.revision != caps.revision
            || self.streaming && !caps.streaming
            || !caps.usage
            || !self.tools.is_empty() && !caps.tools
            || self.max_output_tokens == 0
            || self.max_output_tokens > caps.max_output_tokens
            || self.tools.len() > 16
        {
            return Err(Invalid::Capability);
        }
        let mut names = BTreeSet::new();
        for s in &self.tools {
            if !valid_id(&s.name) || s.version == 0 || !names.insert(&s.name) {
                return Err(Invalid::Tool);
            }
        }
        if self.messages.len() > MAX_HISTORY {
            return Err(Invalid::Limit);
        }
        let mut ids = BTreeSet::new();
        let mut calls = BTreeSet::new();
        let mut pending = None;
        let mut active = false;
        let mut pinned = 0;
        let mut ends = Vec::new();
        let mut bytes = 0usize;
        for (i, m) in self.messages.iter().enumerate() {
            if !ids.insert(m.id) || m.id.event.as_uuid().is_nil() {
                return Err(Invalid::History);
            }
            let text = match &m.content {
                Content::System(text) if i == pinned => {
                    pinned += 1;
                    text
                }
                Content::User(text) if !active => {
                    active = true;
                    text
                }
                Content::Assistant { text, proposal } if active && pending.is_none() => {
                    if let Some(t) = proposal {
                        t.validate()?;
                        if !self.supports(t) || !calls.insert(&t.call_id) {
                            return Err(Invalid::Tool);
                        }
                        pending = Some(&t.call_id);
                        bytes += t.arguments.len();
                    } else {
                        active = false;
                        ends.push(i + 1);
                    }
                    text
                }
                Content::Tool { call_id, result } if pending == Some(call_id) => {
                    pending = None;
                    result
                }
                _ => return Err(Invalid::History),
            };
            if text.is_empty() && pending.is_none() {
                return Err(Invalid::History);
            }
            if text.len() > MAX_REQUEST {
                return Err(Invalid::Limit);
            }
            bytes += text.len();
            if bytes > 16 * 1024 * 1024 {
                return Err(Invalid::Limit);
            }
        }
        if !active || pending.is_some() {
            return Err(Invalid::History);
        }
        Ok((pinned, ends))
    }

    /// The versioned counter must conservatively bound wire roles, schemas
    /// and protocol overhead. A missing bound fails closed.
    pub fn select(
        mut self,
        caps: &Capabilities,
        policy: ContextPolicy,
        counter_revision: u32,
        bound: impl Fn(&Request) -> Option<u64>,
    ) -> Result<Selection, Invalid> {
        if counter_revision == 0 {
            return Err(Invalid::Capability);
        }
        let (pinned, ends) = self.groups(caps)?;
        let mut sizes = Vec::with_capacity(self.messages.len());
        for m in &self.messages {
            sizes.push(serde_json::to_vec(m).map_err(|_| Invalid::History)?.len() + 1)
        }
        let mut size = sizes.iter().sum::<usize>();
        let mut start = pinned;
        for (omitted, end) in std::iter::once(pinned).chain(ends).enumerate() {
            if omitted > 0 && policy == ContextPolicy::Reject {
                break;
            }
            size -= sizes[start..end].iter().sum::<usize>();
            self.messages.drain(pinned..pinned + end - start);
            start = end;
            if self.messages.len() > MAX_MESSAGES || size > MAX_REQUEST {
                continue;
            }
            let data = serde_json::to_vec(&self).map_err(|_| Invalid::Context)?;
            if data.len() > MAX_REQUEST {
                continue;
            }
            let input_bound = bound(&self).filter(|&n| n > 0).ok_or(Invalid::Context)?;
            if input_bound
                .checked_add(self.max_output_tokens)
                .is_some_and(|n| n <= caps.context_tokens)
            {
                return Ok(Selection {
                    request: self,
                    policy,
                    omitted_groups: omitted as u16,
                    counter_revision,
                    input_bound,
                    digest: Sha256::new()
                        .chain_update(b"ak.provider.request.v1\0")
                        .chain_update(data)
                        .finalize()
                        .into(),
                });
            }
        }
        Err(Invalid::Context)
    }
}
