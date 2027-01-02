use super::{Invalid, valid_id};
use serde::{
    Deserialize, Serialize,
    de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor},
};
use std::collections::BTreeSet;

pub const MAX_FRAME: usize = 4096;
pub const MAX_FRAMES: u32 = 256;
pub const MAX_STREAM: usize = 256 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolProposal {
    pub call_id: String,
    pub name: String,
    pub version: u16,
    pub arguments: String,
}
impl ToolProposal {
    pub fn validate(&self) -> Result<(), Invalid> {
        if !valid_id(&self.call_id)
            || !valid_id(&self.name)
            || self.version == 0
            || self.arguments.len() > MAX_FRAME
            || !self.arguments.trim_start().starts_with('{')
        {
            return Err(Invalid::Tool);
        }
        let mut de = serde_json::Deserializer::from_str(&self.arguments);
        Json(0)
            .deserialize(&mut de)
            .and_then(|()| de.end())
            .map_err(|_| Invalid::Tool)
    }
}

// Parsing into a Value alone would erase duplicate names before validation.
struct Json(u8);
impl<'de> DeserializeSeed<'de> for Json {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        if self.0 > 32 {
            return Err(de::Error::custom("depth"));
        }
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Json {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("bounded JSON")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let mut keys = BTreeSet::new();
        while let Some(k) = map.next_key::<String>()? {
            if !keys.insert(k) {
                return Err(de::Error::custom("duplicate field"));
            }
            map.next_value_seed(Json(self.0 + 1))?;
        }
        Ok(())
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        while seq.next_element_seed(Json(self.0 + 1))?.is_some() {}
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
}

/// Cached and reasoning counters are subsets of input and output.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cached_input: u64,
    pub reasoning_output: u64,
}
impl Usage {
    pub fn validate_after(self, last: Self) -> Result<(), Invalid> {
        if self.cached_input > self.input
            || self.reasoning_output > self.output
            || self.input < last.input
            || self.output < last.output
            || self.cached_input < last.cached_input
            || self.reasoning_output < last.reasoning_output
        {
            return Err(Invalid::Usage);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub sequence: u32,
    pub delta: Delta,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(tag = "kind", content = "body")]
pub enum Delta {
    Text(String),
    Tool(ToolProposal),
    Usage(Usage),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FinishReason {
    Stop,
    Tool,
    Length,
    Refusal,
    Filtered,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terminal {
    pub reason: FinishReason,
    pub usage: Usage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FailureKind {
    InvalidInput,
    Unsupported,
    Authentication,
    Authorization,
    Quota,
    Throttled,
    Overloaded,
    Transport,
    Timeout,
    Protocol,
    Cancelled,
    Capacity,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Dispatch {
    Unsent,
    Rejected,
    Confirmed,
    Unknown,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Billing {
    NoCharge,
    Reported(Usage),
    Unknown,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderFailure {
    pub kind: FailureKind,
    pub dispatch: Dispatch,
    pub billing: Billing,
    pub retry_after_ms: Option<u64>,
    pub request_id: Option<String>,
}
impl ProviderFailure {
    /// Eligibility only. The scheduler still enforces cooldown and budgets.
    pub fn retry_candidate(&self) -> bool {
        matches!(self.dispatch, Dispatch::Unsent | Dispatch::Rejected)
            && self.billing == Billing::NoCharge
            && matches!(
                self.kind,
                FailureKind::Throttled
                    | FailureKind::Overloaded
                    | FailureKind::Transport
                    | FailureKind::Timeout
                    | FailureKind::Capacity
            )
    }
}

/// Derived from the recorded prefix. Mutations validate before advancing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StreamState {
    count: u32,
    bytes: usize,
    text: String,
    proposal: Option<ToolProposal>,
    usage: Usage,
    terminal: Option<Terminal>,
}
impl StreamState {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn count(&self) -> u32 {
        self.count
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn terminal(&self) -> Option<Terminal> {
        self.terminal
    }
    pub fn usage(&self) -> Usage {
        self.usage
    }
    pub fn proposal(&self) -> Option<&ToolProposal> {
        self.terminal.filter(|t| t.reason == FinishReason::Tool)?;
        self.proposal.as_ref()
    }
    pub fn push(&mut self, f: &Frame) -> Result<(), Invalid> {
        if self.terminal.is_some() || f.sequence != self.count + 1 {
            return Err(Invalid::Protocol);
        }
        if self.count >= MAX_FRAMES {
            return Err(Invalid::Limit);
        }
        match &f.delta {
            Delta::Text(t) if t.len() > MAX_FRAME => return Err(Invalid::Limit),
            Delta::Text(t) if t.is_empty() || self.proposal.is_some() => {
                return Err(Invalid::Protocol);
            }
            Delta::Tool(_) if self.proposal.is_some() => return Err(Invalid::Protocol),
            Delta::Tool(t) => t.validate()?,
            Delta::Usage(u) => u.validate_after(self.usage)?,
            _ => {}
        }
        let size = serde_json::to_vec(f).map_err(|_| Invalid::Protocol)?.len();
        if size > MAX_FRAME || self.bytes + size > MAX_STREAM {
            return Err(Invalid::Limit);
        }
        match &f.delta {
            Delta::Text(t) => self.text.push_str(t),
            Delta::Tool(t) => self.proposal = Some(t.clone()),
            Delta::Usage(u) => self.usage = *u,
        }
        self.bytes += size;
        self.count += 1;
        Ok(())
    }
    pub fn finish(&mut self, t: &Terminal) -> Result<(), Invalid> {
        if self.terminal.is_some()
            || (t.reason == FinishReason::Tool) != self.proposal.is_some()
            || (t.reason == FinishReason::Stop && self.text.is_empty())
        {
            return Err(Invalid::Protocol);
        }
        t.usage.validate_after(self.usage)?;
        self.usage = t.usage;
        self.terminal = Some(*t);
        Ok(())
    }
}
