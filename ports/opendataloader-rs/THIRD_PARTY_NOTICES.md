# `opendataloader-rs` 第三方组件与上游许可声明

本目录（`ports/opendataloader-rs`）对主仓其余 crate 保持零反向依赖，包含 PDFium 静态链接原语抽取层与纯 Rust 版面分析引擎。

## 1. 算法与测试移植上游

| 组件 | 锁定版本 / 提交 | 许可证 | 说明 |
| --- | --- | --- | --- |
| opendataloader-pdf | `2.5.24`（`3f3e6144cebb563732a5aee4432e98563390ef8d`） | Apache-2.0 | 版面分析处理器、阅读顺序、Markdown 渲染与专项回归测试移植来源；上游 `LICENSE` 与 `NOTICE` 保存在项目发行材料 `assets/licenses/upstream/` |
| veraPDF-wcag-algs | `1.31.49`（`70903a420135c9cb86c0cd56dfa20825c7835fbc`） | MPL-2.0（上游双许可 `GPL-3.0-or-later OR MPL-2.0`） | 表格边框构网、无框聚类、列表编号检测与文本合并工具移植来源；本项目选用 `MPL-2.0` 文件级弱 Copyleft 分支，所有衍生 Rust 源码文件顶部均标注 `SPDX-License-Identifier: MPL-2.0`，并保留 `LICENSE-MPL-2.0` 原文 |

精确仓库地址、版本标签及“上游 Java 模块 → 本地 Rust 模块”映射表见同目录 [UPSTREAM.toml](UPSTREAM.toml)。

## 2. 静态链接的原生依赖

| 组件 | 固定版本 / 来源 | 许可证与处理 |
| --- | --- | --- |
| PDFium | `149.0.7809.0`（`chromium/7809`，源码提交 `af723b98f2da2d10e96f273fc673e0cedfa9b595`） | BSD-3-Clause AND Apache-2.0；详见 `assets/licenses/pdfium/licenses/pdfium.txt` |
| kognitos/pdfium-static | 构建提交 `63cd306f63a080a96b934fd2d711bc9f87bc80e6` | MIT；详见 `assets/licenses/pdfium/LICENSE` |
| PDFium 内置 14 项第三方依赖 | 随固定静态归档提供的 Abseil、AGG 2.3、fast_float、FreeType、ICU、Little CMS、libjpeg-turbo、OpenJPEG、libpng、libtiff、LLVM libc、simdutf、zlib | 不以 PDFium 自身许可证替代其许可证；完整声明均收录在 `assets/licenses/pdfium/licenses/` |
| Chromium `libc++` / `libc++abi` | 随 Linux `x86_64` 固定归档提供的静态 C++ 运行库 | Apache-2.0 WITH LLVM-exception（见 `llvm-libc.txt`）；本项目构建时仅用 `rust-objcopy` 为全局符号增加 `mdspdf_pdfium_` 隔离前缀，不修改函数实现 |

## 3. 归档校验与发行材料同步

- 下载与构建参数、SHA-256 锁定在仓库根目录 `engines.lock`。
- `python xtask/native.py` 会保留原始 `target/native/<target>/pdfium/LICENSE` 与 `pdfium/licenses/`，并在 Linux 生成 `pdfium/symbol-renames.txt` 与 `pdfium/mdspdf-patches.json`。
- `python xtask/sync_licenses.py --check` 校验 `assets/licenses/` 发行材料与上游锁和已安装原生归档保持一致，已由 `mdspdf licenses` 内嵌打包与输出。

来源：
- [opendataloader-pdf](https://github.com/opendataloader-project/opendataloader-pdf)
- [veraPDF-wcag-algs](https://github.com/veraPDF/veraPDF-wcag-algs)
- [PDFium](https://pdfium.googlesource.com/pdfium/)
- [kognitos/pdfium-static](https://github.com/kognitos/pdfium-static/tree/63cd306f63a080a96b934fd2d711bc9f87bc80e6)
