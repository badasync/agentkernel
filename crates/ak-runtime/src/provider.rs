//! Live boundary for normalized provider updates. A store adapter owns
//! dispatch authorization, fencing, durable writes and terminal settlement.
use crate::REDACTION_MARKER;
use ak_core::{AttemptId, provider::*};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

/// Issued by the caller only after the matching dispatch transaction.
pub struct DispatchContext<'a> {
    pub attempt: AttemptId,
    pub cancelled: &'a AtomicBool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Update {
    Delta(Delta),
    Terminal(Terminal),
}

pub trait Provider {
    fn capabilities(&self) -> Capabilities;
    /// Each pull must observe cancellation and transport deadlines. Dropping
    /// the stream must close transport and must never schedule another call.
    fn start<'a>(
        &'a self,
        request: &'a Request,
        context: DispatchContext<'a>,
    ) -> Result<Updates<'a>, ProviderFailure>;
}
pub type Updates<'a> = Box<dyn Iterator<Item = Result<Update, ProviderFailure>> + 'a>;

#[derive(Clone, Copy, Debug, Default)]
pub struct ScriptedProvider;
impl Provider for ScriptedProvider {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            provider: "scripted".into(),
            model: "fixture".into(),
            revision: 1,
            context_tokens: 65536,
            max_output_tokens: 4096,
            streaming: true,
            tools: true,
            usage: true,
        }
    }
    fn start<'a>(
        &'a self,
        r: &'a Request,
        ctx: DispatchContext<'a>,
    ) -> Result<Updates<'a>, ProviderFailure> {
        let reject = |kind| ProviderFailure {
            kind,
            dispatch: Dispatch::Unsent,
            billing: Billing::NoCharge,
            request_id: None,
            retry_after_ms: None,
        };
        if ctx.cancelled.load(Ordering::Acquire) {
            return Err(reject(FailureKind::Cancelled));
        }
        let checked = r
            .clone()
            .select(
                &self.capabilities(),
                ContextPolicy::Reject,
                1,
                fixture_bound,
            )
            .map_err(|_| reject(FailureKind::InvalidInput))?;
        let (delta, reason) = match r.messages.last().map(|m| &m.content) {
            Some(Content::User(_)) => {
                let call = ToolProposal {
                    call_id: format!("fixture-{}", ctx.attempt),
                    name: "fixture.lookup".into(),
                    version: 1,
                    arguments: r#"{"key":"answer"}"#.into(),
                };
                if !r.supports(&call) {
                    return Err(reject(FailureKind::Unsupported));
                }
                (Delta::Tool(call), FinishReason::Tool)
            }
            Some(Content::Tool { result, .. }) => (
                Delta::Text(format!("Fixture result: {result}")),
                FinishReason::Stop,
            ),
            _ => return Err(reject(FailureKind::InvalidInput)),
        };
        let usage = Usage {
            input: checked.input_bound,
            output: 1,
            ..Usage::default()
        };
        Ok(Box::new(
            [
                Ok(Update::Delta(delta)),
                Ok(Update::Terminal(Terminal { reason, usage })),
            ]
            .into_iter(),
        ))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StreamError<E> {
    Invalid(Invalid),
    Provider(ProviderFailure),
    Cancelled,
    Sink(E),
}
impl<E> From<Invalid> for StreamError<E> {
    fn from(e: Invalid) -> Self {
        Self::Invalid(e)
    }
}

/// Keep only the suffix that could begin a registered secret. Retain the
/// coverage of overlapping matches across pulls without emitting plaintext.
struct Filter<'a> {
    secrets: &'a [String],
    width: usize,
    pending: String,
    covered: usize,
}
impl<'a> Filter<'a> {
    fn new(secrets: &'a [String]) -> Result<Self, Invalid> {
        if secrets.len() > 32 || secrets.iter().any(|s| s.is_empty() || s.len() > 256) {
            return Err(Invalid::Sensitive);
        }
        Ok(Self {
            secrets,
            width: secrets.iter().map(String::len).max().unwrap_or(1),
            pending: String::new(),
            covered: 0,
        })
    }
    fn contains(&self, s: &str) -> bool {
        self.secrets.iter().any(|secret| s.contains(secret))
    }
    fn sensitive(&self, v: &Value) -> bool {
        match v {
            Value::String(s) => self.contains(s),
            Value::Array(a) => a.iter().any(|x| self.sensitive(x)),
            Value::Object(m) => m.iter().any(|(k, x)| self.contains(k) || self.sensitive(x)),
            _ => false,
        }
    }
    fn clean(&mut self, text: &str, done: bool) -> Result<String, Invalid> {
        self.pending.push_str(text);
        let mut out = String::new();
        let mut offset = 0;
        for (i, ch) in self.pending.char_indices() {
            let rest = &self.pending[i..];
            if !done && rest.len() < self.width {
                break;
            }
            let length = self
                .secrets
                .iter()
                .filter(|s| rest.starts_with(s.as_str()))
                .map(String::len)
                .max()
                .unwrap_or(0);
            if self.covered == 0 {
                if length == 0 {
                    out.push(ch)
                } else {
                    out.push_str(REDACTION_MARKER)
                }
            }
            self.covered = self.covered.max(length).saturating_sub(ch.len_utf8());
            offset = i + ch.len_utf8();
            if out.len() > MAX_STREAM {
                return Err(Invalid::Limit);
            }
        }
        self.pending.drain(..offset);
        Ok(out)
    }
}

