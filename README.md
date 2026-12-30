<div align="center">

# mdspdf

**A fast, single-binary PDF CLI for everyday workflows and AI Agents.**

Read · Search · Convert · Render · Edit — native Rust + PDFium + qpdf · No JVM, Python, or external PDF libs

[![Release](https://img.shields.io/github/v/release/zhangp365/mdspdf?include_prereleases&style=flat-square&logo=github&color=2563eb)](https://github.com/zhangp365/mdspdf/releases)
[![npm](https://img.shields.io/npm/v/@mdspdf/cli?style=flat-square&logo=npm&color=cb3837)](https://www.npmjs.com/package/@mdspdf/cli)
[![GitHub Stars](https://img.shields.io/github/stars/zhangp365/mdspdf?style=flat-square&logo=github&color=eab308)](https://github.com/zhangp365/mdspdf/stargazers)
[![CI](https://img.shields.io/github/actions/workflow/status/zhangp365/mdspdf/ci.yml?style=flat-square&logo=githubactions&label=CI)](https://github.com/zhangp365/mdspdf/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS-4b5563?style=flat-square)](https://github.com/zhangp365/mdspdf/releases)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-ea580c?style=flat-square&logo=rust)](https://www.rust-lang.org/)

**English** | [简体中文](README_ZH.md)

[Features](#features) · [Benchmarks](#benchmarks) · [Installation](#installation) · [Quick Start](#quick-start) · [AI Agents](#using-with-ai-agents) · [Commands](#command-reference) · [Build](#building-from-source) · [Changelog](CHANGELOG.md)

</div>

---

`mdspdf` packs PDF extraction, search, rendering, editing, and document conversion into **one standalone static executable** (~12–15 MiB). Drop it on your `PATH` and run it directly from your terminal or any coding agent — no Python environment, no JVM, and no model downloads.

## Features

- **High-fidelity PDF extraction**: Converts PDFs to Markdown (GFM), plain text, DOCX, and HTML. Preserves multi-column reading order, headings, lists, complex tables (`rowspan`/`colspan` and cross-page merges), AcroForm fields, and annotations. Automatically extracts embedded images and rasterizes vector charts inline, while filtering repeated headers, footers, and watermarks.
- **Full-text search & document exploration**: Inspect metadata, outlines (`--outline`), token estimates, and page profiles (`--deep`), or search across PDFs and directories with regex/literal matching (`search` / `grep` / `find`) and surrounding context.
- **Page rendering & asset export**: Render selected pages — or exact regions via `--crop` — to PNG, JPEG, or WebP (72–600 DPI), or export embedded images losslessly.
- **Complete PDF editing & security**: Merge, split (per page or every N pages), select/reorder/duplicate pages, rotate, validate, optimize, and AES-256 encrypt/decrypt using password files.
- **Built for AI Agents**: Intuitive syntax and aliases, deterministic `--json` output with page/heading/table/image indexes, self-correcting retry `suggestions`, context budget controls (`--max-tokens` / `--max-chars`), `--visual-hints` for pages needing visual inspection, overwrite/signature guards, and isolated worker processes.
- **Clear offline boundaries**: `mdspdf` is a pure CPU rule-based engine — it does not bundle OCR or LaTeX formula reconstruction. Scanned or unreadable pages are cleanly flagged with `needs_ocr` (exit code `4`), and mixed documents can either skip them (`--allow-partial`) or embed full-page images for an external OCR or VLM to inspect.

## Benchmarks

Evaluated offline across 675 public PDFs from 5 published benchmarks ([full report](docs/compare/mdspdf_0.9.2_benchmark_report.md), `mdspdf 0.9.2` single binary, 12.4 MiB, CPU-only):

### `opendataloader-bench` (200 real-world PDFs)

| Engine | Approach | Overall ↑ | Reading Order (NID) ↑ | Table (TEDS) ↑ | Heading (MHS) ↑ |
| --- | --- | ---: | ---: | ---: | ---: |
| `opendataloader-hybrid` | Rules + Deep Learning | 0.9066 | 0.9337 | 0.9276 | 0.8208 |
| **`mdspdf`** | **Pure Rust Rules + PDFium** | **0.8897** | **0.9235** | **0.8748** | **0.8077** |
| `Nutrient` | Commercial SDK | 0.8851 | 0.9250 | 0.7081 | 0.8190 |
| `Docling` | Deep Learning | 0.8817 | 0.8984 | 0.8871 | 0.8240 |
| `Marker` | Deep Learning / VLM | 0.8608 | 0.8897 | 0.8076 | 0.7956 |
| `MinerU` | Deep Learning | 0.8311 | 0.8574 | 0.8730 | 0.7430 |
| `PyMuPDF4LLM` | Lightweight Layout | 0.7316 | 0.8851 | 0.4010 | 0.4122 |
| `MarkItDown` | Rule-based (Python) | 0.5885 | 0.8437 | 0.2729 | 0.0000 |

- **Speed (`Parsebridge 2026`, 60-page EIA statistical report)**: **`0.87 s`** (69.4 pages/sec) vs. MarkItDown (`4.5 s`), PyMuPDF4LLM (`13.1 s`), MinerU (`59.6 s`), Marker (`81.3 s`), and Docling (`229–244 s`).
- **Scan detection (`olmOCR-Bench`)**: **30/30** scanned PDFs accurately flagged as `needs_ocr` with zero silent empty outputs.

## Installation

### Install via npm (Node / Bun / TypeScript)

```bash
# Global install
npm install -g @mdspdf/cli
mdspdf --version

# Or run directly without installing
npx @mdspdf/cli info report.pdf --json
```

`@mdspdf/cli` automatically pulls the matching prebuilt static binary via platform `optionalDependencies` (`@mdspdf/cli-win32-x64`, `@mdspdf/cli-linux-x64-gnu`, `@mdspdf/cli-linux-arm64-gnu`, `@mdspdf/cli-darwin-arm64`) with no `postinstall` script. You can also resolve the binary path programmatically in Node/Bun/TypeScript via `import { getBinaryPath } from '@mdspdf/cli'`.

### Download standalone binary

Download the prebuilt single-file archive for your platform from [GitHub Releases](https://github.com/zhangp365/mdspdf/releases) and place `mdspdf` on your `PATH`:

| Platform | Requirements | Archive Pattern |
| --- | --- | --- |
| **Windows x64** | Windows 10+ (static CRT, no VC++ redist needed) | `mdspdf-<version>-x86_64-pc-windows-msvc.zip` |
| **Linux x86_64** | glibc 2.35+ (Ubuntu 22.04+ and compatible) | `mdspdf-<version>-x86_64-unknown-linux-gnu.tar.gz` |
| **Linux arm64** | glibc 2.35+ (Ubuntu 22.04+ ARM64 / Graviton) | `mdspdf-<version>-aarch64-unknown-linux-gnu.tar.gz` |
| **macOS arm64** | Apple Silicon, macOS 12.0+ | `mdspdf-<version>-aarch64-apple-darwin.tar.gz` |

**Quick install prompt for AI Agents** (copy and paste to let your Agent install automatically):

```text
Download the latest mdspdf release for my OS and architecture from https://github.com/zhangp365/mdspdf/releases, verify its SHA-256 against SHA256SUMS, extract the binary (ensure it is named `mdspdf`, or `mdspdf.exe` on Windows, and executable on macOS/Linux), place it in a directory on my PATH, and verify with `mdspdf --version`.
```

<details>
<summary>Checksum verification, macOS Gatekeeper, and optional Pandoc setup</summary>

- **Verify checksums** against `SHA256SUMS` from the release page:
  - Windows (PowerShell): `Get-FileHash .\mdspdf-*.zip -Algorithm SHA256`
  - Linux: `sha256sum -c SHA256SUMS --ignore-missing`
  - macOS: `shasum -a 256 -c SHA256SUMS --ignore-missing`
- **macOS Gatekeeper**: Binaries are currently ad-hoc signed. Downloading via `curl -fsSLO` avoids quarantine; if downloaded in a browser, verify the checksum and run `xattr -d com.apple.quarantine ./mdspdf`.
- **Optional — Pandoc 3.10+** (only needed for PDF → DOCX/HTML and MD ↔ DOCX ↔ HTML conversion; all core PDF operations work completely offline without Pandoc):
  - Windows: `winget install --source winget --exact --id JohnMacFarlane.Pandoc`
  - macOS: `brew install pandoc`
  - Linux / others: [Pandoc Installing Guide](https://pandoc.org/installing.html)

</details>

## Quick Start

```bash
# Inspect metadata, outline, and search inside PDFs
mdspdf info report.pdf --outline
mdspdf search "revenue" report.pdf -C 2 --ignore-case

# Convert PDF to Markdown, plain text, Word (DOCX), or HTML
mdspdf report.pdf -o report.md
mdspdf report.pdf -o report.md --no-images --max-tokens 8000
mdspdf report.pdf -o report.docx
mdspdf convert notes.md -o notes.docx --reference-doc style.docx

# Render pages (or cropped regions) and extract embedded images
mdspdf render report.pdf --pages 1-3 --dpi 300 -o pages/
mdspdf render report.pdf --pages 5 --crop 0,0.5,1,0.5 -o figure.png
mdspdf extract-images report.pdf -o images/

# Edit and secure PDFs
mdspdf merge a.pdf b.pdf -o merged.pdf
mdspdf select report.pdf --pages 5,1-3,1 -o excerpt.pdf
mdspdf split report.pdf --every 5 -o parts/
mdspdf rotate report.pdf --degrees 90 --pages 2-4 -o rotated.pdf
mdspdf optimize report.pdf -o optimized.pdf
mdspdf encrypt report.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf
mdspdf decrypt locked.pdf --password-file user.txt -o unlocked.pdf
```

### Supported Conversions

| Source ↓ / Target → | MD / GFM | TXT | DOCX | HTML |
| --- | :---: | :---: | :---: | :---: |
| **PDF** | Built-in | Built-in | Built-in + Pandoc | Built-in + Pandoc |
| **MD / GFM** | Pandoc (dialect) | Pandoc | Pandoc | Pandoc |
| **DOCX** | Pandoc | Pandoc | — | Pandoc |
| **HTML** | Pandoc | Pandoc | Pandoc | — |

## Using with AI Agents

Put `mdspdf` on your `PATH` and tell **Claude Code**, **Codex CLI**, **OpenCode**, **Cursor**, or any shell-capable agent to use it — no MCP server or custom SKILL prompt required.

- **Structured `--json` output**: Owns `stdout` exclusively (diagnostics go to `stderr`) and includes page, heading, table, and image coordinate indexes for fast targeted reads.
- **Self-healing errors**: Unknown subcommands or flags return validated, runnable `suggestions` arrays alongside semantic exit codes (`0` ok, `2` usage/guard, `3` input/password, `4` `needs_ocr`, `7` partial, `8` missing Pandoc).
- **Agent-friendly reading flow**: Start with `info --outline` or `search`, pull bounded Markdown with `--max-tokens` and `--visual-hints`, then call `render --crop` on charts, math, or scanned pages.
- **Safety by default**: Disables V8/XFA at build time, isolates PDF parsing in sandboxed workers (allowlisted env + Linux seccomp-BPF / macOS Seatbelt), filters hidden/low-contrast text with `hidden_text_filtered` prompt-injection audit warnings, refuses accidental overwrites, checks digital signatures before rewriting, rejects plaintext password flags, and commits outputs atomically.
- **Blind-tested**: Across 189 fresh-session trials on OpenCode, Claude Code, and Codex CLI (3 models each), **78.3% passed on the first command**, **97.4% within one help call**, and **99.5% passed final verification** ([results](docs/test/全命令-Agent盲测-三模型复测.md)).

## Command Reference

- **[Complete Command Reference](docs/COMMAND_REFERENCE.md)** — full command list, aliases, page specs, conversion rules, JSON schemas, exit codes, and `qpdf`/`pandoc` pass-throughs.
- Run `mdspdf --help` or `mdspdf help <command>` in your terminal.
- Run `mdspdf doctor --json` to verify bundled engines and system Pandoc.
- Run `mdspdf licenses` to view bundled third-party notices offline.

## Building from Source

Requires Rust ([`rust-toolchain.toml`](rust-toolchain.toml)), Python 3.10+, CMake 3.24+, Ninja, and a platform C/C++ toolchain (MSVC 14.44+ on Windows, GCC/glibc 2.35 on Linux, Xcode/Clang on macOS).

```bash
# 1. Fetch and build pinned native static libraries (PDFium + qpdf/zlib/libjpeg-turbo)
python xtask/native.py

# 2. Build the standalone release binary
cargo build --locked --release -p mdspdf-cli
```

<details>
<summary>Running checks and tests</summary>

```bash
python xtask/sync_licenses.py --check --require-native
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --features mdspdf-cli/test-hooks
```

</details>

## Acknowledgements

Built with [PDFium](https://pdfium.googlesource.com/pdfium/) (via [kognitos/pdfium-static](https://github.com/kognitos/pdfium-static)), [qpdf](https://github.com/qpdf/qpdf), [opendataloader-pdf](https://github.com/opendataloader-project/opendataloader-pdf) and [veraPDF-wcag-algs](https://github.com/veraPDF/veraPDF-wcag-algs) (ported into `opendataloader-rs`), [Pandoc](https://pandoc.org/), [zlib](https://zlib.net/), [libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo), and the Rust ecosystem. Full third-party attributions are in [`assets/licenses/THIRD_PARTY_NOTICES.md`](assets/licenses/THIRD_PARTY_NOTICES.md) and embedded in `mdspdf licenses`.

## License

Licensed under **Apache License 2.0 (`Apache-2.0`)**, with file-level **Mozilla Public License 2.0 (`MPL-2.0`)** for `veraPDF-wcag-algs` derivatives in `ports/opendataloader-rs` (combined release SPDX: `Apache-2.0 AND MPL-2.0`). See [LICENSE](LICENSE) and [LICENSE-MPL-2.0](LICENSE-MPL-2.0).

## Star History

<a href="https://www.star-history.com/#zhangp365/mdspdf&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
 </picture>
</a>
