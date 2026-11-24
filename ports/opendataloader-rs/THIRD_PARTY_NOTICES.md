# Stage 1A 第三方组件说明

本目录目前仅实现 PDFium 静态链接探针，尚未移植 opendataloader-pdf 或 veraPDF 的算法。

| 组件 | 固定版本 / 来源 | 许可证与处理 |
| --- | --- | --- |
| PDFium | 149.0.7809.0，来源、归档 SHA-256 见根目录 `engines.lock` | BSD-3-Clause；保留归档内 `licenses/pdfium.txt` |
| PDFium 静态构建脚本 | kognitos/pdfium-static，构建提交 `63cd306f63a080a96b934fd2d711bc9f87bc80e6` | MIT；保留归档根目录 `LICENSE` |
| PDFium 内置依赖 | 随上述固定归档提供的 JPEG、zlib、FreeType、ICU 等 | 不以 PDFium 自身许可证代替其许可证；完整声明保存在归档 `licenses/` |
| Chromium libc++ / libc++abi | 随 Linux 固定归档提供的静态库 | 保留归档 LLVM 许可证；本项目仅对归档符号增加隔离前缀，不改函数实现 |

`python xtask/native.py` 会把原始许可证保留在 `target/native/<target>/pdfium/LICENSE` 与 `pdfium/licenses/`，Linux 的符号映射和修改说明保留在 `pdfium/symbol-renames.txt` 与 `pdfium/mdspdf-patches.json`。发行时应连同这些声明一起收集；当前阶段的探针不是完整发行包。

来源：[PDFium](https://pdfium.googlesource.com/pdfium/)、[固定的静态构建源码](https://github.com/kognitos/pdfium-static/tree/63cd306f63a080a96b934fd2d711bc9f87bc80e6)。
