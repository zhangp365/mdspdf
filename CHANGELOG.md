# Changelog

**English** | [简体中文](CHANGELOG_ZH.md) · [Back to README](README.md)

## 0.9.8 · 2027-01-01

- **Higher table extraction accuracy and cross-page merging.** Add captioned ruled-table and alternating shaded-column detection, cross-page continuation merging with row-label preservation, multi-level header and coarse-row record subdivision, and stronger diagram/dual-axis chart guards while preventing false splits on wrapped-prose tables.
- **Improved text fidelity, spacing, and math scripts.** Recover tight-justified and `f`-overhang word spaces without mid-word ALL-CAPS splits, restore `ActualText` and out-of-order inline sub/superscripts, filter invisible OCR spans per span, dehyphenate compound wraps, and improve multi-column reading order, code-fence filtering, and footnote separation.
- **Faster image export and updated licensing.** Parallelize image encoding with SIMD JPEG and fast PNG output; relicense to Apache-2.0 with file-level MPL-2.0 notices and clean-room DOCX templates.
- **CI, fuzzing, and regression hardening.** Add manual npm staging and clearer expired-publisher diagnostics, fix Windows fuzz execution and license verification, and expand automated regression coverage across 675-PDF benchmarks and the 20-PDF table acceptance corpus.

## [0.9.7](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.7) · 2026-12-28

- **More reliable figure and text layout.** Unify page feature computation and region arbitration, and complete figure merging and caption binding before reading-order sorting to reduce lost headings, swallowed prose, and multi-column ordering errors.
- **More complete table and text extraction.** Improve table column mapping, headers, wrapping, and structured grids; recover misclassified headings and prose; preserve wrapped footnotes containing URLs; and reduce false detections from monospace prose, tables of contents, margin line numbers, and stamps.
- **Search and image rendering fixes.** Match phrases across wrapped lines, improve OCR heading noise filtering, use post-rotation crop coordinates, render image annotations, and improve transparent dark diagram output.
- **Release and test tooling improvements.** Automatically stage npm release packages, extract version-specific changelog entries for release notes, and update fuzz targets, layout probes, and console acceptance checks for current interfaces.

