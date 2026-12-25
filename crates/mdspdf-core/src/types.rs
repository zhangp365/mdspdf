use crate::Failure;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    Info,
    Validate,
    Convert,
    Merge,
    ExtractPages,
    Split,
    Rotate,
    Baseline,
    Doctor,
    Licenses,
    ExtractText,
    Encrypt,
    Decrypt,
    Optimize,
    ExtractImages,
    Render,
    Search,
}

impl Operation {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "info" => Some(Self::Info),
            "validate" | "check" => Some(Self::Validate),
            "convert" => Some(Self::Convert),
            "merge" => Some(Self::Merge),
            "extract-pages" | "extract_pages" | "select" => Some(Self::ExtractPages),
            "split" => Some(Self::Split),
            "rotate" => Some(Self::Rotate),
            "baseline" => Some(Self::Baseline),
            "doctor" => Some(Self::Doctor),
            "licenses" | "license" => Some(Self::Licenses),
            "extract-text" | "extract_text" => Some(Self::ExtractText),
            "encrypt" => Some(Self::Encrypt),
            "decrypt" => Some(Self::Decrypt),
            "optimize" => Some(Self::Optimize),
            "extract-images" | "extract_images" => Some(Self::ExtractImages),
            "render" | "rasterize" => Some(Self::Render),
            "search" | "grep" | "find" => Some(Self::Search),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Validate => "validate",
            Self::Convert => "convert",
            Self::Merge => "merge",
            Self::ExtractPages => "extract-pages",
            Self::Split => "split",
            Self::Rotate => "rotate",
            Self::Baseline => "baseline",
            Self::Doctor => "doctor",
            Self::Licenses => "licenses",
            Self::ExtractText => "extract-text",
            Self::Encrypt => "encrypt",
            Self::Decrypt => "decrypt",
            Self::Optimize => "optimize",
            Self::ExtractImages => "extract-images",
            Self::Render => "render",
            Self::Search => "search",
        }
    }

    pub fn is_pdf_rewrite(self) -> bool {
        matches!(
            self,
            Self::Merge
                | Self::ExtractPages
                | Self::Split
                | Self::Rotate
                | Self::Optimize
                | Self::Encrypt
                | Self::Decrypt
        )
    }

    pub fn allows_force(self) -> bool {
        matches!(
            self,
            Self::Merge
                | Self::ExtractPages
                | Self::Rotate
                | Self::Convert
                | Self::Baseline
                | Self::Optimize
                | Self::Encrypt
                | Self::Decrypt
                | Self::ExtractText
                | Self::Render
        )
    }

    pub fn allows_pages(self) -> bool {
        matches!(
            self,
            Self::Info
                | Self::Convert
                | Self::ExtractPages
                | Self::Rotate
                | Self::ExtractText
                | Self::ExtractImages
                | Self::Render
                | Self::Search
        )
    }

    pub fn requires_output(self) -> bool {
        matches!(
            self,
            Self::Merge
                | Self::ExtractPages
                | Self::Split
                | Self::Rotate
                | Self::Baseline
                | Self::Optimize
                | Self::Encrypt
                | Self::Decrypt
                | Self::ExtractImages
                | Self::Render
        )
    }

    pub fn allows_positional_output(self) -> bool {
        matches!(
            self,
            Self::ExtractPages
                | Self::Split
                | Self::Rotate
                | Self::Baseline
                | Self::ExtractText
                | Self::ExtractImages
                | Self::Render
                | Self::Optimize
                | Self::Encrypt
                | Self::Decrypt
        )
    }

    pub fn rejects_output(self) -> bool {
        matches!(
            self,
            Self::Info | Self::Validate | Self::Doctor | Self::Licenses | Self::Search
        )
    }

    pub fn is_pdf_file_output(self) -> bool {
        matches!(
            self,
            Self::Merge
                | Self::ExtractPages
                | Self::Rotate
                | Self::Optimize
                | Self::Encrypt
                | Self::Decrypt
        )
    }

    pub fn expects_no_inputs(self) -> bool {
        matches!(self, Self::Doctor | Self::Licenses)
    }

    pub fn allows_option(self, option: &str) -> bool {
        match option {
            "--json" | "--timeout-seconds" | "-h" | "--help" | "-V" | "--version" => true,
            "-i" | "--input" | "--in" => !self.expects_no_inputs(),
            "-o" | "--output" | "--out" => !self.rejects_output(),
            "--output-dir" | "--outdir" => {
                matches!(self, Self::Split | Self::ExtractImages | Self::Render)
            }
            "--format" | "--dpi" | "--crop" => self == Self::Render,
            "--page-markers" | "--max-chars" | "--max-tokens" => {
                matches!(self, Self::Convert | Self::ExtractText)
            }
            "--visual-hints" => self == Self::Convert,
            "--outline" | "--deep" => self == Self::Info,
            "--ignore-case" | "--case-insensitive" | "-F" | "--fixed-strings" | "-C"
            | "--context" | "-m" | "--max-matches" => self == Self::Search,
            "-f" | "--from" | "-t" | "--to" | "--reference-doc" | "--resource-path"
            | "--docx-template" | "--no-images" => self == Self::Convert,
            "-p" | "--pages" | "--page" => self.allows_pages(),
            "--every" | "--size" | "--pages-per-part" | "--pages-per-file" | "--chunk-size"
            | "--parts-size" | "--per-page" | "--single-page" => self == Self::Split,
            "--password-file" => !self.expects_no_inputs(),
            "--user-password-file" | "--owner-password-file" => self == Self::Encrypt,
            "--degrees" | "--angle" => self == Self::Rotate,
            "--force" => self.allows_force(),
            "--ignore-signatures" => self.is_pdf_rewrite(),
            "--allow-partial" | "--keep-watermarks" => {
                matches!(self, Self::Convert | Self::ExtractText)
            }
            "--summary" => self == Self::Licenses,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    #[default]
    Png,
    Jpg,
    Webp,
}

impl ImageFormat {
    pub fn parse(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("png") {
            Some(Self::Png)
        } else if value.eq_ignore_ascii_case("jpg") || value.eq_ignore_ascii_case("jpeg") {
            Some(Self::Jpg)
        } else if value.eq_ignore_ascii_case("webp") {
            Some(Self::Webp)
        } else {
            None
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
            Self::Webp => "webp",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct RenderDpi(u16);

impl Default for RenderDpi {
    fn default() -> Self {
        Self(150)
    }
}

impl TryFrom<u16> for RenderDpi {
    type Error = &'static str;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        if (72..=600).contains(&value) {
            Ok(Self(value))
        } else {
            Err("--dpi must be between 72 and 600")
        }
    }
}

impl From<RenderDpi> for u16 {
    fn from(dpi: RenderDpi) -> Self {
        dpi.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Interrupted,
    InternalError,
    InvalidArguments,
    UnsupportedOption,
    UnsupportedFormat,
    PathUnreachable,
    OutputExists,
    SignedPdf,
    BinaryStdoutRequiresRedirect,
    InvalidInput,
    InvalidPdf,
    PasswordRequired,
    InvalidPassword,
    NeedsOcr,
    EngineFailed,
    OutputWriteFailed,
    ResourceLimit,
    DependencyMissing,
    DependencyIncompatible,
}

impl ErrorCode {
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Interrupted => 130,
            Self::InternalError => 1,
            Self::InvalidArguments
            | Self::UnsupportedOption
            | Self::UnsupportedFormat
            | Self::PathUnreachable
            | Self::OutputExists
            | Self::SignedPdf
            | Self::BinaryStdoutRequiresRedirect => 2,
            Self::InvalidInput
            | Self::InvalidPdf
            | Self::PasswordRequired
            | Self::InvalidPassword => 3,
            Self::NeedsOcr => 4,
            Self::EngineFailed | Self::OutputWriteFailed => 5,
            Self::ResourceLimit => 6,
            Self::DependencyMissing | Self::DependencyIncompatible => 8,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interrupted => "interrupted",
            Self::InternalError => "internal_error",
            Self::InvalidArguments => "invalid_arguments",
            Self::UnsupportedOption => "unsupported_option",
            Self::UnsupportedFormat => "unsupported_format",
            Self::PathUnreachable => "path_unreachable",
            Self::OutputExists => "output_exists",
            Self::SignedPdf => "signed_pdf",
            Self::BinaryStdoutRequiresRedirect => "binary_stdout_requires_redirect",
            Self::InvalidInput => "invalid_input",
            Self::InvalidPdf => "invalid_pdf",
            Self::PasswordRequired => "password_required",
            Self::InvalidPassword => "invalid_password",
            Self::NeedsOcr => "needs_ocr",
            Self::EngineFailed => "engine_failed",
            Self::OutputWriteFailed => "output_write_failed",
            Self::ResourceLimit => "resource_limit",
            Self::DependencyMissing => "dependency_missing",
            Self::DependencyIncompatible => "dependency_incompatible",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct SplitChunkSize(NonZeroU32);

impl SplitChunkSize {
    pub fn one() -> Self {
        Self(NonZeroU32::MIN)
    }

    pub fn get(self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<u32> for SplitChunkSize {
    type Error = &'static str;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        NonZeroU32::new(value)
            .map(Self)
            .ok_or("split chunk size must be a positive integer")
    }
}

impl From<SplitChunkSize> for u32 {
    fn from(size: SplitChunkSize) -> Self {
        size.0.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeoutSeconds(u64);

impl TimeoutSeconds {
    pub fn new(seconds: u64) -> Result<Self, Failure> {
        if !(1..=86_400).contains(&seconds) {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "timeout_seconds must be between 1 and 86400",
            ));
        }
        Ok(Self(seconds))
    }

    pub fn as_duration(self) -> Duration {
        Duration::from_secs(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Gfm,
    Markdown,
    Txt,
    Docx,
    Html,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Gfm => "gfm",
            Self::Markdown => "markdown",
            Self::Txt => "plain",
            Self::Docx => "docx",
            Self::Html => "html",
        }
    }

    pub fn parse(text: &str) -> Result<Self, Failure> {
        match text.to_ascii_lowercase().as_str() {
            "pdf" => Ok(Self::Pdf),
            "md" | "gfm" => Ok(Self::Gfm),
            "markdown" => Ok(Self::Markdown),
            "txt" | "plain" => Ok(Self::Txt),
            "docx" => Ok(Self::Docx),
            "html" | "htm" => Ok(Self::Html),
            _ => Err(Failure::from_code(
                ErrorCode::UnsupportedFormat,
                format!("unsupported format: {text}"),
            )),
        }
    }

    pub fn suffix(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(|s| s.to_str())
            .and_then(|s| Self::parse(s).ok())
    }

    pub fn resolve(path: Option<&Path>, explicit: Option<&str>) -> Result<Option<Self>, Failure> {
        let inferred = path.and_then(Self::suffix);
        let chosen = explicit.map(Self::parse).transpose()?;
        if let (Some(a), Some(b)) = (inferred, chosen)
            && a != b
            && !matches!((a, b), (Self::Gfm, Self::Markdown))
        {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "file extension conflicts with explicit format",
            ));
        }
        Ok(chosen.or(inferred))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PdfMetadata {
    #[serde(rename = "Title")]
    pub title: Option<String>,
    #[serde(rename = "Author")]
    pub author: Option<String>,
    #[serde(rename = "Subject")]
    pub subject: Option<String>,
    #[serde(rename = "Keywords")]
    pub keywords: Option<String>,
    #[serde(rename = "Creator")]
    pub creator: Option<String>,
    #[serde(rename = "Producer")]
    pub producer: Option<String>,
    #[serde(rename = "CreationDate")]
    pub creation_date: Option<String>,
    #[serde(rename = "ModDate")]
    pub mod_date: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureInfo {
    pub page: Option<u32>,
    pub field: Option<String>,
    pub subfilter: Option<String>,
    pub bytes_affected: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfInspection {
    pub pages: u32,
    pub encrypted: bool,
    pub pdf_version: String,
    pub metadata: PdfMetadata,
    pub signatures: Option<Vec<SignatureInfo>>,
    #[serde(default)]
    pub signature_warning: Option<String>,
    #[serde(default)]
    pub qpdf_warnings: Vec<String>,
}

impl PdfInspection {
    pub fn has_signatures(&self) -> bool {
        self.signatures.as_ref().is_some_and(|s| !s.is_empty())
    }
}
