pub mod cancel;
pub mod console;
mod output;
mod pages;
mod password;
mod process;
mod report;
mod rotation;
mod source;
mod traits;
mod types;
pub mod versions;

pub use output::{
    DirectoryOutput, MAX_OUTPUT_BYTES, MAX_OUTPUT_FILES, Output, OutputError, create_task_dir,
};
pub use pages::{PageNumber, PageOrder, PageSelection};
pub use password::{DecryptedPdf, Password};
pub use process::{Budget, ProcessError, run, run_inherited};
#[cfg(target_os = "macos")]
pub use process::{register_guard_exe, watch_parent_exit, watch_parent_exit_with};
pub use report::Failure;
pub use rotation::Rotation;
pub use source::PdfSource;
pub use traits::{
    BaselineReport, ConvertRequest, DocumentConverter, ExportedImageSummary, ExtractedDocument,
    ExtractedPage, ImageExportOptions, PdfEngine, TextExtractor,
};
pub use types::{
    ErrorCode, Format, Operation, PdfInspection, PdfMetadata, SignatureInfo, SplitChunkSize,
    TimeoutSeconds,
};
