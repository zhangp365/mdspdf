<div align="center">

# mdspdf

**A blazing-fast, all-in-one PDF CLI engineered for AI Agents and everyday workflows.**

Single static binary · Zero training required · Token-efficient by design · Native Rust + PDFium + qpdf

[![Release](https://img.shields.io/github/v/release/zhangp365/mdspdf?include_prereleases&style=flat-square&logo=github&color=2563eb)](https://github.com/zhangp365/mdspdf/releases)
[![GitHub Stars](https://img.shields.io/github/stars/zhangp365/mdspdf?style=flat-square&logo=github&color=eab308)](https://github.com/zhangp365/mdspdf/stargazers)
[![CI](https://img.shields.io/github/actions/workflow/status/zhangp365/mdspdf/ci.yml?style=flat-square&logo=githubactions&label=CI)](https://github.com/zhangp365/mdspdf/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS-4b5563?style=flat-square)](https://github.com/zhangp365/mdspdf/releases)
[![Rust](https://img.shields.io/badge/Built%20with-Rust-ea580c?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![License](https://img.shields.io/badge/License-GPL--3.0--or--later-16a34a?style=flat-square)](LICENSE)

**English** | [简体中文](README_ZH.md)

[Why mdspdf](#why-mdspdf) · [Benchmarks](#performance-benchmarks) · [Toolkit](#comprehensive-pdf-toolkit) · [Quick Start](#quick-start) · [AI Agents](#built-for-ai-agents) · [Commands](#command-reference) · [Build](#building-from-source) · [Changelog](CHANGELOG.md) · [Acknowledgements](#acknowledgements)

</div>

---

`mdspdf` turns messy PDF workflows into clean, instant command-line calls. Whether you are reading complex multi-column PDFs into clean Markdown, merging/splitting/encrypting files, extracting embedded images, or converting documents to Word/HTML, `mdspdf` ships everything in **one standalone executable** (~12.4 MiB on Windows / ~14.8 MiB on Linux) with **no JVM, no Python runtime, and no external PDF libraries required**.

---

## Why mdspdf?

### 🤖 1. Built for AI Agents — Zero Training, Massive Token Savings

Traditional CLI tools and heavy MCP servers force you to stuff thousands of tokens of tool schemas, skill docs, and retry logs into every Agent session. `mdspdf` is designed from the ground up to feel natural to AI Agents right out of the box:

- **Zero training & zero SKILL overhead**: Drop `mdspdf` into `PATH` and let your Agent use it immediately—no lengthy system prompts, no custom SKILL injection, no MCP server setup.
- **Intuitive syntax that matches Agent habits**: Supports concise shorthands (`mdspdf report.pdf -o report.md`), natural command/flag aliases (`select` / `extract-pages`, `check` / `validate`, `--angle` / `--degrees`, `--size` / `--every`, `--out` / `-o`), and positional outputs (`<cmd> input output`), cutting down trial-and-error rounds and saving substantial context tokens.
- **Deterministic JSON & self-healing errors**: `--json` outputs a clean, predictable schema exclusively to `stdout` (diagnostics to `stderr`) with semantic exit codes. When an Agent guesses an unknown subcommand or flag, `mdspdf` replies with validated, ready-to-run retry `suggestions`.
- **Built-in safety guardrails.** Refuses accidental file overwrites, checks for signatures before rewriting a PDF, rejects raw password options without echoing their values, and commits outputs atomically with cleanup on timeout or cancellation. Pass password-file paths directly to `mdspdf`.
- **Blind Agent testing.** OpenCode, Claude Code, and Codex CLI each ran the same tasks with three models in fresh sessions. Each session received the tool name, inputs, and a natural-language task. Across 189 regular trials, **148 passed on the first command (78.3%)**, **184 passed within one help call**, and **188 passed final verification**. [Method and results](docs/test/全命令-Agent盲测-三模型复测.md)

### ⚡ 2. Blazing Fast & Ultra-Lightweight

Powered by statically linked **PDFium**, statically linked **qpdf**, and our zero-dependency pure Rust layout analysis engine (**`opendataloader-rs`**):

- **Millisecond-level extraction**: **21 ms** median in-process engine time and **89 ms** median cold-start wall time per PDF—**~15× faster** cold start than JVM-based layout engines.
- **~99% lower memory usage**: **8.25 MiB** median peak memory vs. **675.76 MiB** for Java rule-mode extraction.
- **High-concurrency stability**: Passes 48 concurrent mixed PDF jobs (16×3 stress suite) in **0.44 s** on Linux and **3.59 s** on Windows with zero leftover temp files or orphan processes.

### 🧰 3. Comprehensive, All-in-One PDF Toolkit

One single binary covers the full lifecycle of everyday PDF and document tasks:

- **Smart Reading & High-Fidelity Extraction**: Multi-column reading order, headings, lists, header/footer filtering, bordered/borderless/cross-page tables (GFM pipe tables + clean inline HTML `<table>` for merged cells), clean CJK spacing, plain text extraction, and automatic scanned-page OCR detection.
- **Full Page & Structural Editing**: Merge, split (per page or every N pages), page selection & reordering (preserving duplicates like `5,1-3,1`), rotation, structure validation, and optimization with byte-savings reporting.
- **Security & Asset Extraction**: AES-256 (R6) encryption/decryption via password files, embedded image extraction (lossless JPEG export & PNG decoding with alpha SMask compositing), and digital signature pre-flight protection.
- **Document Conversion**: PDF → Markdown / Plain Text / DOCX (auto-selecting CJK or default A4 templates, preserving merged table cells and embedding images) / HTML, plus Markdown ↔ DOCX ↔ HTML conversion via on-demand Pandoc 3.10+.
- **Power-User Escape Hatches**: Built-in read-only `mdspdf qpdf ...` inspection and controlled local `mdspdf pandoc ...` execution.

---

## Performance Benchmarks

Measured on the 45-document (61-page) public PDF benchmark suite (`tests/pdf-baseline.json`, Windows x64 Release), comparing `mdspdf` against upstream Java rule-mode `opendataloader-pdf 2.5.24`:

| Metric | `opendataloader-pdf 2.5.24` (Java) | `mdspdf 0.9.0` (Rust + PDFium) | Improvement |
| --- | ---: | ---: | --- |
| Total Cold-Start Time (45 PDFs) | 71,104 ms | **4,599 ms** | **15.5× faster** |
| Median Cold-Start Time / PDF | 1,443 ms | **89 ms** | **16.2× faster** |
| Median In-Process Engine Time | — | **21 ms** | Instant |
| Median Peak Memory (Process Tree) | 675.76 MiB | **8.25 MiB** | **-98.8% RAM** |
| Reference Markdown Similarity (8 docs) | 0.706 | **0.883** | **+25.1% quality** |
| Merged Table Cells Preserved (`rowspan`/`colspan`) | 0 | **69** | Preserved |
| Body Text Character Recall (DOCX benchmark) | — | **99.82%** | High fidelity |
| Scanned-Page OCR Detection / False Positives | N/A | **5/5 detected · 0 false positives** | Reliable |

> Full methodology, dual-platform consistency (95 public PDFs), and quality gates are archived in [PDFium Port Acceptance](docs/PDFium移植验收.md) and [M3 Acceptance Report](docs/M3验收.md).

---

## Comprehensive PDF Toolkit

| Category | Capabilities | Representative Commands |
| --- | --- | --- |
| **Inspect & Validate** | Page count, metadata, encryption, signatures, scanned-page OCR warnings, PDF structure check | `info`, `validate` (`check`) |
| **Extract Content** | Layout-aware PDF → Markdown (GFM), plain text, embedded images (JPEG / PNG + alpha), partial delivery on mixed scan docs | `convert`, `extract-text`, `extract-images`, `--allow-partial` |
| **Page Manipulation** | Merge PDFs in order, split per page or every N pages, select/reorder/duplicate pages, rotate 90°/180°/270° | `merge`, `split`, `extract-pages` (`select`), `rotate` |
| **Optimize & Secure** | Structural optimization with size report, AES-256 (R6) encryption & decryption via UTF-8 password files | `optimize`, `encrypt`, `decrypt` |
| **Document Conversion** | PDF → DOCX/HTML with merged-cell preservation & auto CJK templates; MD ↔ DOCX ↔ HTML with custom `--reference-doc` | `convert` (uses system Pandoc 3.10+ on demand) |
| **Advanced & Diagnostics** | Read-only `qpdf` inspection, controlled local `pandoc`, environment health check, offline license audit | `qpdf`, `pandoc`, `doctor`, `licenses` (`license`) |

### Document Conversion Matrix

| Source ↓ / Target → | MD / GFM | TXT | DOCX | HTML |
| --- | :---: | :---: | :---: | :---: |
| **PDF** | ✅ Built-in (GFM) | ✅ Built-in | ✅ Built-in + Pandoc | ✅ Built-in + Pandoc |
| **MD / GFM** | ✅ Pandoc (dialect) | ✅ Pandoc | ✅ Pandoc | ✅ Pandoc |
| **DOCX** | ✅ Pandoc | ✅ Pandoc | — | ✅ Pandoc |
| **HTML** | ✅ Pandoc | ✅ Pandoc | ✅ Pandoc | — |

> **Zero external dependencies for core PDF work**: All PDF inspection, validation, Markdown/text extraction, merging, splitting, page selection, rotation, optimization, encryption/decryption, and image extraction work completely offline without installing Pandoc, qpdf, or PDFium.
>
> **Scope note**: `mdspdf` accurately detects scanned pages requiring OCR and reports `needs_ocr` (with optional `--allow-partial` for readable pages), rather than running cloud/ML OCR. Full-page rasterization, watermarking, PDF forms, and DOCX → PDF are not included in v0.9.

---

## Quick Start

### 1. Download Prebuilt Binary

Download the archive for your platform from [GitHub Releases](https://github.com/zhangp365/mdspdf/releases) alongside `SHA256SUMS`:

| Platform | Target Baseline | Archive | Verify Checksum |
| --- | --- | --- | --- |
| **Windows x64** | Windows 10+ (static CRT, no VC++ redist needed) | `mdspdf-0.9.0-x86_64-pc-windows-msvc.zip` | `Get-FileHash .\mdspdf-0.9.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256` |
| **Linux x86_64** | glibc 2.35+ (Ubuntu 22.04+ and compatible distros) | `mdspdf-0.9.0-x86_64-unknown-linux-gnu.tar.gz` | `sha256sum -c SHA256SUMS --ignore-missing` |
| **macOS arm64** | Apple Silicon, macOS 12.0+ | `mdspdf-0.9.0-aarch64-apple-darwin.tar.gz` | `shasum -a 256 -c SHA256SUMS --ignore-missing` |

<details>
<summary>Platform signing & optional Pandoc installation notes</summary>

- **macOS arm64**: Signed ad-hoc (not Apple-notarized yet). Downloading via `curl -fsSLO` avoids quarantine attributes; if downloaded through a browser and prompted by Gatekeeper, verify `SHA256SUMS` and run:
  ```sh
  xattr -d com.apple.quarantine ./mdspdf
  ```
- **Windows x64**: Not Authenticode-signed yet. If SmartScreen prompts on a browser download, verify `SHA256SUMS` before allowing execution.
- **Optional — Pandoc 3.10+** (only needed for PDF → DOCX/HTML and MD/DOCX/HTML conversions):
  - Windows: `winget install --source winget --exact --id JohnMacFarlane.Pandoc`
  - macOS: `brew install pandoc` (ensure GUI Agent hosts include `/opt/homebrew/bin` in `PATH`)
  - Linux / other platforms: see the [Pandoc Installing Guide](https://pandoc.org/installing.html)

</details>

### 2. Run in Seconds

```bash
# Inspect PDF metadata, page count, encryption, signatures, and OCR flags
mdspdf report.pdf
mdspdf info report.pdf --json

# Convert PDF to clean Markdown or Word (DOCX)
mdspdf report.pdf -o report.md
mdspdf report.pdf -o report.docx

# Merge, select/reorder pages, split, and rotate
mdspdf merge a.pdf b.pdf -o merged.pdf
mdspdf select report.pdf --pages 5,1-3,1 -o excerpt.pdf
mdspdf split report.pdf --every 5 -o parts/
mdspdf rotate report.pdf --degrees 90 --pages 2-4 -o rotated.pdf

# Optimize, encrypt (AES-256), decrypt, and extract embedded images
mdspdf optimize report.pdf -o optimized.pdf
mdspdf encrypt report.pdf --user-password-file user.txt --owner-password-file owner.txt -o locked.pdf
mdspdf decrypt locked.pdf --password-file user.txt -o unlocked.pdf
mdspdf extract-images report.pdf -o images/

# Convert between Markdown, DOCX, and HTML (with optional Word template)
mdspdf convert notes.md -o notes.docx --reference-doc style.docx
```

---

## Built for AI Agents

To empower **Claude Code**, **Codex CLI**, **OpenCode**, **Cursor**, or any shell-capable Agent:

1. Put `mdspdf` on your `PATH`.
2. Simply tell the Agent what you want done with your PDFs using `mdspdf`—**no prompt engineering or SKILL file required**.

### Structured JSON Output (`--json`)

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

### Self-Correcting Retry Suggestions

Even if an Agent guesses an unfamiliar verb like `inspect`, `mdspdf` returns a verified command array it can execute on the very next step:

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

### Predictable Exit Codes

| Exit Code | Meaning | Agent Action |
| :---: | --- | --- |
| `0` | Success (`status=ok`) | Read `outputs` & any `warnings` |
| `2` | Invalid arguments, overwrite guard, or signed PDF guard | Follow `error.code` / `suggestions`, or confirm with user (`--force` / `--ignore-signatures`) |
| `3` | Corrupted input or password required / invalid | Request password file (`--password-file`) or valid input |
| `4` | `needs_ocr` (no output written) | Select readable pages, retry with `--allow-partial -o FILE`, or inform user |
| `6` | `resource_limit` (timeout or size cap) | Narrow `--pages` or raise `--timeout-seconds` |
| `7` | Partial delivery (`status=partial`) | Report `processed_pages` and `skipped_pages` to user |
| `8` | Pandoc missing or version < 3.10 | Show returned `install_url` & retry original command once installed |
| `130` | Interrupted (`SIGINT` / `Ctrl+C`) | Temporary files already cleaned up automatically |

---

## Command Reference

All subcommands, aliases, page range rules (`N`, `N-M`, `N-`, `-N`, `odd`, `even`, `last`), JSON schemas, and advanced `qpdf` / `pandoc` pass-through options are documented in:

- **[Complete Command Reference (Chinese)](docs/命令参考.md)**
- Run `mdspdf --help` or `mdspdf help <command>` directly in your terminal.
- Run `mdspdf doctor --json` to inspect built-in engines and system Pandoc availability.
- Run `mdspdf licenses` (or `--json`) to inspect all bundled third-party notices offline.

---

## Building from Source

### Prerequisites

- **Rust** (pinned via [`rust-toolchain.toml`](rust-toolchain.toml))
- **Python 3.10+**, **CMake 3.24+**, **Ninja**, and a platform C/C++ toolchain:
  - **Windows x64**: Visual Studio 2022 17.14+ (MSVC 14.44+) & Windows SDK (static `/MT` CRT)
  - **Linux x86_64**: GCC on Ubuntu 22.04 / glibc 2.35 (container entrypoint: `xtask/ci-linux.sh`)
  - **macOS arm64**: Xcode / Apple Clang with `MACOSX_DEPLOYMENT_TARGET=12.0` (`xtask/ci-macos.sh`)

### Build Release Binary

```bash
# 1. Fetch & build pinned native static libraries (PDFium + symbol-isolated qpdf/zlib/libjpeg-turbo)
python xtask/native.py

# 2. Build the standalone release binary
cargo build --locked --release -p mdspdf-cli
```

> **Windows PowerShell tip**: If a newly installed `cargo` is not yet in your open terminal `PATH`, run `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"` before `cargo build`. If qpdf is already built locally, use `python xtask/native.py --only-pdfium`.

### Publish a Release

Run `python xtask/release_version.py --tag v0.9.3` with the intended version to update `Cargo.toml` and `Cargo.lock`. Open a pull request to `main` and wait for **Verify release bundle**. It runs after the Windows, Linux, and macOS builds and tests pass, then checks the release archives, source bundles, and checksums.

Merging a new workspace version into `main` starts the release workflow. CI builds and verifies the merged commit, then creates its version tag and publishes the release. A manual **CI** run uses the selected branch's workspace version and publishes only when `publish_release` is enabled. **Release From Latest CI** can reuse artifacts from a successful push or manual CI run.

<details>
<summary>Verification, acceptance test suite & release packaging commands</summary>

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

On Linux / macOS, replace `target/release/mdspdf.exe` with `target/release/mdspdf`. For benchmark datasets, clean-env scripts, and acceptance records, see [`tests/README.md`](tests/README.md), [`docs/M3验收.md`](docs/M3验收.md), and [`docs/PDFium移植验收.md`](docs/PDFium移植验收.md).

</details>

---

## Acknowledgements

`mdspdf` stands on the shoulders of outstanding open-source projects and public benchmarks:

- **[PDFium](https://pdfium.googlesource.com/pdfium/)** — Google's Chromium PDF engine powering accurate text, glyph metrics, vector paths, and page primitive extraction.
- **[kognitos/pdfium-static](https://github.com/kognitos/pdfium-static)** — Reproducible static PDFium builds across Windows, Linux, and macOS.
- **[opendataloader-pdf](https://github.com/opendataloader-project/opendataloader-pdf)** — Layout analysis architecture, reading order, and Markdown rendering reference ported into our pure Rust `opendataloader-rs` crate.
- **[veraPDF-wcag-algs](https://github.com/veraPDF/veraPDF-wcag-algs)** — Table border/grid reconstruction, borderless table clustering, and list detection algorithms ported into `opendataloader-rs`.
- **[qpdf](https://github.com/qpdf/qpdf)** — Industry-standard PDF structural engine statically linked for validation, page editing, optimization, AES-256 encryption/decryption, and image stream access.
- **[Pandoc](https://pandoc.org/)** — Universal document converter invoked on demand for DOCX/HTML/Markdown conversion and Word template styling.
- **[zlib](https://zlib.net/)**, **[libjpeg-turbo](https://github.com/libjpeg-turbo/libjpeg-turbo)**, and the **Rust** ecosystem.
- **Public PDF Evaluation Benchmarks**: [OmniDocBench](https://huggingface.co/datasets/opendatalab/OmniDocBench), [olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench), [ExtractBench](https://huggingface.co/datasets/llamaindex/ExtractBench), [READoc](https://github.com/icip-cas/READoc), [DocX-Bench](https://zenodo.org/records/22828089), and [office2pdf](https://github.com/developer0hye/office2pdf).

Complete third-party attributions, license texts, and NOTICE files are maintained in [`assets/licenses/THIRD_PARTY_NOTICES.md`](assets/licenses/THIRD_PARTY_NOTICES.md) and embedded directly in the binary (`mdspdf licenses`).

---

## License

`mdspdf` is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [LICENSE](LICENSE) for details.

Corresponding source archives (`mdspdf-<version>-source.tar.gz` and `pdfium-<version>-source.tar.xz`) are published alongside binary releases.

---

## Star History

<a href="https://www.star-history.com/#zhangp365/mdspdf&Date">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date&theme=dark" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
   <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=zhangp365/mdspdf&type=Date" />
 </picture>
</a>
