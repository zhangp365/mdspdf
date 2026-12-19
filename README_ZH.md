<div align="center">

# mdspdf

**面向 AI Agent 与高效工作流的极速全能 PDF 命令行工具**

单文件零外部 PDF 依赖 · 免训练直接使用 · 极致省 Token · Rust 原生 + PDFium + qpdf

[![Release](https://img.shields.io/github/v/release/zhangp365/mdspdf?include_prereleases&style=flat-square&logo=github&color=2563eb)](https://github.com/zhangp365/mdspdf/releases)
[![GitHub Stars](https://img.shields.io/github/stars/zhangp365/mdspdf?style=flat-square&logo=github&color=eab308)](https://github.com/zhangp365/mdspdf/stargazers)
[![CI](https://img.shields.io/github/actions/workflow/status/zhangp365/mdspdf/ci.yml?style=flat-square&logo=githubactions&label=CI)](https://github.com/zhangp365/mdspdf/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS-4b5563?style=flat-square)](https://github.com/zhangp365/mdspdf/releases)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-ea580c?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-GPL--3.0--or--later-16a34a?style=flat-square)](LICENSE)

[English](README.md) | **简体中文**

[核心特点](#为什么选择-mdspdf) · [性能实测](#性能实测) · [功能全景](#全能-pdf-工具箱) · [快速上手](#快速上手) · [Agent 协同](#面向-ai-agent-协同) · [命令文档](#命令参考) · [从源码构建](#从源码构建) · [更新日志](CHANGELOG.md) · [致谢](#致谢)

</div>

---

`mdspdf` 将繁琐的 PDF 处理工作浓缩为干净利落的命令行操作。无论是把复杂多栏排版 PDF 提取为高质量 Markdown、批量合并/拆分/加密文件、导出内嵌图片，还是将文档转换为 Word / HTML，`mdspdf` 全部打包在**单一独立可执行文件**中（Windows 约 12.4 MiB、Linux 约 14.8 MiB），**无需 JVM、无需 Python 运行时、无需额外安装 PDFium 或 qpdf**，下载解压即用。

---

## 为什么选择 mdspdf？

### 🤖 1. 面向 AI Agent 原生设计：免训练直接使用，大幅节约 Token

传统 CLI 工具或臃肿的 MCP 服务，往往需要在每次对话中塞入动辄数千 Token 的工具定义、SKILL 文档，还要经历多轮报错试错。`mdspdf` 从一开始就围绕 Agent 的真实调用直觉打磨：

- **免训练、零 SKILL 注入，开箱即用**：只需把 `mdspdf` 放进系统 `PATH`，Agent 无需预先学习手册、无需额外配置 MCP 或注入冗长提示词，直接就能顺手调用。
- **贴合直觉的命令设计，显著减少试错消耗**：原生支持极简短写法（如 `mdspdf report.pdf -o report.md`）、高频自然别名（`select` / `extract-pages`、`check` / `validate`、`--angle` / `--degrees`、`--size` / `--every`、`--out` / `-o`）以及双位置参数写法（`<命令> <输入> <输出>`），大幅减少往返轮次，为长任务节约大量上下文 Token。
- **稳定 JSON 输出与自愈式报错**：`--json` 独占 `stdout`（诊断信息输出至 `stderr`），提供统一结构化字段与清晰语义退出码；即便偶有参数猜错，也会返回经过校验、可直接执行的 `suggestions` 重试命令数组，一次纠偏即可完成任务。
- **默认内建安全护栏**：默认拒绝意外覆盖已有文件；改写前自动检测数字签名（`signed_pdf`）并交由用户确认；密码强制通过文件读取，杜绝命令行与日志明文泄漏；原子化提交产物，超时或中断自动清理临时文件。
- **真实多 Agent 盲测验证**：在零文档、零源码、零提示词的盲测条件下（OpenCode / Claude Code / Codex 三端实测），全命令任务 **100%（63/63）一次帮助内交付、100%（63/63）最终验证通过**；全部任务首条命令命中率 **76.2%**，其中 OpenCode 达 **90.5%**（详见[全命令盲测复测报告](docs/test/全命令-Agent盲测-复测.md)）。

### ⚡ 2. 速度极快，极低内存开销

基于 Rust 原生编译，静态链接 **PDFium** 与 **qpdf**，并内置零外部 Rust 依赖的纯 Rust 版面分析引擎 **`opendataloader-rs`**：

- **毫秒级响应**：引擎进程内耗时中位数仅 **21 ms**，冷启动端到端中位数仅 **89 ms**，冷启动速度较 JVM 版面引擎提升约 **15 倍**。
- **极致轻量内存**：整棵进程树峰值内存占用中位数仅 **8.25 MiB**，对比 Java 规则引擎（`675.76 MiB`）降低 **98.8%**。
- **高并发稳健可靠**：16 并发 × 3 轮（48 项混合 PDF 压力任务）在 Linux 仅耗时 **0.44 秒**、Windows 仅 **3.59 秒**全量通过，零临时文件残留、零孤儿进程。

### 🧰 3. 功能全面的一站式 PDF 工具箱

一个可执行文件覆盖日常 PDF 阅读、提取、编辑、安全与多格式转换全流程：

- **智能阅读与高保真提取**：多栏阅读顺序还原、标题与列表层级识别、页眉页脚过滤、有框/无框表与跨页续表合并（简单表输出 GFM 管道表，合并单元格保留精简内联 HTML `<table>`）、中文多余空格净化、纯文本提取，以及扫描页 OCR 自动识别。
- **完整页面与文件编辑**：按序合并、逐页或每 N 页拆分、按任意序列选页/重排/保留重复页（如 `5,1-3,1`、`odd`、`even`、`last`）、90°/180°/270° 旋转、结构校验与文件体积优化。
- **加密安全与图片资产导出**：AES-256（R6）文件级密码加解密、无损导出内嵌 JPEG 图片及自动合成 Alpha 蒙版（SMask）的 PNG 图片、数字签名结构预检。
- **多格式文档转换**：PDF → Markdown / 纯文本 / DOCX（自动识别中英文并切换内置 A4 模板、保留合并单元格并回填图片）/ HTML，以及 Markdown ↔ DOCX ↔ HTML 互转与自定义 Word 样式模板（按需调用系统 Pandoc 3.10+）。
- **专业进阶入口**：内置只读 `mdspdf qpdf ...` 结构检查、受控本地 `mdspdf pandoc ...` 转换入口、一键环境诊断 `doctor` 与离线第三方许可核对 `licenses`。

---

## 性能实测

基于 45 份（61 页）公开 PDF 基准集（[`tests/pdf-baseline.json`](tests/pdf-baseline.json)，Windows x64 Release 实测），对比上游 Java 规则模式 `opendataloader-pdf 2.5.24`：

| 评测维度 | `opendataloader-pdf 2.5.24`（Java） | `mdspdf 0.9.0`（Rust + PDFium） | 对比表现 |
| --- | ---: | ---: | --- |
| 45 份冷启动墙钟总耗时 | 71,104 ms | **4,599 ms** | **快 15.5 倍** |
| 单份 PDF 冷启动中位数 | 1,443 ms | **89 ms** | **快 16.2 倍** |
| 引擎进程内耗时中位数 | — | **21 ms** | 瞬时响应 |
| 进程树峰值内存（中位数） | 675.76 MiB | **8.25 MiB** | **内存降低 98.8%** |
| 8 份参考 Markdown 平均相似度 | 0.706 | **0.883** | **结构质量 +25.1%** |
| 保留合并单元格数（`rowspan`/`colspan`） | 0 | **69** | 完整保留 |
| 正文字符召回率（Word 痛点样本） | — | **99.82%** | 高保真还原 |
| 扫描件 OCR 识别 / 正文误报 | 未提供 | **5/5 检出 · 0 误报** | 准确可靠 |

> 完整对比口径、95 份公开样本跨平台一致性与质量门槛报告详见 [PDFium 移植验收](docs/PDFium移植验收.md) 与 [M3 验收记录](docs/M3验收.md)。

---

## 全能 PDF 工具箱

| 能力分类 | 核心功能 | 常用命令 |
| --- | --- | --- |
| **检查与校验** | 页数、元数据、加密状态、签名信息、扫描页 OCR 提示、PDF 结构校验 | `info`、`validate`（别名 `check`） |
| **内容提取** | 版面还原 PDF → Markdown（GFM）、纯文本、内嵌图片导出、混合扫描件部分交付 | `convert`、`extract-text`、`extract-images`、`--allow-partial` |
| **页面编辑** | 按序合并、逐页/按 N 页拆分、选页与重排（可含重复页）、顺时针旋转 | `merge`、`split`、`extract-pages`（别名 `select`）、`rotate` |
| **优化与安全** | 结构优化与体积对比报告、基于密码文件的 AES-256（R6）加解密 | `optimize`、`encrypt`、`decrypt` |
| **格式转换** | PDF → DOCX/HTML（保留合并表与自动中文模板）；MD ↔ DOCX ↔ HTML 与参考样式 | `convert`（按需调用系统 Pandoc 3.10+） |
| **进阶与诊断** | 内置只读 `qpdf` 对象检查、受控 `pandoc` 调用、环境自检、离线许可查询 | `qpdf`、`pandoc`、`doctor`、`licenses`（别名 `license`） |

### 文档转换支持矩阵

| 源格式 ↓ / 目标格式 → | MD / GFM | TXT | DOCX | HTML |
| --- | :---: | :---: | :---: | :---: |
| **PDF** | ✅ 内置引擎（GFM） | ✅ 内置引擎 | ✅ 内置引擎 + Pandoc | ✅ 内置引擎 + Pandoc |
| **MD / GFM** | ✅ Pandoc（方言互转） | ✅ Pandoc | ✅ Pandoc | ✅ Pandoc |
| **DOCX** | ✅ Pandoc | ✅ Pandoc | — | ✅ Pandoc |
| **HTML** | ✅ Pandoc | ✅ Pandoc | ✅ Pandoc | — |

> **核心 PDF 功能完全离线、零外部依赖**：PDF 信息查看、校验、Markdown / 纯文本提取、合并、拆分、选页、旋转、优化、加解密与内嵌图片提取全部内置，无需安装 Pandoc、qpdf 或 PDFium。
>
> **能力边界说明**：遇到纯扫描页时，`mdspdf` 会准确识别并报告 `needs_ocr`（配合 `--allow-partial` 可交付可读页），不会静默输出乱码；云端/本地 OCR 识别、整页导图、文字水印、表单填写及 DOCX → PDF 不在当前 `0.9.0` 范围内。

---

## 快速上手

### 1. 下载发行包

前往 [GitHub Releases](https://github.com/zhangp365/mdspdf/releases) 下载对应平台压缩包及校验文件 `SHA256SUMS`：

| 平台 | 运行基线 | 发行包 | 校验命令 |
| --- | --- | --- | --- |
| **Windows x64** | Windows 10+（静态 CRT，无需 VC++ 运行库） | `mdspdf-0.9.0-x86_64-pc-windows-msvc.zip` | `Get-FileHash .\mdspdf-0.9.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256` |
| **Linux x86_64** | glibc 2.35+（Ubuntu 22.04+ 等主流发行版） | `mdspdf-0.9.0-x86_64-unknown-linux-gnu.tar.gz` | `sha256sum -c SHA256SUMS --ignore-missing` |
| **macOS arm64** | Apple Silicon，macOS 12.0+ | `mdspdf-0.9.0-aarch64-apple-darwin.tar.gz` | `shasum -a 256 -c SHA256SUMS --ignore-missing` |

<details>
<summary>平台签名提示与可选 Pandoc 安装说明</summary>

- **macOS arm64**：当前使用 ad-hoc 签名（暂未接入 Apple 公证）。推荐使用 `curl -fsSLO` 下载以避免隔离属性；若经浏览器下载遇 Gatekeeper 提示，核对 `SHA256SUMS` 无误后执行：
  ```sh
  xattr -d com.apple.quarantine ./mdspdf
  ```
- **Windows x64**：当前未做 Authenticode 签名，浏览器下载若遇 SmartScreen 提示，请核对 `SHA256SUMS` 后放行。
- **可选依赖 — Pandoc 3.10+**（仅 PDF → DOCX/HTML 与 MD/DOCX/HTML 互转需要）：
  - Windows：`winget install --source winget --exact --id JohnMacFarlane.Pandoc`
  - macOS：`brew install pandoc`（GUI 宿主中的 Agent 请确保 `PATH` 包含 `/opt/homebrew/bin`）
  - Linux 及其他系统：参见 [Pandoc 官方安装指南](https://pandoc.org/installing.html)

</details>

### 2. 30 秒体验常用操作

```bash
# 查看 PDF 摘要（页数、元信息、加密、签名与扫描页提示）
mdspdf report.pdf
mdspdf info report.pdf --json

# PDF 转高质量 Markdown 或可编辑 Word（DOCX）
mdspdf report.pdf -o report.md
mdspdf report.pdf -o report.docx

# 合并、按序选页与重排、拆分、旋转
mdspdf merge a.pdf b.pdf -o merged.pdf
mdspdf select report.pdf --pages 5,1-3,1 -o excerpt.pdf
mdspdf split report.pdf --every 5 -o parts/
mdspdf rotate report.pdf --degrees 90 --pages 2-4 -o rotated.pdf

# 结构优化、AES-256 加密/解密、导出内嵌图片
mdspdf optimize report.pdf -o optimized.pdf
mdspdf encrypt report.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf
mdspdf decrypt locked.pdf --password-file user.txt -o unlocked.pdf
mdspdf extract-images report.pdf -o images/

# Markdown / DOCX / HTML 互转（支持自定义 Word 参考样式）
mdspdf convert notes.md -o notes.docx --reference-doc style.docx
```

---

## 面向 AI Agent 协同

在 **Claude Code**、**Codex CLI**、**OpenCode**、**Cursor** 等任意支持命令行调用的 Agent 中使用 `mdspdf`：

1. 将 `mdspdf` 加入系统 `PATH`。
2. 在对话中直接提出你的 PDF 任务并提及 `mdspdf` —— **无需额外配置 MCP，也无需注入冗长 SKILL 文档**。

### 结构化 JSON 输出（`--json`）

```bash
mdspdf info report.pdf --json
```

```json
{
  "schema_version": 1,
  "status": "ok",
  "operation": "info",
  "pages": 12,
  "pdf_version": "1.7",
  "encrypted": false,
  "pages_needing_ocr": [],
  "signatures": [],
  "engines": {
    "pdfium": "149.0.7809.0",
    "opendataloader-rs": "0.1.0",
    "qpdf": "12.4.2"
  },
  "outputs": [],
  "warnings": []
}
```

### 自愈式报错与可执行重试建议

即使 Agent 误输入了不存在的子命令（例如 `inspect`），`mdspdf` 也会给出清晰指引和经过校验的可重试命令数组：

```json
{
  "schema_version": 1,
  "status": "error",
  "operation": null,
  "error": {
    "code": "invalid_arguments",
    "message": "unknown subcommand \"inspect\", use info instead; see `mdspdf --help` for all commands"
  },
  "suggestions": [["mdspdf", "info", "report.pdf", "--json"]],
  "outputs": []
}
```

### 语义化退出码约定

| 退出码 | 含义 | Agent 推荐动作 |
| :---: | --- | --- |
| `0` | 完整成功（`status=ok`） | 读取 `outputs` 及 `warnings` |
| `2` | 参数错误、覆盖保护或签名 PDF 保护 | 按 `error.code` / `suggestions` 修正，或向用户确认后启用 `--force` / `--ignore-signatures` |
| `3` | 文件损坏或需要/错误密码 | 更换文件或通过 `--password-file` 提供有效密码 |
| `4` | `needs_ocr`（未写入产物） | 筛选可读页、使用 `--allow-partial -o FILE` 部分交付，或告知用户需 OCR |
| `6` | `resource_limit`（超时或体积超限） | 缩小 `--pages` 范围或调整 `--timeout-seconds` |
| `7` | 部分交付成功（`status=partial`） | 读取 `processed_pages` 与 `skipped_pages` 并反馈给用户 |
| `8` | 缺少 Pandoc 或版本低于 3.10 | 向用户展示 `install_url` 指引，安装后直接重试原命令 |
| `130` | 任务被中断（`SIGINT` / `Ctrl+C`） | 暂存文件已自动清理，现有目标文件保持完好 |

---

## 命令参考

全部子命令、别名、页码语法（`N`、`N-M`、`N-`、`-N`、`odd`、`even`、`last`）、JSON 字段与 `qpdf` / `pandoc` 高级入口细则集中在：

- **[完整命令参考（`docs/命令参考.md`）](docs/命令参考.md)**
- 在终端中直接运行 `mdspdf --help` 或 `mdspdf help <命令>` 查看即时帮助。
- 运行 `mdspdf doctor --json` 检查内置引擎与系统 Pandoc 状态。
- 运行 `mdspdf licenses`（支持 `--json`）离线查看全部内置第三方许可声明。

---

## 从源码构建

### 开发环境要求

- **Rust**（版本固定在 [`rust-toolchain.toml`](rust-toolchain.toml)）
- **Python 3.10+**、**CMake 3.24+**、**Ninja** 及对应平台 C/C++ 工具链：
  - **Windows x64**：Visual Studio 2022 17.14+（MSVC 14.44+）与 Windows SDK（静态 `/MT` CRT）
  - **Linux x86_64**：Ubuntu 22.04 / glibc 2.35 + GCC（容器构建入口：`xtask/ci-linux.sh`）
  - **macOS arm64**：Xcode / Apple Clang，`MACOSX_DEPLOYMENT_TARGET=12.0`（构建入口：`xtask/ci-macos.sh`）

### 编译 Release 单文件

```bash
# 1. 下载并静态构建固定版本的 PDFium 与符号隔离后的 qpdf/zlib/libjpeg-turbo
python xtask/native.py

# 2. 构建独立发行版二进制
cargo build --locked --release -p mdspdf-cli
```

> **Windows PowerShell 提示**：如果刚安装 Rust 的终端尚未刷新 `PATH`，可先执行 `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"` 再构建。本地已有 qpdf 时可运行 `python xtask/native.py --only-pdfium`。

### 发布新版本

将命令 `python xtask/release_version.py --tag v0.9.3` 中的版本号替换为目标版本，更新 `Cargo.toml` 和 `Cargo.lock`。向 `main` 提交 PR，等待 **Verify release bundle** 通过。该检查会在 Windows、Linux 和 macOS 的构建与测试通过后，验证发行压缩包、对应源码包和校验和。

版本变更合入 `main` 后，CI 会重新构建并验证合并提交，通过后创建版本标签并发布。手动运行 **CI** 时使用所选分支的工作区版本，勾选 `publish_release` 即可在校验后发布。**Release From Latest CI** 可复用推送或手动运行所产生的成功 CI 产物。

<details>
<summary>展开完整自动化验证、压测与发行打包命令</summary>

```bash
python xtask/sync_licenses.py --check --require-native
python -m unittest discover -s xtask -p "test_*.py"
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks -- -D warnings
cargo test --locked -p opendataloader-rs --no-default-features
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

Linux 与 macOS 请将 `target/release/mdspdf.exe` 替换为 `target/release/mdspdf`。更多基线数据集、净环境脚本与里程碑验收记录见 [`tests/README.md`](tests/README.md)、[`docs/M3验收.md`](docs/M3验收.md)、[`docs/PDFium移植验收.md`](docs/PDFium移植验收.md) 与 [总体方案](docs/mdspdf：面向%20Agent%20的%20PDF%20通用%20CLI（Rust%20胶水层%20MVP%20方案）.md)。

</details>

---

## 致谢

`mdspdf` 的诞生离不开以下优秀的开源项目与公开评测基准：

- **[PDFium](https://pdfium.googlesource.com/pdfium/)** — Google Chromium 的 PDF 解析引擎，静态链接以提供高精度文本、字形度量、矢量路径与页面原语抽取。
- **[kognitos/pdfium-static](https://github.com/kognitos/pdfium-static)** — 提供面向 Windows、Linux 与 macOS 的可复现 PDFium 静态库构建。
- **[opendataloader-pdf](https://github.com/opendataloader-project/opendataloader-pdf)** — 为本项目纯 Rust 版面分析引擎 `opendataloader-rs` 提供了阅读顺序、版面结构与 Markdown 渲染等核心算法参考。
- **[veraPDF-wcag-algs](https://github.com/veraPDF/veraPDF-wcag-algs)** — 为 `opendataloader-rs` 提供了表格边框构网、无框表聚类与列表编号识别算法移植来源。
- **[qpdf](https://github.com/qpdf/qpdf)** — 稳定可靠的 PDF 结构处理库，静态链接以支撑校验、合并、拆分、选页、旋转、优化、AES-256 加解密与图片流访问。
- **[Pandoc](https://pandoc.org/)** — 强大的通用文档转换器，按需驱动 DOCX / HTML / Markdown 转换及 Word 样式参考模板。
- **[zlib](https://zlib.net/)**、**[libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo)** 以及充满活力的 **Rust** 开源社区。
- **公开 PDF 评测数据集**：[OmniDocBench](https://huggingface.co/datasets/opendatalab/OmniDocBench)、[olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench)、[ExtractBench](https://huggingface.co/datasets/llamaindex/ExtractBench)、[READoc](https://github.com/icip-cas/READoc)、[DocX-Bench](https://zenodo.org/records/22828089) 与 [office2pdf](https://github.com/developer0hye/office2pdf)。

完整的第三方版权、原始许可证与 NOTICE 文本归集在 [`assets/licenses/THIRD_PARTY_NOTICES.md`](assets/licenses/THIRD_PARTY_NOTICES.md)，并已直接内嵌于二进制中（可运行 `mdspdf licenses` 离线查阅）。

---

## 开源协议

本项目采用 **GNU General Public License v3.0 or later（`GPL-3.0-or-later`）** 开源许可，详见 [LICENSE](LICENSE)。

对应源码包（`mdspdf-<version>-source.tar.gz`）与 PDFium 源码包（`pdfium-<version>-source.tar.xz`）随同二进制发行件一并发布。

---

## Star History

<a href="https://www.star-history.com/#zhangp365/mdspdf&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
 </picture>
</a>
