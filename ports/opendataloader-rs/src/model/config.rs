use super::node::HyphenationMode;
use super::table::TableMethod;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FigureDetectionMode {
    Disabled,
    #[default]
    DetectAndIsolate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableInlineImagePolicy {
    #[default]
    KeepMeaningfulOnly,
    KeepAll,
    OmitInCells,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutConfig {
    pub filter_tiny_text: bool,
    pub filter_out_of_page: bool,
    pub filter_hidden_text: bool,
    pub filter_watermarks: bool,
    pub filter_backgrounds: bool,
    pub detect_strikethrough: bool,
    pub include_links: bool,
    pub include_header_footer: bool,
    pub reading_order_xycut: bool,
    pub table_method: TableMethod,
    pub merge_continuation_tables: bool,
    pub figure_detection: FigureDetectionMode,
    pub table_inline_images: TableInlineImagePolicy,
    pub filter_repeated_logos: bool,
    pub hyphenation_mode: HyphenationMode,
    pub space_ratio: f32,
    pub replacement_char: String,
    pub threads: usize,
}

impl LayoutConfig {
    pub const fn detect_figures(&self) -> bool {
        matches!(self.figure_detection, FigureDetectionMode::DetectAndIsolate)
    }
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            filter_tiny_text: true,
            filter_out_of_page: true,
            filter_hidden_text: true,
            filter_watermarks: true,
            filter_backgrounds: true,
            detect_strikethrough: true,
            include_links: true,
            include_header_footer: false,
            reading_order_xycut: true,
            table_method: TableMethod::Default,
            merge_continuation_tables: true,
            figure_detection: FigureDetectionMode::default(),
            table_inline_images: TableInlineImagePolicy::default(),
            filter_repeated_logos: true,
            hyphenation_mode: HyphenationMode::default(),
            space_ratio: 0.17,
            replacement_char: "\u{FFFD}".to_string(),
            threads: 0,
        }
    }
}
