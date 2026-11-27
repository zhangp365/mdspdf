pub const QPDF_VERSION: &str = "12.4.2";
pub const PDFIUM_VERSION: &str = "149.0.7809.0";
pub const OPENDATALOADER_RS_VERSION: &str = "0.1.0";
pub const PANDOC_MIN_VERSION: &str = "3.10";
pub const PANDOC_MIN_MAJOR: u32 = 3;
pub const PANDOC_MIN_MINOR: u32 = 10;
pub const PANDOC_INSTALL_URL: &str = "https://pandoc.org/installing.html";
pub const PANDOC_WINDOWS_INSTALL: &str =
    "winget install --source winget --exact --id JohnMacFarlane.Pandoc";
pub const PANDOC_MISSING_HINT: &str = "请安装 Pandoc 3.10 或更高版本；Windows: winget install --source winget --exact --id JohnMacFarlane.Pandoc；Linux: 安装兼容的发行版包或官方包。安装后运行 pandoc --version，再重试。https://pandoc.org/installing.html";
