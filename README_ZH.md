<div align="center">

# mdspdf

**面向日常工作流与 AI Agent 的极速单文件 PDF 命令行工具**

阅读 · 搜索 · 转换 · 渲染 · 编辑 — Rust 原生 + PDFium + qpdf · 无需 JVM、Python 或外部 PDF 依赖

[![Release](https://img.shields.io/github/v/release/zhangp365/mdspdf?include_prereleases&style=flat-square&logo=github&color=2563eb)](https://github.com/zhangp365/mdspdf/releases)
[![npm](https://img.shields.io/npm/v/@mdspdf/cli?style=flat-square&logo=npm&color=cb3837)](https://www.npmjs.com/package/@mdspdf/cli)
[![GitHub Stars](https://img.shields.io/github/stars/zhangp365/mdspdf?style=flat-square&logo=github&color=eab308)](https://github.com/zhangp365/mdspdf/stargazers)
[![CI](https://img.shields.io/github/actions/workflow/status/zhangp365/mdspdf/ci.yml?style=flat-square&logo=githubactions&label=CI)](https://github.com/zhangp365/mdspdf/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS-4b5563?style=flat-square)](https://github.com/zhangp365/mdspdf/releases)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-ea580c?style=flat-square&logo=rust)](https://www.rust-lang.org/)

[English](README.md) | **简体中文**

[功能特性](#功能特性) · [公开基准实测](#公开基准实测) · [安装](#安装) · [快速上手](#快速上手) · [AI Agent 集成](#ai-agent-集成) · [命令文档](#命令文档) · [从源码构建](#从源码构建) · [更新日志](CHANGELOG_ZH.md)

</div>

---

`mdspdf` 将 PDF 内容提取、全文搜索、页面渲染、结构编辑与格式转换全部打包进**单一独立可执行文件**（约 12–15 MiB）。下载放入 `PATH` 即可在终端或任意 AI Agent 中直接使用，无需安装 Python、JVM 或下载模型。

## 功能特性

- **高保真 PDF 提取与转换**：支持 PDF 转 Markdown（GFM）、纯文本、DOCX 和 HTML；还原多栏阅读顺序、标题层级、复杂表格（合并单元格与跨页续表）、AcroForm 表单字段与批注；自动导出内嵌图片并将矢量图表转图内联，默认过滤重复页眉/页脚与水印。
- **全文搜索与文档探测**：支持查看目录大纲（`--outline`）、估算 Token 与页面画像（`--deep`），并可通过 `search`（别名 `grep` / `find`）在单个或多个 PDF/目录中按正则或纯文本检索并输出上下文行。
- **整页渲染与图片导出**：可将指定页面或局部区域（`--crop`）渲染为 PNG、JPEG 或 WebP（72–600 DPI），也可无损导出 PDF 内嵌图片。
- **完整页面编辑与安全**：支持合并、拆分（逐页或每 N 页）、选页重排与重复页保留、旋转、校验、体积优化，以及基于密码文件的 AES-256 加密/解密。
- **为 AI Agent 原生设计**：贴合直觉的命令与别名、`--json` 独占 `stdout`（附页码/标题/表格/图片索引）、报错自动返回可执行的 `suggestions`、`--max-tokens`/`--max-chars` 上下文预算控制、`--visual-hints` 视觉页提示、防覆盖/签名保护与工作进程隔离。
- **清晰的离线边界**：纯 CPU 规则引擎，不内置 OCR 或数学公式 LaTeX 重建。遇到纯扫描页或不可读页会准确返回 `needs_ocr`（退出码 `4`）；混合文档支持 `--allow-partial` 跳过，或在带图转换时整页入图，便于交给外部 OCR 或多模态模型精准处理。

## 公开基准实测

基于 5 项权威公开基准、共 675 份真实 PDF 的离线横向实测（[完整评测报告](docs/compare/mdspdf_0.9.2_benchmark_report.md)，测试对象为 `mdspdf 0.9.2` 单文件 12.4 MiB、纯 CPU 离线运行）：

### `opendataloader-bench`（200 份真实世界 PDF）

| 解析引擎 | 技术路线 | 综合得分 ↑ | 阅读顺序 (NID) ↑ | 表格 (TEDS) ↑ | 标题 (MHS) ↑ |
| --- | --- | ---: | ---: | ---: | ---: |
| `opendataloader-hybrid` | 规则 + 深度学习 | 0.9066 | 0.9337 | 0.9276 | 0.8208 |
| **`mdspdf`** | **纯 Rust 规则 + PDFium** | **0.8897** | **0.9235** | **0.8748** | **0.8077** |
| `Nutrient` | 商业闭源 SDK | 0.8851 | 0.9250 | 0.7081 | 0.8190 |
| `Docling` | 深度学习 | 0.8817 | 0.8984 | 0.8871 | 0.8240 |
| `Marker` | 深度学习 / VLM | 0.8608 | 0.8897 | 0.8076 | 0.7956 |
| `MinerU` | 深度学习 | 0.8311 | 0.8574 | 0.8730 | 0.7430 |
| `PyMuPDF4LLM` | 轻量布局模型 | 0.7316 | 0.8851 | 0.4010 | 0.4122 |
| `MarkItDown` | 规则解析（Python） | 0.5885 | 0.8437 | 0.2729 | 0.0000 |

- **长文档速度（`Parsebridge 2026`，60 页 EIA 统计报告）**：**`0.87 秒`**（69.4 页/秒），对比 MarkItDown（`4.5 s`）、PyMuPDF4LLM（`13.1 s`）、MinerU（`59.6 s`）、Marker（`81.3 s`）、Docling（`229–244 s`）。
- **扫描页护栏（`olmOCR-Bench`）**：**30/30** 纯扫描件全部精准拦截并返回 `needs_ocr`，无静默空输出或乱码。

## 安装

### 通过 npm 安装（Node / Bun / TypeScript）

```bash
# 全局安装
npm install -g @mdspdf/cli
mdspdf --version

# 或免安装直接运行
npx @mdspdf/cli info report.pdf --json
```

`@mdspdf/cli` 会通过平台 `optionalDependencies`（`@mdspdf/cli-win32-x64`、`@mdspdf/cli-linux-x64-gnu`、`@mdspdf/cli-linux-arm64-gnu`、`@mdspdf/cli-darwin-arm64`）自动拉取对应架构的预编译单文件二进制，无 `postinstall` 脚本。在 Node / Bun / TypeScript 中也可通过 `import { getBinaryPath } from '@mdspdf/cli'` 获取可执行文件路径。

### 下载独立二进制

前往 [GitHub Releases](https://github.com/zhangp365/mdspdf/releases) 下载对应平台的单文件压缩包，解压后将 `mdspdf` 加入系统 `PATH`：

| 平台 | 运行要求 | 发行包命名 |
| --- | --- | --- |
| **Windows x64** | Windows 10+（静态 CRT，无需 VC++ 运行库） | `mdspdf-<version>-x86_64-pc-windows-msvc.zip` |
| **Linux x86_64** | glibc 2.35+（Ubuntu 22.04+ 及兼容发行版） | `mdspdf-<version>-x86_64-unknown-linux-gnu.tar.gz` |
| **Linux arm64** | glibc 2.35+（Ubuntu 22.04+ ARM64 / Graviton） | `mdspdf-<version>-aarch64-unknown-linux-gnu.tar.gz` |
| **macOS arm64** | Apple Silicon，macOS 12.0+ | `mdspdf-<version>-aarch64-apple-darwin.tar.gz` |

**AI Agent 一键安装 Prompt**（直接复制发给你的 Agent 自动完成安装）：

```text
请从 https://github.com/zhangp365/mdspdf/releases 下载适配我当前操作系统和架构的最新版 mdspdf，核对 SHA256SUMS 校验和，解压出可执行文件（确保重命名为 mdspdf，Windows 下为 mdspdf.exe；macOS/Linux 赋予可执行权限），将其放到系统 PATH 目录中，并运行 `mdspdf --version` 验证安装成功。
```

<details>
<summary>校验文件、macOS Gatekeeper 与可选 Pandoc 安装说明</summary>

- **校验压缩包**：与发行页中的 `SHA256SUMS` 核对：
  - Windows（PowerShell）：`Get-FileHash .\mdspdf-*.zip -Algorithm SHA256`
  - Linux：`sha256sum -c SHA256SUMS --ignore-missing`
  - macOS：`shasum -a 256 -c SHA256SUMS --ignore-missing`
- **macOS Gatekeeper**：当前为 ad-hoc 签名。使用 `curl -fsSLO` 下载可避免隔离属性；若经浏览器下载遇拦截，核对校验和后执行 `xattr -d com.apple.quarantine ./mdspdf`。
- **可选依赖 — Pandoc 3.10+**（仅 PDF → DOCX/HTML 与 MD ↔ DOCX ↔ HTML 互转需要；所有核心 PDF 功能完全零外部依赖）：
  - Windows：`winget install --source winget --exact --id JohnMacFarlane.Pandoc`
  - macOS：`brew install pandoc`
  - Linux 及其他系统：[Pandoc 官方安装指南](https://pandoc.org/installing.html)

</details>

## 快速上手

```bash
# 查看摘要、目录大纲与全文搜索
mdspdf info report.pdf --outline
mdspdf search "revenue" report.pdf -C 2 --ignore-case

# PDF 转 Markdown、纯文本、Word（DOCX）或 HTML
mdspdf report.pdf -o report.md
mdspdf report.pdf -o report.md --no-images --max-tokens 8000
mdspdf report.pdf -o report.docx
mdspdf convert notes.md -o notes.docx --reference-doc style.docx

# 整页或局部裁剪渲染、导出内嵌图片
mdspdf render report.pdf --pages 1-3 --dpi 300 -o pages/
mdspdf render report.pdf --pages 5 --crop 0,0.5,1,0.5 -o figure.png
mdspdf extract-images report.pdf -o images/

# 页面编辑与加密安全
mdspdf merge a.pdf b.pdf -o merged.pdf
mdspdf select report.pdf --pages 5,1-3,1 -o excerpt.pdf
mdspdf split report.pdf --every 5 -o parts/
mdspdf rotate report.pdf --degrees 90 --pages 2-4 -o rotated.pdf
mdspdf optimize report.pdf -o optimized.pdf
mdspdf encrypt report.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf
mdspdf decrypt locked.pdf --password-file user.txt -o unlocked.pdf
```

### 文档转换支持矩阵

| 源格式 ↓ / 目标格式 → | MD / GFM | TXT | DOCX | HTML |
| --- | :---: | :---: | :---: | :---: |
| **PDF** | 内置 | 内置 | 内置 + Pandoc | 内置 + Pandoc |
| **MD / GFM** | Pandoc（方言） | Pandoc | Pandoc | Pandoc |
| **DOCX** | Pandoc | Pandoc | — | Pandoc |
| **HTML** | Pandoc | Pandoc | Pandoc | — |

## AI Agent 集成

将 `mdspdf` 加入系统 `PATH`，直接让 **Claude Code**、**Codex CLI**、**OpenCode**、**Cursor** 等支持命令行的 Agent 调用即可 —— **无需配置 MCP，也无需注入冗长 SKILL 文档**。

- **结构化 `--json` 输出**：独占 `stdout`（诊断写 `stderr`），返回页码、标题、表格与图片坐标索引，方便按需精准读取。
- **自愈式报错**：子命令或参数有误时返回经校验的可重试 `suggestions` 数组与语义化退出码（`0` 成功、`2` 参数/保护、`3` 文件/密码、`4` 需 OCR、`7` 部分交付、`8` 缺 Pandoc）。
- **省 Token 工作流**：先用 `info --outline` 或 `search` 定位，再用 `--max-tokens` 和 `--visual-hints` 受控提取正文，对图表、公式或扫描页按需调用 `render --crop` 局部看图。
- **默认安全护栏**：构建期禁用 V8/XFA、在沙箱化工作进程中隔离 PDF 解析（环境变量白名单 + Linux seccomp-BPF / macOS Seatbelt）、自动过滤隐藏/低对比度文本并输出 `hidden_text_filtered` 提示词注入审计告警，默认拒绝覆盖、改写前检查数字签名、拒绝明文密码参数并原子提交产物。
- **盲测表现**：在 OpenCode、Claude Code 与 Codex CLI（各 3 模型）的 189 项新会话盲测中，**首条命令通过率 78.3%**，**一次帮助内通过率 97.4%**，**最终验证通过率 99.5%**（[详细结果](docs/test/全命令-Agent盲测-三模型复测.md)）。

## 命令文档

- **[完整命令参考](docs/命令参考.md)** — 全部子命令、别名、页码语法、转换规则、JSON 字段、退出码与 `qpdf`/`pandoc` 高级入口。
- 终端内可直接运行 `mdspdf --help` 或 `mdspdf help <命令>` 查看即时帮助。
- 运行 `mdspdf doctor --json` 检查内置引擎与系统 Pandoc 状态。
- 运行 `mdspdf licenses` 离线查阅全部内置第三方许可声明。

## 从源码构建

需要 Rust（[`rust-toolchain.toml`](rust-toolchain.toml)）、Python 3.10+、CMake 3.24+、Ninja 与平台 C/C++ 工具链（Windows 需 MSVC 14.44+，Linux 需 GCC / glibc 2.35，macOS 需 Xcode / Clang）。

```bash
# 1. 拉取并静态构建固定版本的原生依赖（PDFium + qpdf/zlib/libjpeg-turbo）
python xtask/native.py

# 2. 编译独立发行版二进制
cargo build --locked --release -p mdspdf-cli
```

<details>
<summary>运行校验与测试</summary>

```bash
python xtask/sync_licenses.py --check --require-native
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --features mdspdf-cli/test-hooks
```

</details>

## 致谢

本项目基于 [PDFium](https://pdfium.googlesource.com/pdfium/)（经由 [kognitos/pdfium-static](https://github.com/kognitos/pdfium-static)）、[qpdf](https://github.com/qpdf/qpdf)、[opendataloader-pdf](https://github.com/opendataloader-project/opendataloader-pdf) 与 [veraPDF-wcag-algs](https://github.com/veraPDF/veraPDF-wcag-algs)（移植为纯 Rust 的 `opendataloader-rs`）、[Pandoc](https://pandoc.org/)、[zlib](https://zlib.net/)、[libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo) 及 Rust 开源生态构建。完整第三方许可与 NOTICE 见 [`assets/licenses/THIRD_PARTY_NOTICES.md`](assets/licenses/THIRD_PARTY_NOTICES.md)，并可通过 `mdspdf licenses` 离线查阅。

## 开源协议

主项目采用 **Apache License 2.0（`Apache-2.0`）** 开源许可，`ports/opendataloader-rs` 中源自 `veraPDF-wcag-algs` 的若干文件采用文件级弱 Copyleft 许可 **Mozilla Public License 2.0（`MPL-2.0`）**（发行件综合 SPDX：`Apache-2.0 AND MPL-2.0`），详见 [LICENSE](LICENSE) 与 [LICENSE-MPL-2.0](LICENSE-MPL-2.0)。

## Star History

<a href="https://www.star-history.com/#zhangp365/mdspdf&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
 </picture>
</a>
