use ak_core::EventPayload;
use serde_json::{Map, Value};

use crate::RuntimeError;

pub const REDACTION_MARKER: &str = "[REDACTED]";

#[derive(Clone, Debug)]
pub struct SecretRedactor {
    secrets: Vec<String>,
}

impl SecretRedactor {
    pub fn new(mut secrets: Vec<String>) -> Result<Self, RuntimeError> {
        if secrets.iter().any(String::is_empty) {
            return Err(RuntimeError::EmptySecret);
        }
        secrets.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
        secrets.dedup();
        Ok(Self { secrets })
    }

    pub fn redact_payload(&self, payload: &EventPayload) -> Result<EventPayload, RuntimeError> {
        let mut redacted = payload.clone();
        match &mut redacted {
            EventPayload::RunStarted { objective } => {
                *objective = self.redact_text(objective);
            }
            EventPayload::ModelRequested {
                provider,
                model,
                prompt,
            } => {
                *provider = self.redact_text(provider);
                *model = self.redact_text(model);
                *prompt = self.redact_text(prompt);
            }
            EventPayload::ModelResponded {
                provider,
                model,
                response,
            } => {
                *provider = self.redact_text(provider);
                *model = self.redact_text(model);
                *response = self.redact_text(response);
            }
            EventPayload::ToolProposed { tool, input }
            | EventPayload::ToolStarted { tool, input } => {
                *tool = self.redact_text(tool);
                self.redact_value(input)?;
            }
            EventPayload::ToolCompleted { tool, output } => {
                *tool = self.redact_text(tool);
                self.redact_value(output)?;
            }
            EventPayload::ToolFailed { tool, error } => {
                *tool = self.redact_text(tool);
                *error = self.redact_text(error);
            }
            EventPayload::CheckpointSaved { checkpoint_id, .. } => {
                *checkpoint_id = self.redact_text(checkpoint_id);
            }
            EventPayload::RunCompleted { outcome } => {
                *outcome = self.redact_text(outcome);
            }
            EventPayload::RunFailed { error } => {
                *error = self.redact_text(error);
            }
            EventPayload::RunCancelled { reason } => {
                *reason = self.redact_text(reason);
            }
        }
        Ok(redacted)
    }

    pub fn redact_value(&self, value: &mut Value) -> Result<(), RuntimeError> {
        match value {
            Value::String(text) => *text = self.redact_text(text),
            Value::Array(values) => {
                for value in values {
                    self.redact_value(value)?;
                }
            }
            Value::Object(values) => {
                let mut rebuilt = Map::with_capacity(values.len());
                for (key, value) in values.iter() {
                    let mut redacted_value = value.clone();
                    self.redact_value(&mut redacted_value)?;
                    let redacted_key = self.redact_text(key);
                    if rebuilt
                        .insert(redacted_key.clone(), redacted_value)
                        .is_some()
                    {
                        return Err(RuntimeError::RedactionCollision(redacted_key));
                    }
                }
                *values = rebuilt;
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
        Ok(())
    }

    #[must_use]
    pub fn redact_text(&self, text: &str) -> String {
        if self.secrets.is_empty() || text.is_empty() {
            return text.to_owned();
        }
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for secret in &self.secrets {
            let mut search_from = 0;
            while search_from < text.len() {
                let Some(rel) = text[search_from..].find(secret.as_str()) else {
                    break;
                };
                let start = search_from + rel;
                let end = start + secret.len();
                spans.push((start, end));
                let step = text[start..].chars().next().map_or(1, char::len_utf8);
                search_from = start + step;
            }
        }
        if spans.is_empty() {
            return text.to_owned();
        }
        spans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
        for (start, end) in spans {
            if let Some(last) = merged.last_mut()
                && start < last.1
            {
                last.1 = last.1.max(end);
            } else {
                merged.push((start, end));
            }
        }
        let mut output = String::with_capacity(text.len());
        let mut cursor = 0;
        for (start, end) in merged {
            output.push_str(&text[cursor..start]);
            output.push_str(REDACTION_MARKER);
            cursor = end;
        }
        output.push_str(&text[cursor..]);
        output
    }
}
