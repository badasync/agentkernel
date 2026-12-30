use ak_core::EventPayload;
use serde_json::Value;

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
        let mut value = serde_json::to_value(payload)?;
        self.redact_value(&mut value)?;
        Ok(serde_json::from_value(value)?)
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
                let original = std::mem::take(values);
                for (key, mut value) in original {
                    self.redact_value(&mut value)?;
                    let key = self.redact_text(&key);
                    if values.insert(key.clone(), value).is_some() {
                        return Err(RuntimeError::RedactionCollision(key));
                    }
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
        Ok(())
    }

    #[must_use]
    pub fn redact_text(&self, text: &str) -> String {
        let mut output = String::with_capacity(text.len());
        let mut offset = 0;
        while offset < text.len() {
            let remainder = &text[offset..];
            let next = self
                .secrets
                .iter()
                .filter_map(|secret| {
                    remainder
                        .find(secret)
                        .map(|position| (position, secret.len()))
                })
                .min_by(|left, right| left.0.cmp(&right.0).then_with(|| right.1.cmp(&left.1)));
            match next {
                Some((position, length)) => {
                    output.push_str(&remainder[..position]);
                    output.push_str(REDACTION_MARKER);
                    offset += position + length;
                }
                None => {
                    output.push_str(remainder);
                    break;
                }
            }
        }
        output
    }
}
