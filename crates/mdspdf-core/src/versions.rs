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
    "brew install pandoc, or download the official pandoc-3.10-arm64-macOS.pkg";

#[cfg(windows)]
pub const PANDOC_PLATFORM_INSTALL: &str =
    "Windows install: winget install --source winget --exact --id JohnMacFarlane.Pandoc";

#[cfg(target_os = "linux")]
pub const PANDOC_PLATFORM_INSTALL: &str =
    "Linux install: install a compatible distro package or official release";

#[cfg(target_os = "macos")]
pub const PANDOC_PLATFORM_INSTALL: &str = "macOS install: brew install pandoc, or download pandoc-3.10-arm64-macOS.pkg (if a GUI host cannot find it, ensure PATH includes /opt/homebrew/bin)";

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub const PANDOC_PLATFORM_INSTALL: &str = "Install a compatible official Pandoc package";

#[cfg(windows)]
pub const PANDOC_MISSING_HINT: &str = "Please install Pandoc 3.10 or newer; Windows: winget install --source winget --exact --id JohnMacFarlane.Pandoc. Run pandoc --version and retry. https://pandoc.org/installing.html";

#[cfg(target_os = "linux")]
pub const PANDOC_MISSING_HINT: &str = "Please install Pandoc 3.10 or newer; Linux: install a compatible distro package or official release. Run pandoc --version and retry. https://pandoc.org/installing.html";

#[cfg(target_os = "macos")]
pub const PANDOC_MISSING_HINT: &str = "Please install Pandoc 3.10 or newer; macOS: brew install pandoc or official pandoc-3.10-arm64-macOS.pkg (if a GUI host cannot find it, ensure PATH includes /opt/homebrew/bin). Run pandoc --version and retry. https://pandoc.org/installing.html";

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub const PANDOC_MISSING_HINT: &str = "Please install Pandoc 3.10 or newer. Run pandoc --version and retry. https://pandoc.org/installing.html";
