use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklogEntry {
    pub tick: i64,
    pub speaker: Option<String>,
    pub text: String,
    pub signature: String,
}

impl BacklogEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "tick": self.tick,
            "speaker": self.speaker,
            "text": self.text,
            "signature": self.signature,
        })
    }
    pub fn from_json(value: &Value) -> Option<Self> {
        let text = value.get("text").and_then(Value::as_str)?.to_string();
        let speaker = value
            .get("speaker")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        let signature = value
            .get("signature")
            .and_then(Value::as_str)
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{}|{}", speaker.clone().unwrap_or_default(), text));
        Some(Self {
            tick: value.get("tick").and_then(Value::as_i64).unwrap_or(0),
            speaker,
            text,
            signature,
        })
    }
    pub fn label(&self) -> String {
        match &self.speaker {
            Some(speaker) if !speaker.is_empty() => {
                format!("{}: {}", speaker, self.text.replace('\n', " / "))
            }
            _ => self.text.replace('\n', " / "),
        }
    }
}

/// Convenience label preserving explicit newlines and the speaker prefix.
impl BacklogEntry {
    pub fn display_label(&self) -> String {
        match &self.speaker {
            Some(speaker) if !speaker.is_empty() => format!("{speaker}: {}", self.text),
            _ => self.text.clone(),
        }
    }
}
