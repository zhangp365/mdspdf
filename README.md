# mdspdf

面向 Agent 的 PDF CLI，当前已实现 **M2 文件与内容操作**。M2 功能和验证见 [M2 验收记录](docs/M2验收.md)，M1 历史记录见 [M1 验收记录](docs/M1验收.md)，底层打包原型见 [M0 验收记录](docs/M0验收.md)，总体方案见 [MVP 方案](docs/mdspdf：面向%20Agent%20的%20PDF%20通用%20CLI（Rust%20胶水层%20MVP%20方案）.md)。

## 构建

开发依赖：Rust（由 `rust-toolchain.toml` 固定）、Python 3.10+、CMake 3.24+、Ninja、C/C++ 编译器。Windows 使用 Visual Studio 2022 的 MSVC x64 和 Windows SDK；Linux 使用 GCC。首次构建需联网下载固定源码及 Cargo 依赖。

```text
python xtask/native.py
cargo build --locked --release -p mdspdf-cli
```

如果 Windows PowerShell 提示找不到 `cargo`，且 Rust 已安装到默认目录，可在当前终端执行以下命令后重试构建。已运行的终端可能尚未加载安装后的用户 PATH，重启终端应用也可刷新环境。

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --locked --release -p mdspdf-cli
```

Windows 的脚本会初始化 Visual Studio 环境，全部原生库使用 `/MT`，Rust 使用静态 CRT。Linux 发行构建须在 glibc 2.35 环境完成，不能用较新宿主构建后声称兼容；容器验证入口为 `xtask/ci-linux.sh`，镜像固定在 CI 配置中。

PDFium Stage 1A 的 workspace 测试和联编探针要求 **MSVC 14.44+（Visual Studio 2022 17.14+）**，Linux 使用固定 Rust 工具链自带的 LLD 和 `llvm-tools`。`native.py` 会额外下载校验完整 PDFium 静态归档；已有 qpdf 时可运行 `python xtask/native.py --only-pdfium`。升级本阶段代码后须完整运行一次 `native.py`，以重新构建带内部符号前缀的 libjpeg。

```text
cargo test --locked -p opendataloader-rs --no-default-features
python xtask/pdfium_acceptance.py --output target/pdfium-stage1a/local
```

该验收会分别构建 qpdf 基线与 qpdf + PDFium 探针，执行文字、颜色、JPEG/Flate 解码与渲染检查，保存依赖、体积及结果 JSON。Stage 1A 记录见 [PDFium 静态联编验收](docs/PDFium-Stage1A验收.md)。CLI 内容提取仍由现有引擎完成，正式替换安排在 Stage 5。

运行 PDF 操作无需安装 qpdf。Markdown 转 DOCX 需要系统 `PATH` 中的 Pandoc 3.10+；安装地址：[Pandoc 官方安装指南](https://pandoc.org/installing.html)。

## 命令文档

全部设计命令、当前实现状态、参数、转换矩阵、页码规则、JSON 报告及退出码集中在[命令参考](docs/命令参考.md)。该文档同时列出 M3 规划，帮助区分已可用和待实现的能力。

针对 Agent 首次调用的兼容修改及验证边界见 [M1 盲测报告](docs/M1-Agent盲测.md#针对盲测的命令修订)。

## 验证与基线

```text
cargo test --locked --workspace --features mdspdf-cli/test-hooks
python xtask/acceptance.py --binary target/release/mdspdf.exe
python xtask/m1_acceptance.py --binary target/release/mdspdf.exe
python xtask/m2_acceptance.py --binary target/release/mdspdf.exe --qpdf-reference target/native-build/x86_64-pc-windows-msvc/qpdf/qpdf/qpdf.exe
python xtask/check_binary.py target/release/mdspdf.exe
```

Linux 将示例二进制路径改为 `target/release/mdspdf`，容器脚本的路径为 `target/linux/release/mdspdf`。Windows 的依赖检查需在能找到 `dumpbin` 的开发者命令行运行。

故障注入仅在 `test-hooks` 特性下编译。45 份公开 PDF 的来源、采集命令，以及 8 组 Markdown 和 8 组 Word 的参考文件见[测试 README](tests/README.md)。

项目采用 GPL-3.0-or-later，见 [LICENSE](LICENSE)。完整第三方发行材料及净环境发行验收在 M3 完成。
