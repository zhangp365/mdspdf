use crate::{ErrorCode, PageNumber};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Serialize)]
pub struct RenderedPage {
    pub page: PageNumber,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct LineRange {
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Serialize)]
pub struct DocumentPageLocation {
    pub page: u32,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<LineRange>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HeadingLocation {
    pub level: u8,
    pub text: String,
    pub page: u32,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct TableLocation {
    pub page: u32,
    #[serde(flatten)]
    pub lines: LineRange,
    pub caption: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub continuation: Vec<TableContinuation>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TableContinuation {
    pub page: u32,
    #[serde(flatten)]
    pub lines: LineRange,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct MarkdownIndexEntries {
    pub headings: Vec<HeadingLocation>,
    pub tables: Vec<TableLocation>,
}

#[derive(Default, Debug, Serialize)]
pub struct DocumentIndex {
    pub pages: Vec<DocumentPageLocation>,
    #[serde(flatten)]
    pub entries: MarkdownIndexEntries,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextPageStatus {
    Ok,
    Empty,
    NeedsOcr,
}

#[derive(Debug, Serialize)]
pub struct TextPageLocation {
    pub page: u32,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    pub start_column: Option<usize>,
    pub end_column: Option<usize>,
    pub status: TextPageStatus,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    Embedded,
    VectorFigure,
    OcrPage,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImageItem {
    pub page: u32,
    pub path: String,
    pub kind: ImageKind,
    pub caption: Option<String>,
}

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
