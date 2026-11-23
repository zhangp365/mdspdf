# mdspdf 使用说明

面向 Agent 的本地 PDF CLI。查看摘要、提取 Markdown、合并、选页和拆分不需要外部 PDF 工具。

```text
mdspdf report.pdf --json
mdspdf report.pdf -o report.docx --json
mdspdf encrypt report.pdf --password-file password.txt -o locked.pdf --json
mdspdf extract-images report.pdf -o images/ --json
mdspdf report.pdf -o report.md --json
mdspdf a.pdf b.pdf -o merged.pdf --json
mdspdf report.pdf --pages 5,1-3,1 -o excerpt.pdf --json
mdspdf split report.pdf -o parts/ --json
mdspdf split report.pdf --every 5 -o parts/ --json
```

`info report.pdf` 默认文本包含页数、PDF 版本、标题、作者、加密、OCR 页与签名，完整元数据可用 `--json`。
`select` 是 `extract-pages` 的别名；支持 `-i/--input`、`-p/--pages`、`-o/--output/--out`。
`split` 的每份页数可写 `--every`、`--size` 或 `--pages-per-part`，例如 `mdspdf split source.pdf --pages-per-part 5 --out parts`。
显式选页也可写 `mdspdf select source.pdf selected.pdf --pages 5,1-3,1`，保留页序与重复页，并沿用覆盖和签名保护。
转换也可写 `mdspdf source.pdf report.md`；合并末尾输出仅在该 PDF 路径不存在时识别，已有目标应明确使用 `-o`。
帮助可用 `mdspdf help`、`mdspdf help merge` 或 `mdspdf merge --help`。

页码从 1 开始；支持 `N-M`、`N-`、`-N`、`odd`、`even`、`last`。`--pages=-3` 表示前 3 页。
选页保留顺序和重复页，内容转换、extract-text、extract-images、rotate 去重后按源页顺序处理。

`--json` 独占 stdout；产物指定文件或新目录，不能同时使用 `-o -`。默认拒绝覆盖，独立文件目标可用 `--force`。
收到 `signed_pdf` 时先告知用户改写可能使签名失效；只有用户决定继续后才传 `--ignore-signatures`。
收到 `needs_ocr` 时可选择可读页，或用 `--allow-partial -o FILE` 请求部分交付；退出 7 时向用户报告缺失页。

退出码：0 成功，1 内部错误，2 参数/路径/签名保护，3 PDF 内容或密码错误，4 需要 OCR，5 引擎/写出失败，6 超时/超限，7 部分交付，8 Pandoc 依赖问题，130 用户取消。

`mdspdf qpdf --help` 提供只读检查；`mdspdf pandoc --help` 提供受支持的 Pandoc 本地参数。
需要 Pandoc 的路径要求系统 PATH 中有 3.10+。缺失或过旧时读取 JSON 的 dependency 与 suggestions，安装后重试原命令。
Windows：`winget install --source winget --exact --id JohnMacFarlane.Pandoc`。
Linux：安装兼容的发行版包或官方包。安装后执行 `pandoc --version`。
官方安装指南：https://pandoc.org/installing.html

M2 支持 PDF → GFM / Markdown / HTML / TXT / DOCX，以及 MD、DOCX、HTML 之间转换和纯文本导出；TXT 只作目标格式。PDF → TXT 与 extract-text 共用提取逻辑。

仓库中的完整命令清单及实现状态见 `docs/命令参考.md`。

密码只通过 --password-file / --owner-password-file 读取 UTF-8 文件，最多 1 KiB，保留除一个末尾换行外的所有字符。encrypt 至少提供一个；只给用户密码时兼作所有者密码，输入已加密时先 decrypt。

PDF → DOCX 默认按语言选择内置 A4 模板；可用 --docx-template auto|default|zh，--reference-doc FILE 优先。图片追加到所属页末尾，收到 image_position_approximate 时告知用户位置近似；检查 images.skipped，不承诺高保真版式恢复。

extract-images 只导出内嵌图片到新目录，支持 --pages；检查 skipped_images，空目录会给出 no_images。目录最多 10000 个文件、共 1 GiB。单输入 PDF 改写保留加密，merge 不保留并警告。

SIGINT / Ctrl+C / Ctrl+Break 取消返回 130，暂存产物清理；收到 interrupted 后可调整范围重试。
