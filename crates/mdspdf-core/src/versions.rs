pub const QPDF_VERSION: &str = "12.4.2";
pub const PDFIUM_VERSION: &str = "149.0.7809.0";
pub const OPENDATALOADER_RS_VERSION: &str = "0.1.0";
pub const PANDOC_MIN_VERSION: &str = "3.10";
pub const PANDOC_MIN_MAJOR: u32 = 3;
pub const PANDOC_MIN_MINOR: u32 = 10;
pub const PANDOC_INSTALL_URL: &str = "https://pandoc.org/installing.html";
pub const PANDOC_WINDOWS_INSTALL: &str =
    "winget install --source winget --exact --id JohnMacFarlane.Pandoc";
pub const PANDOC_MACOS_INSTALL: &str =
    "brew install pandoc，或下载官方 pandoc-3.10-arm64-macOS.pkg";

#[cfg(windows)]
pub const PANDOC_PLATFORM_INSTALL: &str =
    "Windows 安装：winget install --source winget --exact --id JohnMacFarlane.Pandoc";

#[cfg(target_os = "linux")]
pub const PANDOC_PLATFORM_INSTALL: &str = "Linux 安装：安装兼容的发行版包或官方包";

#[cfg(target_os = "macos")]
pub const PANDOC_PLATFORM_INSTALL: &str = "macOS 安装：brew install pandoc，或下载官方 pandoc-3.10-arm64-macOS.pkg（GUI 宿主若已安装仍未找到，请确认 PATH 包含 /opt/homebrew/bin）";

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub const PANDOC_PLATFORM_INSTALL: &str = "安装兼容的官方包";

#[cfg(windows)]
pub const PANDOC_MISSING_HINT: &str = "请安装 Pandoc 3.10 或更高版本；Windows: winget install --source winget --exact --id JohnMacFarlane.Pandoc。安装后运行 pandoc --version，再重试。https://pandoc.org/installing.html";

#[cfg(target_os = "linux")]
pub const PANDOC_MISSING_HINT: &str = "请安装 Pandoc 3.10 或更高版本；Linux: 安装兼容的发行版包或官方包。安装后运行 pandoc --version，再重试。https://pandoc.org/installing.html";

#[cfg(target_os = "macos")]
pub const PANDOC_MISSING_HINT: &str = "请安装 Pandoc 3.10 或更高版本；macOS: brew install pandoc，或官方 pandoc-3.10-arm64-macOS.pkg（GUI 宿主若已安装仍未找到，请确认 PATH 包含 /opt/homebrew/bin）。安装后运行 pandoc --version，再重试。https://pandoc.org/installing.html";

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub const PANDOC_MISSING_HINT: &str = "请安装 Pandoc 3.10 或更高版本。安装后运行 pandoc --version，再重试。https://pandoc.org/installing.html";
