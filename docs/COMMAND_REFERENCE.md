# mdspdf Command Reference

[English](COMMAND_REFERENCE.md) | [简体中文](命令参考.md) · [Back to README](../README.md)

This document lists all commands, flags, conversion matrices, and conventions defined for `mdspdf`, replacing inline command tables in the README. Scope follows the [overall design proposal (Chinese)](mdspdf：面向%20Agent%20的%20PDF%20通用%20CLI（Rust%20胶水层%20MVP%20方案）.md), with current implementation status noted below.

Status: **Available** means implemented in the current CLI (`0.9.0` delivers all planned commands). Compatibility updates from blind Agent tests are recorded in the [M1 blind test report (Chinese)](test/M1-Agent盲测.md#针对盲测的命令修订) and the [full-command blind test report (Chinese)](test/全命令-Agent盲测.md#针对盲测的命令修订与变更).

On 2026-12-19, the full command set was re-tested on Windows across three models and three clients. Across 189 regular trials, **148 passed on the first command (78.3%)**, **184 passed within one help call**, and **188 passed final verification**. All nine missing-Pandoc trials recovered in the same session and produced verified DOCX files. [Method and results (Chinese)](test/全命令-Agent盲测-三模型复测.md)

## 1. Full Command List

| Command or Entry Point | Purpose | Status |
| --- | --- | --- |
| `mdspdf help [COMMAND]` | Show general or per-command help (equivalent to `--help` / `COMMAND --help`) | Available |
| `mdspdf --version` / `-V` | Print version, target triple, build commit, bundled engines, and minimum Pandoc version | Available |
| `mdspdf info in.pdf` | Show page count, PDF version, title, author, estimated tokens, outline, compact page profile, encryption, signatures, and suspected OCR pages | Available; supports `--pages`, `--outline`, `--deep`, and `--json` |
| `mdspdf search PATTERN PATH...` | Native full-text search (regex or literal) returning page numbers, section titles, and context; supports recursive directory search | Available; aliases `grep`, `find`; supports `--ignore-case`, `-F`, `-C`, `-m`, `--pages`, and `--json` |
| `mdspdf validate in.pdf` | Validate PDF structure | Available; alias `check` |
| `mdspdf convert INPUT -o OUTPUT` | Convert documents by extension or `-f/-t` | Available, see Section 4 |
| `mdspdf merge a.pdf b.pdf -o merged.pdf` | Merge multiple PDFs in input order | Available |
| `mdspdf extract in.pdf -o OUTPUT` | Route by extension or `-t`: select pages (PDF), extract text (TXT), write baseline (JSON), convert (Markdown, HTML, DOCX), or render pages (PNG, JPEG, WebP). Use `--format` for render format; `--images` / `--embedded` / `-t images` extracts embedded images | JSON `operation` reports the actual executed command |
| `mdspdf extract-pages in.pdf --pages 5,1-3,1 -o out.pdf` | Select, reorder, and duplicate pages | Available; alias `select` |
| `mdspdf split in.pdf -o parts/` | Split per page by default; supports `--output-dir` and `--per-page` / `--single-page` | Available |
| `mdspdf split in.pdf --every 5 -o parts/` | Split every N pages; remainder goes in the final part | Available; `--size`, `--pages-per-part`, `--pages-per-file`, `--chunk-size`, and `--parts-size` alias `--every` |
| `mdspdf rotate in.pdf --degrees 90 -o out.pdf` | Rotate PDF clockwise | Available; `--angle` aliases `--degrees`; limit pages with `--pages` |
| `mdspdf extract-text in.pdf -o out.txt` | Extract plain text with optional `--pages`; writes to stdout when output is omitted | Available |
| `mdspdf optimize in.pdf -o out.pdf` | Optimize PDF structure and report file size change | Available |
| `mdspdf encrypt in.pdf --owner-password-file owner.txt --password-file user.txt -o locked.pdf` | Encrypt PDF using password files | Available; `--user-password-file` aliases user password file |
| `mdspdf decrypt locked.pdf --password-file user.txt -o out.pdf` | Decrypt PDF using a valid user or owner password file | Available |
| `mdspdf extract-images in.pdf -o images/` | Extract embedded images from a PDF; supports `--output-dir` | Available |
| `mdspdf render in.pdf --pages 1-3 -o pages/` | Render PDF pages (or `--crop` regions) as PNG, JPEG, or WebP (default 200 DPI); alias `rasterize` | Supports `--crop`, `--json`, and `--force` |
| `mdspdf baseline in.pdf -o baseline.json` | Collect extraction output and timing baseline for acceptance testing | Available; also `mdspdf in.pdf baseline.json` |
| `mdspdf doctor --json` | Check bundled engines and system Pandoc; report PDF and conversion readiness | Available |
| `mdspdf licenses` | List project and bundled third-party copyright, license, and NOTICE entries | Available; alias `license`; supports `--summary` and `--json` |
| `mdspdf qpdf ARGS…` | Run allowed read-only `qpdf` checks, preserving standard streams and exit code | Available, see Section 6 |
| `mdspdf pandoc ARGS…` | Invoke system Pandoc for allowed local conversions and template actions | Available, see Section 6 |

Windows x64, Linux x86_64, Linux arm64, and macOS arm64 all ship with statically linked PDFium, `opendataloader-rs`, and `qpdf`. Acceptance records: [M3 Acceptance (Chinese)](plan/M3验收.md), [PDFium Port Acceptance (Chinese)](PDFium移植验收.md), and [M2 Acceptance (Chinese)](plan/M2验收.md).

## 2. Common Usage and Compatibility Rules

Prefer positional inputs with explicit `-o` output; add `--json` for automation.

```text
mdspdf info report.pdf
mdspdf report.pdf --json
mdspdf report.pdf -o report.md --json
mdspdf merge a.pdf b.pdf -o merged.pdf --json
mdspdf report.pdf --pages 5,1-3,1 -o excerpt.pdf --json
mdspdf split report.pdf -o pages/ --json
mdspdf split report.pdf --every 5 -o parts/ --json
mdspdf rotate report.pdf --degrees 90 -o rotated.pdf --json
mdspdf convert notes.md -o notes.docx --reference-doc style.docx --json
```

Additional forms accepted for compatibility with natural Agent command patterns:

```text
mdspdf select --input source.pdf --output selected.pdf --pages 5,1-3,1
mdspdf -i source.pdf -p 5,1-3,1 -o selected.pdf
mdspdf split source.pdf --size 5 --output parts
mdspdf split source.pdf --pages-per-part 5 --out parts
mdspdf select source.pdf selected.pdf --pages 5,1-3,1
mdspdf rotate source.pdf rotated.pdf --pages 2,4 --angle 90
mdspdf encrypt source.pdf locked.pdf --user-password-file user.txt --owner-password-file owner.txt
mdspdf decrypt locked.pdf unlocked.pdf --password-file user.txt
mdspdf optimize source.pdf optimized.pdf
mdspdf extract-text --pages 2-4 source.pdf out.txt
mdspdf source.pdf baseline.json
mdspdf check source.pdf
mdspdf license
mdspdf source.pdf report.md
mdspdf convert source.pdf report.md
mdspdf merge first.pdf second.pdf merged.pdf
mdspdf help merge
```

- `select` is equivalent to `extract-pages` (JSON `operation`: `extract-pages`); `check` is equivalent to `validate` (`validate`); `license` is equivalent to `licenses` (`licenses`). `extract` routes by output suffix, `-t`, or image flags and reports the routed command name in JSON. When targeting an extensionless directory, specify the target explicitly.
- `--out` aliases `-o` / `--output`. `--output-dir` is only accepted by directory-output commands (`split`, `extract-images`, `render`); single-file commands reject it and suggest `-o`. For `split`, `--pages-per-part`, `--size`, `--pages-per-file`, `--chunk-size`, and `--parts-size` alias `--every`; `--per-page` / `--single-page` act as boolean switches equivalent to `--every 1` (and conflict with `--every` values other than 1). For `rotate`, `--angle` aliases `--degrees`. For `encrypt`, `--user-password-file` aliases `--password-file` (cannot be combined, and `--user-password-file` is only valid for `encrypt`).
- `-i` / `--input FILE` can be repeated and mixed with positional inputs; `merge` preserves actual command-line order. Values passed via named input flags are always treated as inputs, never inferred as outputs.
- Trailing positional output for conversion applies only with two known-format paths, no `-o`, and no explicit command other than `convert`. Two PDFs are not treated as a conversion. Format conflict checks, overwrite refusal, and same-file guards still apply.
- All explicit single-input writer commands (`extract`, `extract-pages` / `select`, `split`, `rotate`, `optimize`, `encrypt`, `decrypt`, `extract-text`, `extract-images`, `render`, `baseline`) accept a second positional path as output (including `-i source.pdf out.pdf`). Inference applies only when no output flag is given and the last argument is positional. Overwrite refusal, same-file guards, existing-directory refusal, extension validation, and signature pre-flight checks still apply.
- Trailing positional output for `merge` applies only with at least three PDF paths, no `-o/-f/-t`, no explicit command other than `merge`, and a trailing path confirmed not to exist. If the last PDF exists or its status cannot be verified, it stays an input and `-o` is required; `--force` does not override this rule.
- `help`, `help COMMAND`, `--help`, and `COMMAND --help` all display help text. Unknown help topics return an argument error. Help and version always output plain text.
- An unknown extensionless subcommand word before `--` reports an unknown subcommand error with available commands or validated retry suggestions instead of a multi-input error.

### Routing Order

Explicit subcommands and aliases are recognized first, then flags and trailing output shorthands, followed by:

| Condition | Operation |
| --- | --- |
| Explicit subcommand given | Use that command; never fall back on invalid flags |
| Both `-f` and `-t` given | Single-input `convert` |
| Single PDF, no output/format/pages | `info` |
| Single PDF with `--pages` and PDF output, no explicit format | `extract-pages` |
| Multiple PDF inputs, PDF target | `merge` in input order |
| Other multi-input combinations | Exit `2`; convert non-PDF documents one at a time |
| Single input with known source and target formats | `convert` per conversion matrix |
| Missing input or indeterminate format | Exit `2` with missing-argument hint |

File extensions are case-insensitive; conflicts between known extensions and explicit formats exit `2`. Use `-f` / `-t` for extensionless or unknown extensions. `.md` / `.gfm` default to GFM; `-t markdown` explicitly requests Pandoc Markdown.

Everything after `--` is treated as a file path, including names matching subcommands or starting with `-`. `-o -` carries no extension, so conversions must specify `-t`; explicit PDF rewriters infer PDF output from the action.

## 3. Built-in Command Flags

| Flag | Purpose and Scope | Status |
| --- | --- | --- |
| Positional input / `-i, --input FILE` / `-` | Single input (`-` reads a PDF from stdin); `merge` accepts multiple inputs in order; `search` accepts `<PATTERN> <PATH...>` (supports recursive directories) | Available |
| `-o, --output, --out PATH` / `--output-dir DIR` | Single file or directory. Commands supporting stdout accept `-`. `split`, `extract-images`, and `render` accept `--output-dir` | Inspection, help, version, `doctor`, and `licenses` reject output paths |
| `-f, --from FORMAT` | Source format for conversion | Available |
| `-t, --to FORMAT` | Target format for conversion (`extract` also accepts `-t txt` / `-t plain` to write text to stdout) | Available |
| `-p, --pages, --page SPEC` | For PDF inspection, search, conversion, selection, plain text, image extraction, page rendering, and rotation; supports `all` | `extract-pages` / `select` preserves order and duplicates; other commands deduplicate as a set |
| `--outline` / `--deep` | `info` only; `--outline` prints a focused outline tree, `--deep` forces a full-page deep inspection on large documents | Available |
| `--ignore-case` / `-F, --fixed-strings` / `-C, --context N` / `-m, --max-matches N` | `search` / `grep` / `find` only; defaults to 1 context line and 50 max matches | Available |
| `--crop x,y,w,h` | `render` only; crops a region using `0..1` normalized ratios, `0%..100%`, or `pt` coordinates | Available |
| `--max-chars N` / `--max-tokens N` | Budget guard for PDF → Markdown/TXT and `extract-text`; truncates cleanly at page boundaries with continuation hints and `next_command` | Available; mutually exclusive, unbounded by default |
| `--visual-hints` | PDF → Markdown only; inserts standard HTML comments on scanned, dense-math, outlined-text, or encoding-anomaly page boundaries suggesting `mdspdf render` | Off by default |
| `--every N` / `--size N` / `--pages-per-part N` / `--pages-per-file N` / `--chunk-size N` / `--parts-size N` / `--per-page` / `--single-page` | Pages per part or per-page switch for `split`; defaults to 1, `N > 0` | Available |
| `--degrees 90/180/270` / `--angle 90/180/270` | Clockwise rotation angle for `rotate` | Available; rotates all pages when `--pages` is omitted |
| `--docx-template auto/default/zh` | Built-in template selection for PDF → DOCX (default `auto`); user `--reference-doc` takes priority | Available |
| `--reference-doc FILE` | Word reference style file for DOCX output | Available via compatible Pandoc path |
| `--resource-path PATH` | Resource search path (images, etc.) for conversion | Available via Pandoc path |
| `--json` | Emit a single structured JSON report on stdout and diagnostics on stderr; valid before or after built-in subcommands | Available; help/version emit text, `licenses` supports both, advanced pass-throughs do not emit unified JSON |
| `--force` | Overwrite a single-file target, or atomically replace a render directory containing only `page-NNNN` images | Inputs and split directories remain protected |
| `--ignore-signatures` | Explicitly allow rewriting PDFs with filled signatures (`merge`, `extract-pages`, `split`, `rotate`, `optimize`, `encrypt`, `decrypt`) | Available; all PDF writers share signature pre-flight |
| `--no-images` | Skip image extraction during PDF conversion; do not create asset directories or embed links | Available; PDF-input `convert` only |
| `--allow-partial` | Write readable content to the target file and skip undeliverable OCR pages | `extract-text` exits `0` on skipped pages; PDF `convert` exits `7` |
| `--page-markers` | Explicitly insert page markers for `extract-text` or PDF → Markdown; Markdown image links also gain short alt text | Off by default |
| `--timeout-seconds N` | Overall task timeout in seconds (default 60, range 1–86400) | Available; place before advanced pass-through subcommands |
| `-h, --help` | Show help | Available |
| `-V, --version` | Show version | Available |
| `--summary` | `licenses` only: print project license, major bundled component versions/licenses, and full NOTICE path | Available |
| `--password-file FILE` | Read PDF open password from file; also used as user password for `encrypt` | Available |
| `--user-password-file FILE` | `encrypt` only; aliases `--password-file` (cannot be combined) | Available |
| `--owner-password-file FILE` | Read owner password from file for `encrypt`; defaults to user password when omitted | Available |

When encrypting or decrypting, pass password file paths directly to `mdspdf`. Do not read password files yourself or place plaintext passwords on the command line.

Password files must be UTF-8, up to 1 KiB. At most one trailing newline (`LF` or `CRLF`) is stripped; other whitespace is preserved, and `NUL` is rejected. Password contents are never written to CLI args or structured logs. `encrypt` requires at least one password file: owner-only leaves the open password empty; user-only reuses the user password as the owner password. Already-encrypted inputs must be decrypted before re-encrypting (duplicate `encrypt` exits `2`). Encryption always uses AES-256 / R6. Single-input `extract-pages`, `split`, `rotate`, and `optimize` preserve encryption; `merge` drops encryption and emits `encryption_not_preserved`. Decrypting an unencrypted file writes a copy and emits `input_not_encrypted`. Owner-password-only PDFs can be read without an open password; decryption accepts either a valid user or owner password supported by the bundled engine.

## 4. Document Conversion Matrix

This matrix applies to `convert` and its shorthands. Allowed scope for the `pandoc` pass-through entry point is listed in Section 6.

| Source → Target | MD / GFM | TXT / plain | DOCX | HTML | PDF |
| --- | --- | --- | --- | --- | --- |
| PDF | **Available**: built-in engine outputs GFM (file output extracts bitmaps and vector charts to `<stem>_assets/` inline in reading order); `-t markdown` requires Pandoc | **Available**: built-in engine | **Available**: built-in extraction + image/chart embedding via Pandoc | **Available**: built-in extraction + image/chart embedding via Pandoc | Not supported as conversion; use `merge` / `extract-pages` |
| MD / GFM | **Available**: Pandoc (dialect conversion) | **Available**: Pandoc | **Available**: Pandoc | **Available**: Pandoc | Not supported |
| DOCX | **Available**: Pandoc | **Available**: Pandoc | Same-format conversion disallowed | **Available**: Pandoc | Not supported |
| HTML | **Available**: Pandoc | **Available**: Pandoc | **Available**: Pandoc | Same-format conversion disallowed | Not supported |

`TXT` is target-only. Recognized format names are `pdf`, `md` / `gfm`, `markdown`, `txt` / `plain`, `docx`, and `html`; recognizing a name does not imply every pair is supported. Unsupported pairs (e.g., DOCX → PDF) and same-format conversions exit `2` with `unsupported_format`. Markdown only converts between `gfm` and `markdown` dialects.

```text
mdspdf convert report.pdf -o report.md
mdspdf convert report.pdf -t markdown -o report.md
mdspdf convert report.pdf -o report.html
mdspdf convert notes.md -o notes.docx
mdspdf convert notes.md -o notes.docx --reference-doc style.docx
mdspdf convert report.pdf -t gfm
```

The last command writes text to stdout and cannot be combined with `--json`. Default PDF → GFM / TXT, PDF inspection, rewriting, and embedded image extraction need no external Pandoc. PDF → Markdown / HTML / DOCX and conversions among MD, DOCX, and HTML require Pandoc 3.10+.

Simple tables are emitted as GFM pipe tables; complex tables with merged cells or multi-block cells use compact inline HTML `<table>`. When writing PDF → GFM / Markdown to a file, visible bitmaps and rasterized vector charts are saved into a sibling `<stem>_assets/` directory and referenced inline in reading order (no directory is created when there are no valid images, and no images are exported when writing to stdout). Vector charts appear in Markdown as `![caption](...)` with detected captions in alt text. PDF → DOCX / HTML embeds images in reading order via Pandoc, with PDF → DOCX bridging Pandoc AST to preserve merged spans (`gridSpan` / `vMerge`). Decorative images smaller than 16 px or 12 pt, overlapping duplicate layers, and repeated header/footer/corner logos are filtered out by default. `--reference-doc` overrides `--docx-template auto|default|zh` (default `auto`, selecting the Chinese template when CJK characters reach 20% of extracted text). Both built-in templates are A4 with SimSun body and SimHei headings (fonts are not embedded). DOCX / HTML → Markdown / TXT omits images by default, keeping alt text and reporting the count via `images_not_extracted`. HTML outputs are standalone, resource-embedded documents.

## 5. Page Ranges, Signatures, and Output Rules

Pages are 1-indexed and support `N`, `N-M`, `N-`, `-N`, `odd`, `even`, `last`, and `all`, comma-separated. Ranges are inclusive; write leading-dash ranges as `--pages=-3` (first 3 pages). Zero, reversed ranges, out-of-bounds pages, and empty selections return an argument error without writing outputs.

- `extract-pages` / `select` preserves sequence and duplicates: `5,1-3,1` outputs `5,1,2,3,1`.
- PDF content conversion deduplicates as a set: the same spec extracts `1,2,3,5` in source order. Plain text, image extraction, and targeted rotation follow the same set rule.
- `split` defaults to 1 page per part (`--per-page` / `--single-page`). On a 12-page PDF, `--every 5` (or its aliases) produces 5-, 5-, and 2-page PDFs.

`info` prints title, author, estimated tokens, and an outline summary by default; `--json` adds full metadata, `outline`, compact `page_profile`, `visual_fallbacks`, engine versions, and warnings. PDF parsing filters tiny fonts, out-of-page text, invisible render modes, and low-contrast hidden text by default; when filtered suspicious hidden text reaches the per-page threshold, `warnings` reports `hidden_text_filtered` (with page numbers, character counts, and reasons only—never echoing hidden text) to guard against indirect prompt injection. OCR pages are pages judged unreadable by the built-in engine (not strictly equivalent to physical scans). `--json` also reports `visual_only_pages` for image- or chart-heavy normal visual pages.

All PDF rewrite commands reuse the same input snapshot for signature pre-flight and rewriting. Filled signatures trigger `signed_pdf`; explain to the user that signatures may be invalidated and only pass `--ignore-signatures` if they confirm. Proceeding still emits `signatures_may_be_invalidated`. Blank signature fields pass. Checks are structural only, not cryptographic certificate or digest verification.

Overwrites are refused by default. Outputs cannot resolve to the same file as inputs (including hard links and symlinks). `split` and `extract-images` require a new directory. `render --force` can replace image files or replace a render directory containing only `page-NNNN` images. Limits: 10,000 files and 1 GiB total per directory, 1 GiB per single file. Outputs are validated while staged and committed atomically.

OCR detection classifies each selected page first, then evaluates the selected range at the document level. If visible-text pages make up at least 50% of non-empty pages, with at least 3 such pages and at least 500 effective native characters, the document is treated as `BornDigital`. File-based Markdown, DOCX, and HTML may inline visual-only pages (covers, illustrations, charts), listing them in `visual_only_pages` and reporting inline/omitted status via warnings.

When readable text pages exist in the selected range, file-based Markdown, DOCX, and HTML embed full-page images for OCR-needed pages in source order by default (preferring the original image for single-image pages, otherwise rendering the full page). Inlined pages are included in `processed_pages` and `pages_needing_ocr` with the `ocr_pages_embedded` warning. Returns `0` when all pages are deliverable.

Undeliverable OCR pages exit `4` by default. If readable text remains, `--allow-partial -o FILE` allows skipping them: `extract-text` exits `0` with a `partial_extraction` warning and `skipped_pages`, while PDF `convert` exits `7`. OCR errors that produce no output exit `4`.

### Page Rendering and Indexing

```text
mdspdf render report.pdf --pages 16,19-20 --dpi 300 -o pages/ --json
mdspdf extract report.pdf --page 16 -o page16.jpeg --json
mdspdf extract report.pdf --pages 16,19-20 --format png -o pages/
mdspdf extract report.pdf --images -o embedded/
mdspdf extract-text report.pdf -o report.txt --allow-partial --json
mdspdf convert report.pdf -o report.md --json
```

`render` deduplicates pages in source order and renders all pages when `--pages` is omitted. Use an image extension for single-page file output. Both `render` and `extract` accept `--format png/jpg/jpeg/webp`; `extract -t` accepts the same four values. Extensions must match the explicit format. Directory files are named `page-0016.png` (JPEG uses `.jpg`). DPI range is 72–600 (default 200), max edge 8,192 px, max 40M total pixels. JSON `pages` lists source page numbers, committed paths, pixel dimensions, and byte sizes.

`extract --images`, `extract --embedded`, and `extract -t images` all extract embedded bitmaps to a directory.

`extract-text --json` reports 1-indexed inclusive physical line numbers and UTF-8 byte columns per source page in `pages` (form feed `\f` does not advance line numbers, so adjacent pages may share a line). Blank and skipped OCR pages have no ranges. `--page-markers` inserts `=== Page N ===` before each delivered page.

PDF-to-Markdown `--json` provides `index.pages`, `index.headings`, and `index.tables` with 1-indexed inclusive line numbers. Cross-page tables record subsequent rows in `continuation`; non-contiguous pages list segments in `ranges`. `--page-markers` writes `<!-- page: N -->` at block boundaries without splitting cross-page tables. `images.items` records source page, committed path, kind, and detected caption.

## 6. Advanced Pass-Through Entry Points

### Read-Only `qpdf` Inspection

```text
mdspdf qpdf --show-npages report.pdf
mdspdf qpdf --check report.pdf
mdspdf qpdf --show-pages --with-images report.pdf
mdspdf qpdf --show-object=1,0 report.pdf
mdspdf help qpdf
```

Allowed flags: `--show-npages`, `--check`, `--show-pages`, `--show-encryption`, `--check-linearization`, `--is-encrypted`, `--requires-password`, `--show-object=N[,G]`, and `--with-images` (with `--show-pages`). Accepts a single input; PDF write flags are disallowed. `qpdf` is statically bundled.

### Local Pandoc Conversion

```text
mdspdf pandoc notes.md -o notes.docx
mdspdf pandoc --defaults=book.yaml
mdspdf pandoc -o style.docx --print-default-data-file=reference.docx
mdspdf --timeout-seconds 30 pandoc notes.md -o notes.docx
mdspdf help pandoc
```

| Group | Allowed Flags |
| --- | --- |
| Input, output, format | Local positional inputs and stdin, `-o` / `--output`, `-f` / `--from`, `-t` / `--to` |
| Config and resources | `-d` / `--defaults`, `--reference-doc`, `--template`, `--resource-path` |
| Structure | `-s` / `--standalone`, `--toc` / `--table-of-contents`, `-N` / `--number-sections` |
| Metadata and layout | `-M` / `--metadata`, `-V` / `--variable`, `--wrap`, `--columns`, `--highlight-style` |
| Template and info | `--print-default-data-file=reference.docx`, `--version`, `-h` / `--help` |

Allowed readers/writers: `gfm`, `markdown`, `markdown_strict`, `markdown_phpextra`, `markdown_mmd`, `commonmark`, `commonmark_x`, `plain`, `docx`, `html`, `html5`, and their built-in dialect extensions.

Allowed single-level `defaults` keys: `input-files`, `output-file`, `from`, `to`, `reader`, `writer`, `reference-doc`, `template`, `resource-path`, `standalone`, `toc`, `table-of-contents`, `number-sections`, `metadata`, `variables`, `wrap`, `columns`, `highlight-style`. `${.}` resolves to the defaults file directory.

Filters, custom readers/writers, nested configs, remote inputs, and PDF outputs are blocked and return `unsupported_option`. These pass-throughs preserve engine standard streams and exit codes; unified JSON, overwrite guards, and atomic commits apply to built-in commands only. Place `--timeout-seconds` before the subcommand and engine flags after it.

## 7. JSON, Standard Streams, and Error Recovery

Built-in command JSON reports include `schema_version`, `status`, `operation`, and `outputs`, plus operation-specific page, engine, metadata, and warning fields. On failure, inspect `error.code` and `error.message`; `suggestions` provides validated command arrays including the program name. No fabricated suggestions are emitted for unsupported requests.

`--json` writes exclusively to stdout and diagnostics to stderr. Conversion and text extraction with `--json` require an output path; `--json` cannot be combined with `-o -`. `-o -` emits a single artifact; binary outputs (PDF, DOCX, etc.) must be piped or redirected, otherwise `binary_stdout_requires_redirect` is returned. Directory outputs like `split` cannot write to stdout.

Windows files and pipes carry raw bytes; redirected help and diagnostics use UTF-8. PowerShell binary redirection requires 7.4+; on older versions use `-o FILE`.

| Exit Code | Meaning and Common Codes | Action |
| :---: | --- | --- |
| `0` | Success (`status=ok`), possibly with warnings | Inspect outputs and warnings |
| `1` | Internal error or caught panic (`internal_error`) | Preserve diagnostics and report a bug |
| `2` | Argument, format, path, overwrite, or signature guard (`invalid_arguments`, `unsupported_option`, `unsupported_format`, `path_unreachable`, `output_exists`, `signed_pdf`, etc.) | Fix flags per error/suggestions or confirm with user |
| `3` | Corrupted input or password error (`invalid_input`, `invalid_pdf`, `password_required`, `invalid_password`) | Replace file or provide a valid `--password-file` |
| `4` | `needs_ocr` (no output committed) | Select readable pages, retry with `--allow-partial`, or inform user |
| `5` | `engine_failed` / `output_write_failed` | Follow execution diagnostics |
| `6` | `resource_limit` (timeout or size cap) | Narrow scope or raise `--timeout-seconds` |
| `7` | Partial PDF conversion (`status=partial`) | Inspect `skipped_pages` |
| `8` | `dependency_missing` / `dependency_incompatible` | Install or upgrade Pandoc and retry |
| `130` | Interrupted (`interrupted`) | Temp files are cleaned up after `SIGINT` / `Ctrl+C` / `Ctrl+Break` |

The table above applies to built-in commands. Pass-through entry points preserve the engine's exit code on normal completion; argument, dependency, spawn, and timeout errors are reported by `mdspdf`.

### Missing Pandoc and Recovery

Dependency errors include `dependency.name`, `minimum_version`, `found_version`, and `install_url`, with empty `outputs` and `suggestions` keeping the original call to retry after installation. Minimum version is `3.10`.

```text
# Windows
winget install --source winget --exact --id JohnMacFarlane.Pandoc

# macOS arm64 (or install official pandoc-3.10-arm64-macOS.pkg)
brew install pandoc

# Verify version
pandoc --version
```

On Windows, use the command above or the official installer; on macOS, use Homebrew or the official arm64 installer (GUI Agent hosts must include `/opt/homebrew/bin` in `PATH`); on Linux, use a compatible distro or official package. See the [Pandoc Installing Guide](https://pandoc.org/installing.html). Retry the original command once `PATH` finds a compatible version in the same environment.

## 8. Out of Scope for v1

Future directions mentioned in the overall design include text watermarks, image-to-PDF, form editing, bookmarks, attachments, cryptographic signature verification, high-fidelity reconstruction, and cloud OCR. Cloud OCR is a separate project requiring explicit user authorization before uploading files.

## 9. M2 Report Fields

| Operation | Fields |
| --- | --- |
| PDF rewrite | `output_encrypted`; `rotate` adds `degrees` and `rotated_pages` |
| `optimize` | `input_bytes`, `output_bytes`, `saved_bytes` (may be negative); emits `no_size_reduction` when size does not shrink |
| `encrypt` / `decrypt` | `encryption: {algorithm, user_password}` / `was_encrypted` |
| `extract-text` / PDF → TXT | `processed_pages`, `skipped_pages`; pages separated by `\f`, table rows (including GFM and inline HTML merged tables) converted to tab-separated |
| `extract-images` | `images`, `skipped_images`, `output_directory`; each image includes filename, all source pages, and dimensions |
| PDF → DOCX | `images: {embedded, occurrences, skipped}`, `template`, processed pages, and skipped pages |

Images are named by first source page (e.g., `p0003-01.png`). JPEG streams are exported as-is after stripping outer generic filters; images with an `SMask` are decoded to PNG with alpha compositing attempted. Gray, RGB, ICCBased, Indexed, and CMYK pixels are exported as PNG (CMYK uses approximate conversion with a warning). Matching-size 8-bit grayscale SMasks composite alpha; unsupported masks emit warnings. JPX, JBIG2, CCITT, ImageMask, Lab, and images exceeding 200M pixels are skipped with the command still exiting `0`. When no images are present, an empty directory is committed with `no_images`. High-fidelity image position and layout reconstruction are outside M2 scope.