/// Consume one bounded stream with synchronous backpressure. The sink must
/// acknowledge each durable frame before returning. Never act on a proposal
/// until this returns success and the terminal transaction commits.
pub fn consume<E>(
    request: &Request,
    updates: impl IntoIterator<Item = Result<Update, ProviderFailure>>,
    cancelled: &AtomicBool,
    secrets: &[String],
    mut sink: impl FnMut(&Frame) -> Result<(), E>,
) -> Result<StreamState, StreamError<E>> {
    let mut filter = Filter::new(secrets)?;
    let mut state = StreamState::default();
    let mut buffered = String::new();
    let mut raw = 0;
    let mut terminal = false;
    let mut called = false;
    let mut iter = updates.into_iter();
    for index in 0..=4096 {
        if cancelled.load(Ordering::Acquire) {
            return Err(StreamError::Cancelled);
        }
        let Some(item) = iter.next() else {
            return if terminal {
                Ok(state)
            } else {
                Err(Invalid::Protocol.into())
            };
        };
        if terminal {
            return Err(Invalid::Protocol.into());
        }
        if index == 4096 {
            return Err(Invalid::Limit.into());
        }
        let update = item.map_err(|mut e| {
            if e.request_id.as_ref().is_some_and(|id| {
                id.len() > 128 || filter.contains(id) || id.chars().any(char::is_control)
            }) {
                e.request_id = None
            }
            StreamError::Provider(e)
        })?;
        let mut emit = |delta| -> Result<(), StreamError<E>> {
            if cancelled.load(Ordering::Acquire) {
                return Err(StreamError::Cancelled);
            }
            let f = Frame {
                sequence: state.count() + 1,
                delta,
            };
            state.push(&f)?;
            sink(&f).map_err(StreamError::Sink)
        };
        let text = match &update {
            Update::Delta(Delta::Text(t)) => {
                if called || t.is_empty() {
                    return Err(Invalid::Protocol.into());
                }
                if t.len() > MAX_REQUEST {
                    return Err(Invalid::Limit.into());
                }
                raw += t.len();
                if raw > MAX_STREAM {
                    return Err(Invalid::Limit.into());
                }
                filter.clean(t, false)?
            }
            Update::Delta(Delta::Usage(_)) => String::new(),
            _ => filter.clean("", true)?,
        };
        // Bound the worst-case JSON escaped size even for control characters.
        buffered.push_str(&text);
        if matches!(update, Update::Delta(Delta::Text(_))) && buffered.len() < 1024 {
            continue;
        }
        let mut remaining = buffered.as_str();
        while !remaining.is_empty() {
            let mut split = remaining.len().min(3900);
            while !remaining.is_char_boundary(split) {
                split -= 1
            }
            if remaining[..split]
                .bytes()
                .any(|b| b < 32 || matches!(b, b'"' | b'\\'))
            {
                split = split.min(640);
                while !remaining.is_char_boundary(split) {
                    split -= 1
                }
            }
            emit(Delta::Text(remaining[..split].to_owned()))?;
            remaining = &remaining[split..];
        }
        buffered.clear();
        match update {
            Update::Delta(Delta::Text(_)) => {}
            Update::Delta(Delta::Tool(t)) => {
                t.validate()?;
                let duplicate=request.messages.iter().any(|m|{
 matches!(&m.content,Content::Assistant{proposal:Some(p),..} if p.call_id==t.call_id)
 });
                if !request.supports(&t) || duplicate {
                    return Err(Invalid::Tool.into());
                }
                if filter.contains(&t.call_id)
                    || filter.contains(&t.name)
                    || filter.contains(&t.arguments)
                    || filter
                        .sensitive(&serde_json::from_str(&t.arguments).map_err(|_| Invalid::Tool)?)
                {
                    return Err(Invalid::Sensitive.into());
                }
                emit(Delta::Tool(t))?;
                called = true;
            }
            Update::Delta(Delta::Usage(u)) => emit(Delta::Usage(u))?,
            Update::Terminal(t) => {
                state.finish(&t)?;
                terminal = true;
            }
        }
    }
    Err(Invalid::Limit.into())
}
