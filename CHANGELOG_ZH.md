# 更新日志

[English](CHANGELOG.md) | **简体中文** · [返回 README](README_ZH.md)

## [0.9.6](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.6) · 2026-12-25

- **新增全文搜索、目录探测与 AI Agent 省 Token 工作流。** 新增原生 `search`（别名 `grep`/`find`），支持正则/字面量匹配、`-i`/`--ignore-case`、上下文行、章节归属与目录递归；扩展 `info` 支持 `--outline`、`--deep`、Token 估算与页面画像；新增 `--max-tokens`/`--max-chars` 按页边界截断、`--visual-hints`、`stdin`（`-`）管道输入，以及隐藏/低对比度文本提示词注入过滤与 `hidden_text_filtered` 审计告警。
- **增强页面渲染能力。** 新增 `--crop`（支持小数比例、百分比或 pt 坐标）与 `--rotate 90|180|270`；默认渲染 DPI 从 200 调整为 150 以提升 VLM Token 效率；支持单页直接输出文件（`-o page.png`）、自动创建输出父目录以及非冲突目录合并写入。
- **自动去水印并全面提升版面与文字提取精度。** 支持自动过滤结构化与视觉水印（可用 `--keep-watermarks` 关闭）；改进栅格表格线恢复、跨页表格与伪代码块合并、无框双栏术语表识别、图文标题关联、多栏阅读顺序、全角 ASCII 归一化及 Adobe Symbol / 方正 PUA 字形映射。
- **新增 Linux ARM64 发行、npm 预构建打包与双语文档拆分。** 新增 `aarch64-unknown-linux-gnu` 平台构建与 `@mdspdf/cli` npm 预构建打包（`xtask/npm_pack.py`），改进 Windows 作业对象进程终止处理，并重构中英文 README 及独立的命令参考与更新日志文档。

[查看相对于 0.9.5 的完整提交记录](https://github.com/zhangp365/mdspdf/compare/v0.9.5...v0.9.6)

## [0.9.5](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.5)

- **支持整页导图和提取索引。** 可将选定页面导出为 PNG、JPEG 或 WebP，并在提取时生成内容索引。
- **改善表格标题和图片导出。** 减少正文被误识别为表格标题，图片导出命令支持更多常用参数写法。
- **加强 PDF 处理隔离。** 限制工作进程权限，改进异常退出时的清理，并增加畸形 PDF 回归测试和模糊测试。
- **缩小发行包。** 移除发布二进制中的调试符号和未使用的原生代码。

[查看相对于 0.9.4 的完整提交记录](https://github.com/zhangp365/mdspdf/compare/v0.9.4...v0.9.5)

## [0.9.4](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.4) · 2026-12-19

- **提取表单字段与注释内容。** 支持提取 AcroForm 表单控件值（文本框、下拉框、复选框、单选框等）与文本注释，自动展平印章和自由文本注释，避免纯注释页漏提或误判为空白页。
- **大幅减少乱码与 OCR 误判。** 修正 Type1 CFF 字体误报 `needs_ocr`、复选框符号（☑/☐）、数学公式伪粗体与分数线、CID 偏移字符、跨段连字及 Symbol/TeX 编码问题，清理控制字符与 PUA 字形。
- **保护矢量图纸并优化表格与图片输出。** 为密集矢量图/CAD 蓝图增加版面熔断防止漏字和耗时异常；转换新增 `--no-images` 选项，默认跳过页眉页脚装饰条和重复页边 Logo，并优化财务表格与紧凑 GFM 表格输出。
- **CLI 全面英文化并增强命令发现性。** 将全部帮助文本、错误、警告与 JSON 消息统一为英文，新增 `extract` 路由、`split`/`extract-images` 别名、针对性错误诊断和精简 `licenses` 摘要。

[查看相对于 0.9.3 的完整提交记录](https://github.com/zhangp365/mdspdf/compare/v0.9.3...v0.9.4)

## [0.9.3](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.3) · 2026-12-18

- **转换时保留更多图片和图表。** PDF 转 Markdown、Word 或 HTML 时可保留内嵌图片，并将矢量图表转成图片。Markdown 文件会引用同一目录下的 `<文件名>_assets` 图片目录。
- **改进复杂表格还原。** 更好地处理旋转表格、多级表头、合并单元格和单元格内换行，减少把图表或正文误识别为表格的情况。
- **区分纯图页和需要 OCR 的页面。** 对以可读文字为主的 PDF，带图片的转换可保留个别扫描页的整页图像，并提示哪些页仍需 OCR。
- **改进正文排版。** 减少目录条目被错误合并，以及重复页眉页脚混入正文的情况。
- **优化图片导出。** 复用重复图片，符合条件的 JPEG 直接保留原图，多页文档可并行编码 PNG。
- **增加合并前的发布检查。** GitHub Actions 在 PR 上验证 Windows、Linux 和 macOS 的构建、测试和发行包。

[查看相对于 0.9.2 的完整提交记录](https://github.com/zhangp365/mdspdf/compare/v0.9.2...v0.9.3)

## [0.9.2](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.2) · 2026-12-12

- **识别更多边框不完整的表格。** 可利用单条横线、稀疏竖线、底色表头或背景图里的线条还原表格。
- **改善密集表格的拆分与合并。** 减少相邻列误合并，保留跨行单元格和单元格内的多行文字，并分开同页的相邻表格。
- **改进文字提取。** 修正旋转页面和镜像文字的提取，减少目录和页眉页脚误判，并保留原文中的数字格式。
- **减少 OCR 误报。** 区分空白页、带装饰字符的可读页面和扫描页，并用真实扫描页验证混合文档的部分输出。

[查看相对于 0.9.1 的完整提交记录](https://github.com/zhangp365/mdspdf/compare/v0.9.1...v0.9.2)

## [0.9.1](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.1) · 2026-12-05

- **扩大表格识别范围。** 改进缺少边框的表格、紧凑数字表、单列表格和以文字为主的对照表，减少把目录或正文误识别为表格的情况。
- **改善 Markdown 排版。** 在单页 PDF 中识别页眉页脚并尽量保留脚注，改进带侧栏页面的阅读顺序和特殊字符的转义。
- **增加 OCR 相关提示。** 标出只有字形轮廓、缺少可提取文字的页面，并提示哪些文字来自内嵌 OCR 层。
- **统一发布版本号。** 让 GitHub 标签、发行包文件名和源码包使用同一个版本号。

[查看相对于 0.9.0 的完整提交记录](https://github.com/zhangp365/mdspdf/compare/v0.9.0...v0.9.1)

## [0.9.0](https://github.com/zhangp365/mdspdf/releases/tag/v0.9.0) · 2026-12-04

- **首次发布三平台预览版。** 提供 Windows x64、Linux x86_64 和 macOS Apple Silicon 的单文件程序，内置 PDFium、qpdf 和 Rust 版面分析引擎。
- **支持提取和转换 PDF 内容。** 可提取 Markdown、纯文本和内嵌图片，还原多栏阅读顺序与表格结构，也可通过 Pandoc 转为 Word 或 HTML。
- **提供常用 PDF 操作。** 支持合并、拆分、选页、旋转、校验、文件优化和加解密。
- **提供结构化输出和扫描页提示。** 命令可返回 JSON，混合文档可用 `--allow-partial` 导出可读页面并标记需要 OCR 的页。
