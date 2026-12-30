# mdspdf 第三方版权、许可与 NOTICE 汇总

`mdspdf` 主项目采用 **Apache License 2.0 (`Apache-2.0`)**，其中 `ports/opendataloader-rs` 内源自 `veraPDF-wcag-algs` 的若干文件采用文件级弱 Copyleft 许可 **Mozilla Public License 2.0 (`MPL-2.0`)**，完整发行件许可表达式为 **`Apache-2.0 AND MPL-2.0`**。许可全文见仓库根目录 [LICENSE](../../LICENSE)（Apache-2.0）与 [LICENSE-MPL-2.0](../../LICENSE-MPL-2.0)（MPL-2.0）。

本目录（`assets/licenses/`）汇总单文件发行件直接包含或基于其移植的全部第三方组件声明、原始许可文本与修改记录，并由同目录 [manifest.json](manifest.json) 锁定文件列表、版本与 SHA-256，已由 `mdspdf licenses` 直接内嵌打包与输出。

## 1. 静态链接的 PDFium 与其内置依赖

`mdspdf` 静态链接固定版本 PDFium（禁用 V8、XFA、PartitionAlloc），归档来源与 SHA-256 锁定于根目录 `engines.lock`。

| 组件 | 版本 / 来源 | 许可证 | 声明文件 |
| --- | --- | --- | --- |
| PDFium | `149.0.7809.0`（`chromium/7809`） | BSD-3-Clause AND Apache-2.0 | `pdfium/licenses/pdfium.txt` |
| kognitos/pdfium-static | 提交 `63cd306f` | MIT | `pdfium/LICENSE` |
| Abseil | 随 PDFium 静态归档 | Apache-2.0 | `pdfium/licenses/abseil.txt` |
| Anti-Grain Geometry (AGG) | 2.3（随 PDFium 静态归档） | Permissive (AGG 2.3) | `pdfium/licenses/agg23.txt` |
| fast_float | 随 PDFium 静态归档 | MIT | `pdfium/licenses/fast_float.txt` |
| FreeType | 随 PDFium 静态归档 | FTL | `pdfium/licenses/freetype.txt` |
| ICU (Unicode) | 随 PDFium 静态归档 | Unicode-3.0 | `pdfium/licenses/icu.txt` |
| Little CMS (lcms2) | 随 PDFium 静态归档 | MIT | `pdfium/licenses/lcms.txt` |
| libjpeg-turbo (PDFium 内置) | 随 PDFium 静态归档 | IJG AND BSD-3-Clause | `pdfium/licenses/libjpeg_turbo.md`, `pdfium/licenses/libjpeg_turbo.ijg` |
| OpenJPEG | 随 PDFium 静态归档 | BSD-2-Clause | `pdfium/licenses/libopenjpeg.txt` |
| libpng | 随 PDFium 静态归档 | libpng-2.0 | `pdfium/licenses/libpng.txt` |
| libtiff | 随 PDFium 静态归档 | libtiff | `pdfium/licenses/libtiff.txt` |
| LLVM libc / libc++ / libc++abi | 随 PDFium 静态归档（Linux 含静态 `libc++.a`、`libc++abi.a`） | Apache-2.0 WITH LLVM-exception | `pdfium/licenses/llvm-libc.txt` |
| simdutf | 随 PDFium 静态归档 | MIT / Apache-2.0 | `pdfium/licenses/simdutf.txt` |
| zlib (PDFium 内置) | 随 PDFium 静态归档 | Zlib | `pdfium/licenses/zlib.txt` |

**Linux C++ ABI 符号隔离说明**：在 Linux `x86_64` 静态链接中，构建脚本 `xtask/pdfium_native.py` 仅使用固定 Rust 工具链的 `llvm-nm` 与 `rust-objcopy` 为 PDFium 附带 `libc++.a` / `libc++abi.a` 的全局符号统一加 `mdspdf_pdfium_` 前缀，避免与 `qpdf` 静态链接的 `libstdc++` 冲突，不修改任何函数实现；每次构建留存 `symbol-renames.txt` 与 `mdspdf-patches.json`。

## 2. 静态链接的原生 PDF 处理与压缩库

由 `xtask/native.py` 从固定源码归档静态编译，锁定版本与构建参数见根目录 `engines.lock`。

| 组件 | 版本 | 许可证 | 声明文件 |
| --- | --- | --- | --- |
| qpdf | `12.4.2` | Apache-2.0（含 Public Domain Rijndael 与 MIT sphlib） | `native/qpdf-LICENSE.txt`, `native/qpdf-NOTICE.md` |
| zlib | `1.3.1` | Zlib | `native/zlib-LICENSE`, `native/zlib-README` |
| libjpeg-turbo | `3.1.2` | IJG AND BSD-3-Clause | `native/jpeg-LICENSE.md`, `native/jpeg-README.ijg` |

**libjpeg-turbo 符号隔离修改说明**：为避免与 PDFium 内置 Chromium JPEG 的内部数据表符号冲突，构建侧在编译本项目 `libjpeg-turbo` 源码时将 `jpeg_natural_order` 与 `jpeg_nbits_table` 重命名为 `mdspdf_qpdf_jpeg_natural_order` 与 `mdspdf_qpdf_jpeg_nbits_table`（见 `engines.lock` 与 `xtask/native.py`），不改变解码逻辑。

## 3. 版面引擎算法移植上游

纯 Rust 版面分析引擎位于 `ports/opendataloader-rs/`（对外部 Rust crate 零依赖），详细说明见 [ports/opendataloader-rs/THIRD_PARTY_NOTICES.md](../../ports/opendataloader-rs/THIRD_PARTY_NOTICES.md) 与 [UPSTREAM.toml](../../ports/opendataloader-rs/UPSTREAM.toml)。

| 组件 | 锁定版本 / 提交 | 许可证 | 声明文件 |
| --- | --- | --- | --- |
| opendataloader-pdf | `2.5.24`（`3f3e6144`） | Apache-2.0 | `upstream/opendataloader-pdf-LICENSE.txt`, `upstream/opendataloader-pdf-NOTICE.txt` |
| veraPDF-wcag-algs | `1.31.49`（`70903a42`） | MPL-2.0（双许可 `GPL-3.0-or-later OR MPL-2.0`，本项目选用 `MPL-2.0`） | 根目录 `LICENSE-MPL-2.0` 及 `upstream/veraPDF-wcag-algs-LICENSE.MPL.txt` |

## 4. 内置 DOCX 参考模板与运行时外部工具

- **内置 DOCX 模板**（`assets/templates/reference-default.docx`、`reference-zh.docx`）：由 `xtask/make_templates.py` 从零生成的洁净室（clean-room）A4 / 中文（宋体 / 黑体）OOXML 参考模板，**不包含任何嵌入字体**，也不源自 Pandoc 默认模板，随本项目采用 `Apache-2.0`。
- **系统 Pandoc（按需外部进程）**：`mdspdf` 不打包也不静态链接 Pandoc；仅在需要 DOCX/HTML/Markdown 互转时调用用户系统 `PATH` 中的 Pandoc `3.10+`。
- **Rust 依赖（`Cargo.lock`）**：本项目工作区 Rust 依赖均采用 MIT / Apache-2.0 / BSD / Zlib / Unicode-3.0 等宽松开源许可，精确版本锁定在根目录 `Cargo.lock`。

## 5. 校验命令

```text
python xtask/sync_licenses.py --check
```

该命令核对本目录 `manifest.json` 记载的全部声明文件与 SHA-256、版本锁一致性，以及当本地存在 `target/native/<target>` 时与原生归档许可证逐文件一致。