[Full commit diff since 0.9.6](https://github.com/zhangp365/mdspdf/compare/v0.9.6...v0.9.7)

## [0.9.6](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.6) · 2026-12-25

- **Full-text search, outlines, and AI Agent workflows.** Add native `search` (`grep`/`find`) with regex/literal matching, `-i`/`--ignore-case`, context lines, section attribution, and directory traversal; expand `info` with `--outline`, `--deep`, token estimates, and page profiles; add `--max-tokens`/`--max-chars` page-boundary truncation, `--visual-hints`, `stdin` (`-`) input, and hidden/low-contrast text prompt-injection filtering with `hidden_text_filtered` warnings.
- **More flexible page rendering.** Add `--crop` (fractions, percentages, or points) and `--rotate 90|180|270`, lower default render DPI from 200 to 150 for VLM token efficiency, support direct single-page file output (`-o page.png`), auto-create parent directories, and merge non-conflicting output directories.
- **Watermark stripping and higher extraction accuracy.** Automatically strip structured and visual watermarks (with `--keep-watermarks` opt-out); improve rasterized table recovery, cross-page table/pseudocode merging, borderless glossary tables, figure/caption association, multi-column reading order, fullwidth ASCII normalization, and Adobe Symbol / Founder PUA mappings.
- **Linux ARM64 releases, npm packaging, and docs.** Add `aarch64-unknown-linux-gnu` release builds, `@mdspdf/cli` npm prebuilt package assembly (`xtask/npm_pack.py`), hardened Windows job termination, and split bilingual command reference and changelog documentation.

[Full commit diff since 0.9.5](https://github.com/zhangp365/mdspdf/compare/v0.9.5...v0.9.6)

## [0.9.5](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.5)

- **Page rendering and extraction indexes.** Render selected PDF pages as PNG, JPEG, or WebP, and emit structured content indexes (pages, headings, tables, images) during extraction.
- **Improved table captions and image export.** Reduce false positives where body text is mistaken for table captions, and accept more common option forms for image export commands.
- **Hardened PDF worker isolation.** Restrict worker process privileges, improve cleanup on abnormal exit, and add malformed-PDF regression tests and fuzzing harnesses.
- **Smaller release binaries.** Strip debug symbols and unused native code from release executables.

[Full commit diff since 0.9.4](https://github.com/zhangp365/mdspdf/compare/v0.9.4...v0.9.5)

## [0.9.4](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.4) · 2026-12-19

- **Form field and annotation extraction.** Extract AcroForm control values (text inputs, dropdowns, checkboxes, radio buttons, etc.) and text annotations, automatically flattening stamp and free-text annotations so annotation-only pages are not dropped or misclassified as blank.
- **Major reductions in garbled text and OCR false positives.** Fix Type1 CFF font `needs_ocr` false positives, checkbox glyphs (`☑`/`☐`), pseudo-bold math and fraction bars, CID-shifted characters, cross-paragraph ligatures, and Symbol/TeX encodings; strip control characters and stray PUA glyphs.
- **Vector drawing protection and cleaner tables/images.** Add layout circuit breakers for dense vector/CAD drawings to prevent missing text and timeouts; add `--no-images` to `convert`, skip decorative header/footer bars and repeated corner logos by default, and improve financial and compact GFM tables.
- **Unified English CLI and better discoverability.** Standardize all help text, errors, warnings, and JSON messages in English; add `extract` auto-routing, `split`/`extract-images` aliases, targeted diagnostics, and `licenses --summary`.

[Full commit diff since 0.9.3](https://github.com/zhangp365/mdspdf/compare/v0.9.3...v0.9.4)

## [0.9.3](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.3) · 2026-12-18

- **Preserve more images and vector charts.** Keep embedded bitmaps and rasterize vector charts during PDF → Markdown, DOCX, and HTML conversion; Markdown outputs reference a sibling `<stem>_assets` directory.
- **Better complex table reconstruction.** Improve rotated tables, multi-level headers, merged cells, and intra-cell line breaks, while reducing false table detection on charts and body text.
- **Distinguish visual-only pages from OCR pages.** On text-dominant PDFs, image-enabled conversions embed full-page images for occasional scanned pages while reporting which pages still need OCR.
- **Cleaner body layout.** Reduce accidental merging of table-of-contents entries and prevent repeated headers/footers from leaking into body text.
- **Faster image export.** Deduplicate repeated images, export eligible JPEGs losslessly as-is, and encode PNGs in parallel across multi-page documents.
- **Pre-merge release checks.** GitHub Actions validates Windows, Linux, and macOS builds, tests, and release bundles on pull requests.

[Full commit diff since 0.9.2](https://github.com/zhangp365/mdspdf/compare/v0.9.2...v0.9.3)

## [0.9.2](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.2) · 2026-12-12

- **Recognize more partially bordered tables.** Reconstruct tables using single horizontal rules, sparse vertical lines, shaded headers, or lines drawn inside background images.
- **Better dense table splitting and merging.** Reduce accidental merging of adjacent columns, preserve row spans and multi-line cells, and separate adjacent tables on the same page.
- **Improved text extraction.** Fix extraction on rotated pages and mirrored text, reduce false positives on tables of contents and headers/footers, and preserve original numeric formatting.
- **Fewer OCR false positives.** Distinguish blank pages, readable decorative-glyph pages, and true scanned pages, and verify partial extraction on real mixed scanned documents.

[Full commit diff since 0.9.1](https://github.com/zhangp365/mdspdf/compare/v0.9.1...v0.9.2)

## [0.9.1](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.1) · 2026-12-05

- **Broader table recognition.** Improve borderless tables, dense numeric tables, single-column tables, and text-heavy comparison tables, while reducing false table matches on TOCs and prose.
- **Improved Markdown layout.** Detect headers/footers on single-page PDFs, preserve footnotes where possible, refine sidebar reading order, and improve special-character escaping.
- **Richer OCR signals.** Flag pages containing only vector-outlined glyphs without extractable text, and indicate when text originates from an embedded OCR layer.
- **Unified release versioning.** Align GitHub tags, binary archive names, and source bundle versions.

[Full commit diff since 0.9.0](https://github.com/zhangp365/mdspdf/compare/v0.9.0...v0.9.1)

## [0.9.0](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.0) · 2026-12-04

- **Initial three-platform preview release.** Single-binary builds for Windows x64, Linux x86_64, and macOS Apple Silicon bundling PDFium, qpdf, and the pure-Rust layout engine.
- **PDF extraction and conversion.** Extract Markdown, plain text, and embedded images with multi-column reading order and table reconstruction, plus Word/HTML conversion via Pandoc.
- **Core PDF manipulation.** Merge, split, select/reorder pages, rotate, validate, optimize, and AES-256 encrypt/decrypt.
- **Structured output and OCR signals.** Provide `--json` reports and `--allow-partial` delivery on mixed scanned documents with `pages_needing_ocr` reporting.
