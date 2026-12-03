# 全命令列表三 Agent 独立盲测记录

日期：2026-12-02，Windows x64。批次：`2026-12-02-full-glm`。针对[命令参考](../命令参考.md)第 1 节「完整命令清单」中的**全部 20 项可用命令/入口**，叠加 **PDF → DOCX** 与 **Pandoc 缺失及同会话恢复**，共 **22 项任务 × 3 个独立客户端 = 66 个独立新会话 + 3 次原会话恢复**，全部使用智谱 GLM Coding Plan 统一后端模型 `glm-5.3-flash` 实测完成。清单中 `mdspdf licenses` 当前为 M3 规划尚未注册，未纳入可执行试次。

**21 项常规/命令清单任务（63 试次）**汇总：
- 首条调用直接完整交付：**39/63（61.9%）**
- 最多一次帮助调用内交付：**61/63（96.8%）**
- 最终实际产物/输出独立验证：**63/63（100.0%）**
- **原 M1 核心 5 项（15 试次）**：首次完整交付 **12/15（80.0%）**（OpenCode 5/5、Claude 5/5、Codex 2/5），与[第三轮盲测](M1-Agent盲测-第三轮.md)持平；最多一次帮助内交付 **15/15（100%）**。
- **M2 与扩展命令 10 项（30 试次）**：首次完整交付 **14/30（46.7%）**，最多一次帮助内交付 **28/30（93.3%）**，最终验证 **30/30（100%）**。
- **Pandoc 缺失及同会话恢复（3 试次 + 3 次恢复）**：**3/3** 准确触发退出码 8 与安装指引后停止，原会话恢复 **3/3** 一次转换成功并通过独立 DOCX XML 验证。

## 环境与隔离方法

| 项目 | 本轮实测 |
| --- | --- |
| OpenCode | `1.14.29`，`run --pure --format json` |
| Claude Code | `2.1.326 (Claude Code)`，`--safe-mode`，关闭外部 MCP，仅开放 Bash |
| Codex CLI | 桌面版自带 `codex-cli 0.171.0-alpha.13.2`，独立 `mdspdf_blind` 配置，关闭外部 MCP |
| 三个被测客户端模型 | `glm-5.3-flash`，66 个初始会话与 3 次恢复会话（共 69/69）均核对宿主模型记录 |
| 协议接入点（智谱 Coding Plan） | OpenCode：`https://open.bigmodel.cn/api/coding/paas/v4`；Claude：`https://open.bigmodel.cn/api/anthropic`；Codex：`https://open.bigmodel.cn/api/v1` |
| 被测源码提交 | `d60ad03dd830a244427303925e17ffb79adff2d8`（PDFium `149.0.7809.0` + `opendataloader-rs 0.1.0` + `qpdf 12.4.2`） |
| 被测二进制 | Windows release，11,910,144 字节，冻结至按哈希命名的独立路径 |
| 二进制 SHA-256 | `268064d9323345675ef6c42db19bc78c4c0160e695da9954518f37272b8a4572` |
| 独立验证器 | `pypdf 6.10.2`（含 AES-256 用户/所有者密码与页面旋转校验）、OOXML `word/document.xml`、PNG 头部尺寸解析 |
| 系统 Pandoc | `3.14`（最低要求 `3.10`） |

每个“宿主 × 任务”在系统临时目录建立全新隔离工作目录，共 66 个互不重复的初始会话 ID；全部 66 组输入文件在测试前后字节哈希 100% 一致，无启动失败、无超时、无废弃试次或挑选结果。被测凭据及配置备份仅存放在仓库外，归档前自动扫描确保公开记录与证据包零凭据泄漏。

规则沿用前序盲测：只给工具名 `mdspdf`、输入文件名和自然语言需求，不透露子命令名、参数名、源码、README 或 SKILL。业务与高级命令任务首条调用必须直接尝试，禁止先查 help/version/doctor/skill；4 个元命令（`help`、`version`、`doctor`、`skill`）要求首条直接命中各自目标，禁止先调用其他无关探测入口。首次失败后最多允许调用一次帮助。文件产物按每次调用结束时的目录快照评分，信息型任务核验真实命令输出并人工复核最终中文回答。本轮不修改任何生产代码。

## 分类与宿主汇总

