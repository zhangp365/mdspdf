pub mod cancel;
pub mod console;
mod explore;
mod output;
mod pages;
mod password;
mod process;
mod report;
mod rotation;
mod sandbox;
mod source;
mod traits;
mod types;
pub mod versions;

pub use explore::{
    ContextLines, CropBox, DEFAULT_SEARCH_CONTEXT, DEFAULT_SEARCH_MAX_MATCHES, DocumentProbeReport,
    HiddenTextSummary, MAX_SEARCH_CONTEXT, MAX_SEARCH_MAX_MATCHES, MaxChars, MaxMatches,
    OutlineNode, PageProfileCompact, PageProfileEntry, PageSearchInput, SearchFileOutcome,
    SearchHit, SearchMatcher, SearchQuery, VisualFallback, collect_page_search_hits,
    compact_page_ranges, section_for_page,
};
pub use output::{
    DirectoryOutput, MAX_OUTPUT_BYTES, MAX_OUTPUT_FILES, Output, OutputError, create_task_dir,
    display_clean_path,
};
pub use pages::{PageNumber, PageOrder, PageSelection};
pub use password::{DecryptedPdf, Password};
pub use process::{
    Budget, ProcessError, run, run_inherited, run_worker, run_worker_inherited,
    validate_guard_target,
};
#[cfg(target_os = "macos")]
pub use process::{
    register_guard_exe, validate_guard_invocation, watch_parent_exit, watch_parent_exit_with,
};
pub use report::{
    DocumentIndex, DocumentPageLocation, Failure, HeadingLocation, ImageItem, ImageKind, LineRange,
    MarkdownIndexEntries, RenderedPage, TableContinuation, TableLocation, TextPageLocation,
    TextPageStatus,
};
pub use rotation::Rotation;
pub use sandbox::{SandboxStatus, WorkerPolicy, apply_worker_sandbox, is_allowed_worker_env_key};
pub use source::PdfSource;
pub use traits::{
    BaselineReport, ConvertRequest, DocumentConverter, ExportedImageSummary, ExtractedDocument,
    ExtractedPage, ImageExportOptions, PdfEngine, TextExtractOptions, TextExtractor,
};
pub use types::{
    ErrorCode, Format, ImageFormat, Operation, PdfInspection, PdfMetadata, RenderDpi,
    SignatureInfo, SplitChunkSize, TimeoutSeconds,
};
