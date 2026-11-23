use crate::ErrorCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct Failure {
    pub exit: u8,
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub details: Value,
}

impl Failure {
    pub fn new(exit: u8, code: &str, message: impl Into<String>) -> Self {
        Self {
            exit,
            code: code.into(),
            message: message.into(),
            details: Value::Null,
        }
    }

    pub fn from_code(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(code.exit_code(), code.as_str(), message)
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    pub fn report(&self, operation: Option<&str>) -> Value {
        let mut report = json!({
            "schema_version": 1,
            "status": "error",
            "operation": operation,
            "outputs": [],
            "error": {"code": self.code, "message": self.message},
            "suggestions": []
        });
        if let Some(details) = self.details.as_object()
            && let Some(target) = report.as_object_mut()
        {
            target.extend(details.clone());
        }
        report
    }
}