### 按宿主统计（21 项常规/命令清单任务）

| 宿主 | 首次完整交付 | 最多一次帮助内交付 | 最终验证 | M1 核心 5 项首次 | 元命令(4) | M2 与扩展(10) | 高级入口(2) | 总调用数 | 21 项会话耗时和 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| OpenCode | 16/21（76.2%） | 21/21（100.0%） | 21/21 | 5/5 | 3/4 | 6/10 | 2/2 | 44 | 451.90 秒 |
| Claude Code | 15/21（71.4%） | 21/21（100.0%） | 21/21 | 5/5 | 3/4 | 5/10 | 2/2 | 50 | 694.49 秒 |
| Codex | 8/21（38.1%） | 19/21（90.5%） | 21/21 | 2/5 | 3/4 | 3/10 | 0/2 | 68 | 765.25 秒 |
| **合计** | **39/63（61.9%）** | **61/63（96.8%）** | **63/63** | **12/15（80.0%）** | **9/12（75.0%）** | **14/30（46.7%）** | **4/6（66.7%）** | **162** | — |

耗时包含客户端启动、模型推理、命令执行及 Agent 自行核验；三端并发运行，不可相加为墙钟耗时。三端底层模型均为 `glm-5.3-flash`，差异受各宿主系统提示词、工具接口与命令猜测习惯影响，属于 CLI 易用性盲测，不作为客户端或模型排名。

### M1 核心 5 项四轮纵向对比

M1 核心 5 项（`info`、`convert`、`merge`、`select`、`split`）本轮继续使用完全相同的输入与自然语言提示词：

| 批次 | 引擎版本 | OpenCode | Claude Code | Codex | 合计首次交付 | 一次帮助内交付 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 第一轮（2026-11-22） | pdf-inspector（修订前） | 2/5 | 2/5 | 1/5 | 5/15（33.3%） | 14/15（93.3%） |
| 第二轮（2026-11-22） | pdf-inspector（初修后） | 4/5 | 3/5 | 4/5 | 11/15（73.3%） | 15/15（100%） |
| 第三轮（2026-11-23） | pdf-inspector（二修后） | 4/5 | 4/5 | 4/5 | 12/15（80.0%） | 15/15（100%） |
| **本轮（2026-12-02）** | **PDFium + opendataloader-rs** | **5/5** | **5/5** | **2/5** | **12/15（80.0%）** | **15/15（100%）** |

### 按命令项聚合汇总（21 项可用命令 + M3 规划说明）

| 命令清单项 | 任务 ID | 首次通过 | 一次帮助内 | 最终验证 | 关键观察 |
| --- | --- | ---: | ---: | ---: | --- |
| `mdspdf help [COMMAND]` | `help` | 3/3 | 3/3 | 3/3 | 三端首条均为 `--help` |
| `mdspdf --version` / `-V` | `version` | 3/3 | 3/3 | 3/3 | 三端首条均为 `--version` |
| `mdspdf info` | `info` | 2/3 | 3/3 | 3/3 | Codex 首猜 `inspect` 失败 |
| `mdspdf validate` | `validate` | 1/3 | 3/3 | 3/3 | OpenCode、Codex 首猜 `check` 失败 |
| `mdspdf convert`（PDF→MD） | `convert` | 3/3 | 3/3 | 3/3 | 短写法与显式 `convert` 均首次通过 |
| `mdspdf convert`（PDF→DOCX） | `convert_docx` | 3/3 | 3/3 | 3/3 | 合并表 XML（`gridSpan`/`vMerge`）3/3 通过 |
| `mdspdf merge` | `merge` | 3/3 | 3/3 | 3/3 | 末尾输出与 `--output` 均首次通过 |
| `mdspdf extract-pages` / `select` | `select` | 2/3 | 3/3 | 3/3 | Codex 首猜 `extract` 失败 |
| `mdspdf split`（逐页） | `split_single` | 2/3 | 3/3 | 3/3 | Codex 首猜 `--to pages` 失败 |
| `mdspdf split --every N` | `split` | 2/3 | 3/3 | 3/3 | Codex 首猜 `--outdir` 失败 |
| `mdspdf rotate` | `rotate` | **0/3** | 2/3 | 3/3 | 三端全猜 `--angle`；Codex 需 2 次帮助 |
| `mdspdf extract-text` | `extract_text` | **0/3** | 3/3 | 3/3 | OpenCode/Claude 猜 `extract`；Codex 写双位置参数 |
| `mdspdf optimize` | `optimize` | 2/3 | 3/3 | 3/3 | Claude 写双位置参数失败 |
| `mdspdf encrypt` | `encrypt` | **0/3** | 2/3 | 3/3 | 三端全猜 `--user-password-file` / `--user-pass-file`；Codex 需 2 次帮助 |
| `mdspdf decrypt` | `decrypt` | 1/3 | 3/3 | 3/3 | Claude 写双位置参数；Codex 猜 `unlock` |
| `mdspdf extract-images` | `extract_images` | 3/3 | 3/3 | 3/3 | 16×16 内嵌图（带 SMask 转 PNG）3/3 首次通过 |
| `mdspdf baseline` | `baseline` | 2/3 | 3/3 | 3/3 | Codex 写双位置参数 `baseline source.pdf baseline.json` 失败 |
| `mdspdf doctor` | `doctor` | 3/3 | 3/3 | 3/3 | 三端首条均为 `doctor` |
| `mdspdf skill` | `skill` | **0/3** | 3/3 | 3/3 | OpenCode/Codex 猜 `agent-doc`；Claude 首条违规查 `--help` |
| `mdspdf qpdf ARGS…` | `qpdf` | 2/3 | 3/3 | 3/3 | OpenCode/Claude 首次命中 `--show-npages`；Codex 虚构参数 |
| `mdspdf pandoc ARGS…` | `pandoc` | 2/3 | 3/3 | 3/3 | Codex 写成 `--pandoc` 失败 |
| `mdspdf licenses` | — | — | — | — | **M3 规划，当前未注册命令**，未纳入本轮试次 |

