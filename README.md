# mdspdf

面向 Agent 的三平台 PDF CLI（当前版本 **`0.9.0`**，覆盖 **Windows x64**、**Linux x86_64** 与 **macOS arm64**），内置静态链接的 **PDFium**、纯 Rust 版面分析引擎 **`opendataloader-rs`** 与静态链接的 **qpdf**。最新三平台发行验收见 [M3 验收记录](docs/M3验收.md)，总体方案见 [MVP 方案](docs/mdspdf：面向%20Agent%20的%20PDF%20通用%20CLI（Rust%20胶水层%20MVP%20方案）.md)；历史里程碑记录见 [PDFium 移植验收](docs/PDFium移植验收.md)、[M2 验收记录](docs/M2验收.md)、[M1 验收记录](docs/M1验收.md) 与 [M0 验收记录](docs/M0验收.md)。

## 下载与使用

发行包、校验和（`SHA256SUMS`）、主源码包（`mdspdf-0.9.0-source.tar.gz`）与 PDFium 源码包（`pdfium-149.0.7809.0-source.tar.xz`）随同发布：

- **Windows x64**（Windows 10+，静态 CRT，无需 VC++ 运行库）：下载 `mdspdf-0.9.0-x86_64-pc-windows-msvc.zip`，用 `Get-FileHash` 对照 `SHA256SUMS` 校验。未做 Authenticode 签名，浏览器下载带 MOTW 标记时请核对校验和后放行。
- **Linux x86_64**（glibc 2.35+ / Ubuntu 22.04+）：下载 `mdspdf-0.9.0-x86_64-unknown-linux-gnu.tar.gz`，执行 `sha256sum -c SHA256SUMS --ignore-missing` 校验后解压即可运行。
- **macOS arm64**（Apple Silicon，macOS 12.0+）：下载 `mdspdf-0.9.0-aarch64-apple-darwin.tar.gz`，执行 `shasum -a 256 -c SHA256SUMS --ignore-missing` 校验。当前版本使用 ad-hoc 签名，建议用 `curl -fsSLO` 下载（无隔离属性）；若经浏览器下载遇 Gatekeeper 提示，核对校验和后执行 `xattr -d com.apple.quarantine ./mdspdf`。

运行 PDF 检查、提取、合并、拆分、旋转、优化、加解密和内嵌图片提取无需安装 qpdf 或 PDFium。Markdown/PDF 转 DOCX 或 HTML/DOCX 互转按需调用系统 `PATH` 中的 **Pandoc 3.10+**（Windows：`winget install --source winget --exact --id JohnMacFarlane.Pandoc`；macOS：`brew install pandoc` 或官方 `pandoc-3.10-arm64-macOS.pkg`，GUI 宿主需确保 `PATH` 含 `/opt/homebrew/bin`；Linux：安装兼容官方包；详见 [Pandoc 官方安装指南](https://pandoc.org/installing.html)）。

## 构建

开发依赖：Rust（由 `rust-toolchain.toml` 固定）、Python 3.10+、CMake 3.24+、Ninja、C/C++ 编译器。Windows 使用 Visual Studio 2022 17.14+（MSVC 14.44+）与 Windows SDK；Linux 使用 GCC（Ubuntu 22.04 / glibc 2.35）；macOS 使用 Xcode / Apple Clang（`MACOSX_DEPLOYMENT_TARGET=12.0`）。首次构建需联网下载固定源码、静态归档及 Cargo 依赖。

```text
python xtask/native.py
cargo build --locked --release -p mdspdf-cli
```

如果 Windows PowerShell 提示找不到 `cargo`，且 Rust 已安装到默认目录，可在当前终端执行以下命令后重试构建。已运行的终端可能尚未加载安装后的用户 PATH，重启终端应用也可刷新环境。

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --locked --release -p mdspdf-cli
```

- **Windows x64**：脚本自动初始化 Visual Studio 环境，全部原生库使用 `/MT`，Rust 使用静态 CRT。
- **Linux x86_64**：发行构建须在 glibc 2.35 环境完成，容器入口为 `xtask/ci-linux.sh`，使用固定 Rust 工具链自带的 LLD 和 `llvm-tools`。
- **macOS arm64**：构建入口为 `xtask/ci-macos.sh`，固定 `MACOSX_DEPLOYMENT_TARGET=12.0` 与 `CMAKE_OSX_ARCHITECTURES=arm64`，PDFium 与 qpdf 共用系统 `/usr/lib/libc++.1.dylib` 并链接 `CoreFoundation` / `CoreGraphics`。

`native.py` 会下载并校验完整 PDFium 静态归档与带内部符号前缀的 qpdf/libjpeg；已有 qpdf 时可运行 `python xtask/native.py --only-pdfium`。

```text
cargo test --locked -p opendataloader-rs --no-default-features
```

## 命令文档

全部设计命令、参数、转换矩阵、页码规则、JSON 报告及退出码集中在[命令参考](docs/命令参考.md)。

针对 Agent 首次调用的兼容修改及验证边界见 [M1 盲测报告](docs/test/M1-Agent盲测.md#针对盲测的命令修订) 与 [全命令盲测报告](docs/test/全命令-Agent盲测.md#针对盲测的命令修订与变更)。

## 验证与打包

```text
python xtask/sync_licenses.py --check --require-native
python -m unittest discover -s xtask -p "test_*.py"
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks -- -D warnings
cargo test --locked --workspace --features mdspdf-cli/test-hooks
python xtask/acceptance.py --binary target/release/mdspdf.exe
python xtask/m1_acceptance.py --binary target/release/mdspdf.exe
python xtask/m2_acceptance.py --binary target/release/mdspdf.exe --qpdf-reference target/native-build/x86_64-pc-windows-msvc/qpdf/qpdf/qpdf.exe
python xtask/check_binary.py target/release/mdspdf.exe --require-pdfium
python xtask/m3_stress.py --binary target/release/mdspdf.exe
python xtask/m3_console_cp.py --binary target/release/mdspdf.exe
python xtask/release.py --binary target/release/mdspdf.exe --check
python xtask/source_bundle.py --output-dir target/dist
```

Linux 和 macOS 将示例二进制路径改为 `target/release/mdspdf`（Linux 容器脚本为 `target/linux/release/mdspdf`）。Windows 的依赖检查需在能找到 `dumpbin` 的开发者命令行运行；净环境与 95 样本一致性检查入口见 `xtask/m3_clean_env.py`、`xtask/m3_consistency.py` 及 [测试 README](tests/README.md)。

故障注入仅在 `test-hooks` 特性下编译。45 份公开 PDF 基线、50 份扩充样本以及 M3 验收机器报告见 [测试 README](tests/README.md)。

项目采用 GPL-3.0-or-later，见 [LICENSE](LICENSE)；静态链接原生库与上游移植组件的完整第三方声明与原始许可已归集至 [第三方许可汇总](assets/licenses/THIRD_PARTY_NOTICES.md)，并内嵌于二进制供 `mdspdf licenses`（及 `--json`）离线输出。对应源码与 PDFium 源码包由 `xtask/source_bundle.py` 生成并随发行件提供。