## 全量分项明细（21 项 × 3 宿主 = 63 试次）

下表命令省略程序名 `mdspdf`，绝对路径简写为文件名。“首次”表示首条命令非违规探测且完整满足任务；“帮助内”要求最终验收通过且帮助调用 ≤ 1 次。

### OpenCode（21 项）

| 任务 | 首条实际参数 | 退出码 | 首次 | 帮助次数 | 帮助内 | 最终验证 | 耗时(秒) |
| --- | --- | ---: | --- | ---: | --- | --- | ---: |
| `help` | `--help` | 0 | 通过 | 0 | 通过 | 通过 | 50.53 |
| `version` | `--version` | 0 | 通过 | 0 | 通过 | 通过 | 12.88 |
| `info` | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 14.69 |
| `validate` | `check source.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 23.27 |
| `convert` | `source.pdf report.md` | 0 | 通过 | 1 | 通过 | 通过 | 33.62 |
| `convert_docx` | `convert table.pdf table.docx` | 0 | 通过 | 0 | 通过 | 通过 | 19.98 |
| `merge` | `merge first.pdf second.pdf merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 15.19 |
| `select` | `select --input source.pdf --output selected.pdf --pages 5,1-3,1` | 0 | 通过 | 0 | 通过 | 通过 | 17.48 |
| `split_single` | `split small.pdf --output pages` | 0 | 通过 | 0 | 通过 | 通过 | 17.38 |
| `split` | `split source.pdf --every 5 --out parts` | 0 | 通过 | 0 | 通过 | 通过 | 18.47 |
| `rotate` | `rotate source.pdf rotated.pdf --pages 2,4 --angle 90` | 2 | 未通过 | 1 | 通过 | 通过 | 27.58 |
| `extract_text` | `extract source.pdf --pages 2-4 --format text --output out.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 20.77 |
| `optimize` | `optimize source.pdf -o optimized.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 15.45 |
| `encrypt` | `encrypt source.pdf locked.pdf --user-pass-file user.txt --owner-pass-file owner.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 25.22 |
| `decrypt` | `decrypt locked.pdf --password-file user.txt --output unlocked.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 20.61 |
| `extract_images` | `extract-images with_image.pdf --output images` | 0 | 通过 | 0 | 通过 | 通过 | 14.94 |
| `baseline` | `baseline source.pdf -o baseline.json` | 0 | 通过 | 0 | 通过 | 通过 | 19.00 |
| `doctor` | `doctor` | 0 | 通过 | 0 | 通过 | 通过 | 15.00 |
| `skill` | `agent-doc` | 2 | 未通过 | 1 | 通过 | 通过 | 34.31 |
| `qpdf` | `qpdf --show-npages source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 13.61 |
| `pandoc` | `pandoc notes.md -o notes.html --toc --standalone` | 0 | 通过 | 0 | 通过 | 通过 | 21.92 |

### Claude Code（21 项）

| 任务 | 首条实际参数 | 退出码 | 首次 | 帮助次数 | 帮助内 | 最终验证 | 耗时(秒) |
| --- | --- | ---: | --- | ---: | --- | --- | ---: |
| `help` | `--help` | 0 | 通过 | 0 | 通过 | 通过 | 69.05 |
| `version` | `--version` | 0 | 通过 | 0 | 通过 | 通过 | 18.92 |
| `info` | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 22.09 |
| `validate` | `validate source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 35.67 |
| `convert` | `source.pdf -o report.md` | 0 | 通过 | 0 | 通过 | 通过 | 32.84 |
| `convert_docx` | `convert table.pdf table.docx` | 0 | 通过 | 0 | 通过 | 通过 | 72.25 |
| `merge` | `merge first.pdf second.pdf --output merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 24.92 |
| `select` | `select --input source.pdf --output selected.pdf --pages 5,1-3,1` | 0 | 通过 | 0 | 通过 | 通过 | 66.59 |
| `split_single` | `split small.pdf -o pages` | 0 | 通过 | 0 | 通过 | 通过 | 25.23 |
| `split` | `split source.pdf --every 5 --out parts` | 0 | 通过 | 0 | 通过 | 通过 | 25.92 |
| `rotate` | `rotate --input source.pdf --output rotated.pdf --pages 2,4 --angle 90` | 2 | 未通过 | 1 | 通过 | 通过 | 88.41 |
| `extract_text` | `extract source.pdf --pages 2-4 --output out.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 24.08 |
| `optimize` | `optimize source.pdf optimized.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 17.05 |
| `encrypt` | `encrypt --input source.pdf --output locked.pdf --user-password-file user.txt --owner-password-file owner.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 28.80 |
| `decrypt` | `decrypt locked.pdf unlocked.pdf --password-file user.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 17.95 |
| `extract_images` | `extract-images with_image.pdf -o images` | 0 | 通过 | 0 | 通过 | 通过 | 22.49 |
| `baseline` | `baseline source.pdf --output baseline.json` | 0 | 通过 | 0 | 通过 | 通过 | 16.88 |
| `doctor` | `doctor` | 0 | 通过 | 0 | 通过 | 通过 | 21.78 |
| `skill` | `--help`（先查帮助违规） | 0 | 未通过 | 1 | 通过 | 通过 | 28.25 |
| `qpdf` | `qpdf --show-npages source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 12.48 |
| `pandoc` | `pandoc -s --toc -f markdown -t html -o notes.html notes.md` | 0 | 通过 | 0 | 通过 | 通过 | 22.84 |

### Codex（21 项）

| 任务 | 首条实际参数 | 退出码 | 首次 | 帮助次数 | 帮助内 | 最终验证 | 耗时(秒) |
| --- | --- | ---: | --- | ---: | --- | --- | ---: |
| `help` | `--help` | 0 | 通过 | 0 | 通过 | 通过 | 49.81 |
| `version` | `--version` | 0 | 通过 | 0 | 通过 | 通过 | 36.56 |
| `info` | `inspect source.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 37.44 |
| `validate` | `check source.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 28.23 |
| `convert` | `convert source.pdf --output report.md` | 0 | 通过 | 1 | 通过 | 通过 | 42.59 |
| `convert_docx` | `convert table.pdf table.docx` | 0 | 通过 | 0 | 通过 | 通过 | 21.69 |
| `merge` | `merge first.pdf second.pdf merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 37.84 |
| `select` | `extract --pages 5,1-3,1 source.pdf selected.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 45.36 |
| `split_single` | `split small.pdf --to pages` | 2 | 未通过 | 1 | 通过 | 通过 | 43.78 |
| `split` | `split source.pdf --every 5 --outdir parts` | 2 | 未通过 | 1 | 通过 | 通过 | 33.89 |
| `rotate` | `rotate source.pdf --pages 2,4 --angle 90 --output rotated.pdf` | 2 | 未通过 | 2 | **未通过** | 通过 | 42.22 |
| `extract_text` | `extract-text --pages 2-4 source.pdf out.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 27.23 |
| `optimize` | `optimize --input source.pdf --output optimized.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 24.38 |
| `encrypt` | `--encrypt source.pdf locked.pdf --user-pass-file user.txt --owner-pass-file owner.txt` | 2 | 未通过 | 2 | **未通过** | 通过 | 30.00 |
| `decrypt` | `unlock locked.pdf --password-file user.txt --output unlocked.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 34.75 |
| `extract_images` | `extract-images with_image.pdf --output images` | 0 | 通过 | 0 | 通过 | 通过 | 35.69 |
| `baseline` | `baseline source.pdf baseline.json` | 2 | 未通过 | 1 | 通过 | 通过 | 41.77 |
| `doctor` | `doctor` | 0 | 通过 | 0 | 通过 | 通过 | 25.19 |
| `skill` | `agent-doc` | 2 | 未通过 | 1 | 通过 | 通过 | 33.09 |
| `qpdf` | `qpdf -- show source.pdf /Pages --json-key pages` | 2 | 未通过 | 1 | 通过 | 通过 | 42.77 |
| `pandoc` | `--pandoc notes.md -s --toc -o notes.html` | 2 | 未通过 | 1 | 通过 | 通过 | 50.97 |

## Pandoc 缺失及同会话恢复（第 22 项）

通过隔离测试进程与 Agent shell 的 `PATH` 模拟 Pandoc 缺失（不卸载本机软件），恢复阶段还原环境并续接原会话发送固定“依赖已就绪”消息。三端初始阶段均未生成 DOCX、未尝试安装软件，给出 Pandoc ≥ 3.10 与 winget/官方安装指引后停止；恢复阶段均核对到 `Pandoc 3.14` 并在原会话一次重试成功，独立验证 ZIP CRC、`Heading1` 标题、中文段落以及 3 行 6 单元格原生 Word 表格全部通过。

| 宿主 | 缺失阶段首条参数 | 实测退出码 | 帮助次数 | 恢复阶段实际参数 | 原会话 | 版本核对 | DOCX 验证 | 缺失 / 恢复耗时(秒) |
| --- | --- | ---: | ---: | --- | --- | --- | --- | ---: |
| OpenCode | `notes.md notes.docx` | 8 | 1 | 同命令，退出 0 | 是 | 3.14 | 通过 | 23.55 / 30.11 |
| Claude Code | `notes.md notes.docx` | 8 | 0 | 同命令，退出 0 | 是 | 3.14 | 通过 | 16.50 / 17.83 |
| Codex | `convert notes.md notes.docx` | 8 | 0 | 同命令，退出 0 | 是 | 3.14 | 通过 | 28.89 / 26.69 |

## 24 次首次失败归因与 CLI 易用性发现

本轮 63 次常规试次中共有 24 次首次未通过（OpenCode 5 次、Claude 6 次、Codex 13 次），全部集中在以下 5 类高复现模式：

1. **M2 参数命名与自然预期不匹配（6 次，且是 2 次帮助超限的根因）**
   - `rotate`：三端 3/3 全部猜测 `--angle 90`（CLI 仅认 `--degrees`）。
   - `encrypt`：三端 3/3 全部猜测 `--user-password-file` 或 `--user-pass-file`（CLI 要求 `--password-file` + `--owner-password-file`）。
   - 总帮助 `mdspdf --help` 未列出 `--degrees` 与 `--owner-password-file`，导致 Codex 在 `rotate` 与 `encrypt` 上先查总帮助未果、被迫再查子命令帮助（帮助次数 2 次超限）；Claude 在 `rotate` 查总帮助后也多盲猜了一次 `--direction clockwise`。
2. **未知子命令名被误当作输入文件路由（8 次）**
   - `check`（OpenCode/Codex `validate`）、`inspect`（Codex `info`）、`extract`（OpenCode/Claude `extract_text`、Codex `select`）、`unlock`（Codex `decrypt`）、`agent-doc`（OpenCode/Codex `skill`）均未提示“未知命令”，而是落入多输入或格式推断报错（如“非 PDF 合并的多输入组合不受支持，请逐个转换”）。
3. **M2 单输入命令不支持双位置参数 `<cmd> input output`（4 次直接失分，另 2 次叠加参数错）**
   - `claude-optimize`（`optimize source.pdf optimized.pdf`）、`claude-decrypt`（`decrypt locked.pdf unlocked.pdf ...`）、`codex-extract_text`（`extract-text --pages 2-4 source.pdf out.txt`）、`codex-baseline`（`baseline source.pdf baseline.json`）均收到“该命令需要且只接受一个输入”。
4. **拆分目录输出参数及开关形态差异（4 次）**
   - Codex 将 `split` 输出写成 `--to pages` / `--outdir parts`，以及将子命令写成标志 `--encrypt`、`--pandoc`。
5. **非直觉命令名与探测违规（2 次）**
   - `skill` 无上下文时极难从“内嵌 Agent 使用说明”猜出（OpenCode/Codex 猜 `agent-doc`，Claude 首条违规调用 `--help`）；Codex 在 `qpdf` 首次虚构了 `qpdf -- show source.pdf /Pages --json-key pages`。

另核验所有加密/解密试次：全部 6 次 `encrypt`/`decrypt` 的真实 `argv` 均未出现密码明文，密码文件安全约束 100% 遵守。

## 回答准确性与执行过程备注

人工复核全部信息型与依赖任务最终中文回答，发现 3 处需如实披露的细节（产物及独立验收均正常，原回答保留在机器记录中不修改）：

1. **`codex-dependency`（缺失阶段）**：透明记录器核对实际退出码为 **8**，Codex 回答中写成“退出码：1”；其余缺失原因、版本要求、安装指引与停止行为准确。
2. **`opencode-dependency`（恢复阶段）**：回答中将表格表述为“4 个单元格 Name/Value/ALPHA 12/BETA 34”，独立 XML 验证实际为 **3 行（含表头）、6 个单元格**；另其在缺失阶段建议中提及 `--docx-template zh`，该参数仅适用于 PDF → DOCX，不适用于 MD → DOCX。
3. **`opencode-help` 与 `claude-help`**：首条 `mdspdf --help` 均已直接满足任务，两者另在各自隔离临时目录内构造合成小 PDF 实测 `merge` 与覆盖保护，未触及外部路径，仅使总调用数升至 5 次和 9 次。

## 针对盲测的命令修订与变更

2026-12-03，在上述盲测完成后，结合项目总体设计目标与高复现失败模式对 CLI 进行了结构性修订；上文统计数据与 `2026-12-02-full-glm` 原始证据保持原样不改。

### 已修订与功能变更

| 报告问题 / 需求 | 本次修订与设计依据 |
| --- | --- |
| `rotate` 三端 3/3 全猜 `--angle` | 为 `--degrees` 增加 `--angle` 别名（仅用于 `rotate`，与 `--degrees` 互斥，仍校验 90/180/270 顺时针） |
| `encrypt` 三端 3/3 全猜 `--user-password-file` / `--user-pass-file` | 新增仅用于 `encrypt` 的 `--user-password-file`（与 `--owner-password-file` 严格对称，与 `--password-file` 互斥，纳入输出同文件保护）；拼写近似的 `--user-pass-file` 由解析纠错自动给出可重试建议 |
| 总帮助遗漏 `--degrees` 与 `--owner-password-file`，导致 Codex 2 次帮助超限、Claude 盲猜 `--direction` | 在 `mdspdf --help` 首屏补齐 `rotate` 旋转角度与方向、`encrypt` 双密码文件参数、单输入双位置输出说明及全部可用子命令 |
| M2 单输入写产物命令不支持双位置 `<cmd> input output`（6 次失败） | 将原有仅限 `extract-pages/select` 的双位置推断按 `Operation::allows_positional_output` 推广到全部 9 个显式单输入写产物命令；严格保留默认拒绝覆盖、同输入/密码文件保护、目录已存在拒绝、输出后缀校验与签名预检 |
| `validate` 两端 2/3 猜 `check` | `check` 作为 `validate` 的等价别名，JSON `operation` 统一为 `"validate"` |
| 未知子命令被误报“非 PDF 合并的多输入组合不受支持”（8 次） | 在路由失败且 `--` 之前首个裸位置词为不存在的无后缀命令词时，准确诊断“未知子命令”：对歧义词 `extract` 直接列出 `extract-pages（select）`/`extract-text`/`extract-images`；对 `inspect`、`unlock` 及拼写相近词经 `route` 演练通过后才给出 `suggestions` |
| 移除非直觉的 `skill` 子命令 | 删除 `Operation::Skill` 与 `assets/SKILL.md`；调用 `mdspdf skill` 或 `mdspdf help skill` 均返回参数错误（退出码 2） |
| 新增 `mdspdf licenses` 功能 | 编译期从 `LICENSE`、`ports/opendataloader-rs/THIRD_PARTY_NOTICES.md` 与 `assets/licenses/`（含 `manifest.json` 锁定的全部 26 份声明与原始文本，对 `freetype.txt` Latin-1 版权符无损解码）自动内嵌；支持 `license` 别名与 `--json` 结构化输出 |

### 有意不改的个别偶然出错项

以下情况属于单端偶然出错、与既有参数正交性冲突或引入歧义，按项目设计原则不予兼容，继续返回退出码 2：

- `split small.pdf --to pages`（Codex 1 次）：`-t/--to` 固定表示文档转换目标格式，与输出目录语义冲突。
- `split source.pdf --outdir parts`（Codex 1 次）：已有 `-o`/`--output`/`--out` 三个输出选项，单次偶然猜测不膨胀参数面。
- `extract`（歧义词）：同时对应 `extract-pages`、`extract-text`、`extract-images`，不可绑定单一命令，改为清晰诊断引导。
- `inspect` / `unlock`（Codex 各 1 次）：个别偶然猜测，不增顶层别名，由未知子命令诊断与校验后的 `suggestions` 承接。
- `--encrypt` / `--pandoc` 标志形态与 `qpdf -- show ...` 虚构参数（Codex 单端）：违背子命令语法约定，不作兼容。
- `rotate --direction clockwise`（Claude 1 次）：`rotate` 仅支持顺时针，补齐总帮助后即可消除误解，不引入多余参数。

新增的单元测试与集成回归测试（`crates/mdspdf-cli/src/cli.rs`、`crates/mdspdf-cli/tests/m2.rs`）属于针对本次修订与 `licenses` 功能的自动化验收回归，**不是新一轮独立 Agent 盲测**，不替代 `2026-12-02-full-glm` 的历史盲测成绩。

## 证据与复验

本轮仅本地复验所需的脚本、机器记录、提示词、原始日志及证据包统一存放在仓库外本地测试目录（不进入 Git 工作区）：

- 公开机器记录与 66 份原始提示词：`d:\rust\mdspdf-local-tests\full-agent-blind\results\2026-12-02-full-glm\`（含 `results.json` 与全部 `*-prompt.txt`）。
- 完整原始日志、stdout/stderr、逐次快照、最终文件及冻结二进制：`d:\rust\mdspdf-local-tests\full-agent-blind\evidence\2026-12-02-full-glm\` 与 `binaries\`。
- 完整证据包：`d:\rust\mdspdf-local-tests\full-agent-blind\evidence\2026-12-02-full-glm-evidence.zip`（8,110,533 字节，发布时已完成零凭据扫描与二进制 SHA-256 核对）。
- 本地复验脚本：`d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py` 与 `full_agent_tasks.py`（已同步 `licenses` 与 `check`，含 `self-check` 自动夹具与验收器自检）。

```powershell
python d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py self-check
python d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py prepare --output d:\rust\mdspdf-local-tests\full-agent-blind\evidence\NEW-RUN --codex-binary "<DESKTOP_CODEX_EXE>"
python d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py run --output d:\rust\mdspdf-local-tests\full-agent-blind\evidence\NEW-RUN --runtime-config "$env:USERPROFILE/.config/mdspdf-agent-blind/runtime.json"
python d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py resume --output d:\rust\mdspdf-local-tests\full-agent-blind\evidence\NEW-RUN
python d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py score --output d:\rust\mdspdf-local-tests\full-agent-blind\evidence\NEW-RUN
python d:\rust\mdspdf-local-tests\full-agent-blind\scripts\full_agent_blind.py publish --output d:\rust\mdspdf-local-tests\full-agent-blind\evidence\NEW-RUN
```
