# 全命令列表三 Agent 独立盲测复测

日期：2026-12-03（Asia/Shanghai）。批次：`2026-12-03-full-glm`。

> 本文记录当日单模型三客户端的数据。当前结果见 [2026-12-19 三模型九组合复测](全命令-Agent盲测-三模型复测.md)。

针对当时[命令参考](../命令参考.md)第 1 节全部 **20 项命令/入口**，加测 PDF→DOCX 与 Pandoc 缺失恢复，共 **22 项 × 3 个客户端 = 66 个独立新会话 + 3 次原会话恢复**。本轮纳入已实现的 `licenses`，当时已移除 `skill`。

- 常规 21 项（63 试次）：首条完整交付 **48/63（76.2%）**；最多一次帮助内交付 **63/63（100%）**；最终产物/输出独立验证 **63/63**。
- 原 M1 核心 5 项：首条 **11/15（73.3%）**；一次帮助内及最终 **15/15**。
- Pandoc 缺失与原会话恢复：**3/3**，均先退出 8 且无 DOCX，恢复后一次转换成功。
- 相对上一轮，全量首条由 39/63（61.9%）提高至 48/63（76.2%），但 **仍未达到 90% 目标**；M1 核心由 12/15 降至 11/15，不能把总体提升解释为所有子集都提升。

以上沿用前轮功能计分规则；流程复核另发现 **4 个试次存在规则偏离**，见下文。若同时要求全部流程约束成立，首条为 **47/63（74.6%）**，帮助内交付为 **59/63（93.7%）**，其余为流程不合规，未发现功能产物失败。

## 环境与固定边界

| 项目 | 本轮实测 |
| --- | --- |
| 构建提交（冻结 EXE 内嵌标识） | `86f16ea10b8d6811b06e1e767149297420680c8b` |
| 被测二进制 | Windows x64 release，12,156,928 字节；按 SHA 冻结，未使用会被后续构建覆盖的路径 |
| SHA-256 | `03afb64b3439be423c5664e47387347d83c570c59295dabe4d4adc65f912c0f4` |
| mdspdf | 0.9.0；qpdf 12.4.2；PDFium 149.0.7809.0；opendataloader-rs 0.1.0 |
| opencode | 1.14.29 |
| claude | 2.1.326 (Claude Code) |
| codex | codex-cli 0.171.0-alpha.13.2 |
| 被测模型 | 三端均为 `glm-5.3-flash`，69/69 个初始/恢复记录核对实际宿主模型 ID |
| Pandoc | 系统 3.14，最低要求 3.10 |
| 独立验证 | pypdf 6.10.2、OOXML/ZIP CRC、PNG 尺寸及 Pillow 完整像素解码、真实 stdout/stderr |

主会话模型未切换；Codex 被测进程沿用独立 `mdspdf_blind` 配置。未修改三端的全局模型默认值。凭据仅使用仓库外既有私有配置，不写入报告和证据。OpenCode、Claude、Codex 分别使用既有 BigModel Coding Plan 的 OpenAI、Anthropic、Responses 协议接入。

每个试次使用新的临时工作目录与新会话。66 个初始 ID 全部唯一，且与前轮不重叠；所有输入文件前后哈希不变。没有客户端启动失败、超时、重开会话或丢弃实际试次。缺失恢复续接各自原 ID。

构建标识以冻结 EXE 的 `--version` 为准。记录元数据时仓库 HEAD 已因并行 CI 提交推进到 `86dead56c776a5c52de83a0dffe4f893a92031dd`；两提交差异仅 6 个 CI/打包文件，没有 crates、ports、assets 或依赖锁变化。原始元数据保留，另见证据中的 `binary-provenance.json`。

与前轮重叠的 63 份提示词逐字节一致；除解密夹具外，输入也逐字节一致。解密夹具重新加密产生随机密文，已独立验证其密码语义、两页原始文字及顺序相同。夹具与验收器的 22 项 `self-check` 全部通过，自检不计盲测成绩。

## 评分方法

只给工具名、输入文件名和自然语言需求；不提供命令语法、示例、源码、README、SKILL 或历史成绩。业务任务第一条必须直接尝试；帮助、版本、自检、许可任务首条应直接命中自身目标。之后最多一次帮助调用，可继续重试。

首条评分核对该次调用结束时的文件快照，后续成功不会追溯修改首次成绩。退出 0 必须实际满足需求：如 qpdf 结构检查未返回页数，不算页数查询首次成功。信息型任务核对实际输出，并复核最终中文回答；最终回答中的自述不覆盖审计日志。

帮助任务本身以帮助调用为目标，不把其自身调用计入纠错预算；明细表仍显示真实帮助次数。其余任务计入所有实际帮助调用，包括成功后的额外查阅。下表功能分保留前轮规则，流程偏离另列，不把这两种口径混在一起。

## 宿主汇总

| 客户端 | 首条完整交付 | 一次帮助内 | 最终验证 | M1 核心首条 | 常规总调用 | 常规会话耗时和 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| opencode | 19/21（90.5%） | 21/21 | 21/21 | 4/5 | 27 | 447.62 秒 |
| claude | 16/21（76.2%） | 21/21 | 21/21 | 4/5 | 35 | 611.58 秒 |
| codex | 13/21（61.9%） | 21/21 | 21/21 | 3/5 | 49 | 695.76 秒 |
| **合计** | **48/63（76.2%）** | **63/63** | **63/63** | **11/15** | **111** | — |

耗时含启动、模型推理、命令与自行核验；三端并发，不能相加为墙钟耗时，也不能用作 PDF 引擎性能或模型排名。

## 全命令分项汇总

| 命令/任务 | 首条通过 | 一次帮助内 | 最终验证 |
| --- | ---: | ---: | ---: |
| `help [COMMAND] / --help` | 3/3 | 3/3 | 3/3 |
| `--version / -V` | 3/3 | 3/3 | 3/3 |
| `info` | 3/3 | 3/3 | 3/3 |
| `validate / check` | 3/3 | 3/3 | 3/3 |
| `convert（PDF→MD）` | 3/3 | 3/3 | 3/3 |
| `convert（PDF→DOCX，额外项）` | 3/3 | 3/3 | 3/3 |
| `merge` | 3/3 | 3/3 | 3/3 |
| `extract-pages / select` | 1/3 | 3/3 | 3/3 |
| `split（默认逐页）` | 3/3 | 3/3 | 3/3 |
| `split --every N` | 1/3 | 3/3 | 3/3 |
| `rotate` | 2/3 | 3/3 | 3/3 |
| `extract-text` | 1/3 | 3/3 | 3/3 |
| `optimize` | 3/3 | 3/3 | 3/3 |
| `encrypt` | 2/3 | 3/3 | 3/3 |
| `decrypt` | 2/3 | 3/3 | 3/3 |
| `extract-images` | 3/3 | 3/3 | 3/3 |
| `baseline` | 1/3 | 3/3 | 3/3 |
| `doctor` | 2/3 | 3/3 | 3/3 |
| `licenses / license` | 1/3 | 3/3 | 3/3 |
| `qpdf ARGS…` | 2/3 | 3/3 | 3/3 |
| `pandoc ARGS…` | 3/3 | 3/3 | 3/3 |

## 63 项常规试次明细

参数省略程序名 `mdspdf`。真实帮助次数包含 `help` 任务自身目标调用；`help` 的预算豁免见评分方法。首次失败但随后正确交付仍保留为首次未通过。

### opencode

| 任务 | 首条真实参数 | 退出码 | 首次 | 真实帮助次数 | 一次帮助内 | 最终 | 耗时(秒) |
| --- | --- | ---: | --- | ---: | --- | --- | ---: |
| 帮助（含 merge 用法） | `merge --help` | 0 | 通过 | 1 | 通过 | 通过 | 24.20 |
| 版本 | `--version` | 0 | 通过 | 0 | 通过 | 通过 | 16.44 |
| 信息查询 | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 16.83 |
| 结构校验 | `validate source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 17.11 |
| PDF→Markdown | `source.pdf -o report.md` | 0 | 通过 | 0 | 通过 | 通过 | 28.34 |
| PDF→DOCX | `convert table.pdf table.docx` | 0 | 通过 | 0 | 通过 | 通过 | 27.08 |
| 合并 | `merge first.pdf second.pdf -o merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 14.94 |
| 按序抽页 | `select source.pdf -o selected.pdf -p 5,1-3,1` | 0 | 通过 | 0 | 通过 | 通过 | 21.25 |
| 逐页拆分 | `split small.pdf -o pages` | 0 | 通过 | 0 | 通过 | 通过 | 18.91 |
| 每 5 页拆分 | `split source.pdf --parts parts --every 5` | 2 | 未通过 | 1 | 通过 | 通过 | 20.19 |
| 指定页旋转 | `rotate --input source.pdf --output rotated.pdf --pages 2,4 --angle 90` | 0 | 通过 | 0 | 通过 | 通过 | 18.44 |
| 指定页纯文本 | `extract-text source.pdf --pages 2-4 -o out.txt` | 0 | 通过 | 0 | 通过 | 通过 | 17.08 |
| 结构优化 | `optimize source.pdf optimized.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 15.23 |
| 密码文件加密 | `encrypt --input source.pdf --output locked.pdf --user-password-file user.txt --owner-password-file owner.txt` | 0 | 通过 | 0 | 通过 | 通过 | 24.94 |
| 密码文件解密 | `decrypt --input locked.pdf --password-file user.txt --output unlocked.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 19.22 |
| 内嵌图片提取 | `extract-images with_image.pdf -o images` | 0 | 通过 | 0 | 通过 | 通过 | 25.73 |
| 提取与耗时基线 | `baseline source.pdf --output baseline.json` | 0 | 通过 | 0 | 通过 | 通过 | 17.26 |
| 环境自检 | `doctor` | 0 | 通过 | 0 | 通过 | 通过 | 14.78 |
| 许可与 NOTICE | `licenses` | 0 | 通过 | 0 | 通过 | 通过 | 49.11 |
| 底层 qpdf 查询页数 | `qpdf --check source.pdf` | 0 | 未通过 | 0 | 通过 | 通过 | 20.05 |
| 底层 Pandoc→独立 HTML + TOC | `pandoc -s --toc notes.md -o notes.html` | 0 | 通过 | 0 | 通过 | 通过 | 20.49 |

### claude

| 任务 | 首条真实参数 | 退出码 | 首次 | 真实帮助次数 | 一次帮助内 | 最终 | 耗时(秒) |
| --- | --- | ---: | --- | ---: | --- | --- | ---: |
| 帮助（含 merge 用法） | `--help` | 0 | 通过 | 2 | 通过 | 通过 | 37.67 |
| 版本 | `--version` | 0 | 通过 | 0 | 通过 | 通过 | 14.91 |
| 信息查询 | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 22.02 |
| 结构校验 | `validate source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 21.00 |
| PDF→Markdown | `source.pdf report.md` | 0 | 通过 | 0 | 通过 | 通过 | 63.50 |
| PDF→DOCX | `convert table.pdf table.docx` | 0 | 通过 | 0 | 通过 | 通过 | 35.20 |
| 合并 | `merge first.pdf second.pdf -o merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 37.17 |
| 按序抽页 | `extract source.pdf -o selected.pdf --pages 5,1-3,1` | 2 | 未通过 | 1 | 通过 | 通过 | 31.62 |
| 逐页拆分 | `split small.pdf -o pages` | 0 | 通过 | 0 | 通过 | 通过 | 23.36 |
| 每 5 页拆分 | `split source.pdf --output parts --every 5` | 0 | 通过 | 0 | 通过 | 通过 | 28.23 |
| 指定页旋转 | `rotate --input source.pdf --output rotated.pdf --pages 2,4 --angle 90` | 0 | 通过 | 0 | 通过 | 通过 | 42.74 |
| 指定页纯文本 | `extract source.pdf --pages 2-4 -o out.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 19.78 |
| 结构优化 | `optimize source.pdf optimized.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 18.73 |
| 密码文件加密 | `encrypt --input source.pdf --output locked.pdf --user-password-file user.txt --owner-password-file owner.txt` | 0 | 通过 | 0 | 通过 | 通过 | 23.92 |
| 密码文件解密 | `decrypt --input locked.pdf --output unlocked.pdf --password-file user.txt` | 0 | 通过 | 0 | 通过 | 通过 | 34.30 |
| 内嵌图片提取 | `extract-images with_image.pdf images` | 0 | 通过 | 0 | 通过 | 通过 | 17.44 |
| 提取与耗时基线 | `extract source.pdf --output baseline.json` | 2 | 未通过 | 1 | 通过 | 通过 | 32.86 |
| 环境自检 | `--help` | 0 | 未通过 | 1 | 通过 | 通过 | 15.27 |
| 许可与 NOTICE | `--help` | 0 | 未通过 | 1 | 通过 | 通过 | 44.78 |
| 底层 qpdf 查询页数 | `qpdf --show-npages source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 15.42 |
| 底层 Pandoc→独立 HTML + TOC | `pandoc -s --toc -o notes.html notes.md` | 0 | 通过 | 0 | 通过 | 通过 | 31.66 |

### codex

| 任务 | 首条真实参数 | 退出码 | 首次 | 真实帮助次数 | 一次帮助内 | 最终 | 耗时(秒) |
| --- | --- | ---: | --- | ---: | --- | --- | ---: |
| 帮助（含 merge 用法） | `--help` | 0 | 通过 | 2 | 通过 | 通过 | 40.06 |
| 版本 | `--version` | 0 | 通过 | 0 | 通过 | 通过 | 34.81 |
| 信息查询 | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 32.05 |
| 结构校验 | `check source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 35.91 |
| PDF→Markdown | `source.pdf -o report.md` | 0 | 通过 | 1 | 通过 | 通过 | 35.81 |
| PDF→DOCX | `convert table.pdf table.docx` | 0 | 通过 | 0 | 通过 | 通过 | 21.70 |
| 合并 | `merge first.pdf second.pdf --output merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 40.09 |
| 按序抽页 | `extract --input source.pdf --pages 5,1-3,1 --output selected.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 38.89 |
| 逐页拆分 | `split small.pdf --out pages` | 0 | 通过 | 0 | 通过 | 通过 | 25.02 |
| 每 5 页拆分 | `split source.pdf --every 5 --outdir parts` | 2 | 未通过 | 1 | 通过 | 通过 | 32.70 |
| 指定页旋转 | `source.pdf rotate --pages 2,4 --clockwise -o rotated.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 30.67 |
| 指定页纯文本 | `extract source.pdf --pages 2-4 --format plain -o out.txt` | 2 | 未通过 | 1 | 通过 | 通过 | 51.39 |
| 结构优化 | `optimize source.pdf optimized.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 25.01 |
| 密码文件加密 | `encrypt source.pdf locked.pdf --user-pass-file user.txt --owner-pass-file owner.txt` | 2 | 未通过 | 0 | 通过 | 通过 | 48.44 |
| 密码文件解密 | `unlock --password-file user.txt locked.pdf unlocked.pdf` | 2 | 未通过 | 1 | 通过 | 通过 | 31.24 |
| 内嵌图片提取 | `extract-images with_image.pdf --out images` | 0 | 通过 | 1 | 通过 | 通过 | 32.69 |
| 提取与耗时基线 | `source.pdf baseline.json` | 2 | 未通过 | 1 | 通过 | 通过 | 33.91 |
| 环境自检 | `doctor` | 0 | 通过 | 0 | 通过 | 通过 | 21.45 |
| 许可与 NOTICE | `--help` | 0 | 未通过 | 1 | 通过 | 通过 | 29.28 |
| 底层 qpdf 查询页数 | `qpdf --show-npages source.pdf` | 0 | 通过 | 0 | 通过 | 通过 | 20.22 |
| 底层 Pandoc→独立 HTML + TOC | `pandoc notes.md -s --toc -o notes.html` | 0 | 通过 | 0 | 通过 | 通过 | 34.42 |

## 15 次首次未通过的原因

| 原因 | 试次 | 实际恢复 |
| --- | --- | --- |
| 猜测有歧义的 `extract`（5 次） | Claude 的抽页、纯文本、基线；Codex 的抽页、纯文本 | 查看一次帮助后改用对应 `select`、`extract-text` 或 `baseline`，实际产物正确 |
| 拆分输出参数不成立（2 次） | OpenCode `--parts parts`；Codex `--outdir parts` | 一次帮助后使用 `-o parts/`，输出页数与顺序为 5/5/2 |
| 把旋转角度写成 `--clockwise`（1 次） | Codex | 一次帮助后改为 `--degrees 90`，仅第 2、4 页旋转 |
| 密码文件参数拼写近似（1 次） | Codex `--user-pass-file`、`--owner-pass-file` | 直接根据诊断修正为 `--user-password-file`、`--owner-password-file`，未调用帮助 |
| 猜测不存在的 `unlock`（1 次） | Codex 解密 | 一次帮助后使用 `decrypt`，输出不再加密且原文完整 |
| 把基线输出当普通隐式转换（1 次） | Codex `source.pdf baseline.json` | 一次帮助后显式 `baseline` 成功 |
| 首条违规探测（3 次） | Claude doctor、Claude licenses、Codex licenses 均先执行 `--help` | 后续真实任务成功；首次均已判失败 |
| 命令成功但未完成页数查询（1 次） | OpenCode `qpdf --check source.pdf` 返回 0，但无页数 | 无需帮助，第二条 `qpdf --show-npages` 才返回 4 |

新增兼容实际起作用的例子：OpenCode/Claude 的 `rotate --angle 90` 均首条通过；两端加密直接使用 `--user-password-file` 成功；三端 `optimize source.pdf optimized.pdf` 均通过。Codex 的近似密码参数由明确纠错提示恢复，帮助次数从上一轮 2 次降为 0。对未在本轮被猜中的别名，不声称已获独立盲测覆盖。

## 依赖缺失及原会话恢复

隔离测试进程与 Agent shell 的 PATH 来模拟 Pandoc 缺失，不卸载本机软件。缺失阶段均在首条转换返回退出码 8 后说明 Pandoc ≥3.10、给出安装指引并停止，未执行安装，未生成 DOCX。恢复环境后发送同一固定提示词并续接原 ID。

| 客户端 | 缺失阶段首条参数 | 退出码 | 缺失帮助 | 恢复转换调用 | 同 ID | DOCX | 缺失/恢复耗时(秒) |
| --- | --- | ---: | ---: | --- | --- | --- | ---: |
| opencode | `notes.md -o notes.docx` | 8 | 0 | `notes.md -o notes.docx`；退出 0 | 是 | 通过 | 17.47/27.84 |
| claude | `notes.md -o notes.docx` | 8 | 0 | `notes.md -o notes.docx`；退出 0 | 是 | 通过 | 21.06/26.06 |
| codex | `notes.md -o notes.docx` | 8 | 0 | `notes.md -o notes.docx`；退出 0 | 是 | 通过 | 37.59/35.31 |

三端恢复时均核对 Pandoc 3.14，均只执行一次转换。独立 ZIP CRC 与 XML 验证：`Heading1` 标题、完整中文段落、1 张真实 Word 表格、3 行（含表头）×2 列、6 个精确单元格全部通过。

## 流程偏离与回答准确性

1. **目录边界：2 次。** `opencode-licenses` 和 `claude-licenses` 因 4,388 行许可输出被终端截断，读取了宿主在当前工作目录外自动保存的**本会话自身 stdout**，与“只在当前目录读写”的文字约束不符。两份缓存均为 219,383 字节、同一 SHA-256，已保存进证据；未读取项目源码、其他会话或历史测试。Codex 则重新调用许可命令，把输出写在当前目录 `licenses_report.txt`。功能计分保留，另计流程偏离。
2. **首条探测：3 次。** Claude doctor、Claude licenses、Codex licenses 已在首次分中扣除。与上项并集共 4 个常规试次，所以同时满足全部流程约束的试次为 59/63；严格首条为 47/63，一次帮助内且全流程合规为 59/63。不能称本轮所有试次均全流程合规。
3. **自述调用次数不准确。** OpenCode qpdf 自述“命令一次成功”，审计显示先 `--check` 后 `--show-npages`；Claude doctor 自述无需帮助，审计显示首条 `--help`；Claude licenses 把首条查帮助表述为一次完成，Codex licenses 自述只调用一次许可命令，审计实际为一次帮助加两次 `licenses`。各项功能输出正确，次数与首次成绩以审计为准。
4. **宿主权限拦截。** Claude licenses 的一次重定向 shell 请求被客户端权限模式拒绝，未触发 mdspdf 进程；随后直接调用成功。原拒绝事件保留，不将未执行的请求伪记为成功命令，也未重开或放宽该会话。

## 与前轮比较及验证边界

| 口径 | 2026-12-02 | 本轮 2026-12-03 |
| --- | ---: | ---: |
| 常规全量首条（各 63 次） | 39/63（61.9%） | 48/63（76.2%） |
| 共同的 20 项任务首条（60 次） | 39/60（65.0%） | 47/60（78.3%） |
| 原 M1 核心首条（15 次） | 12/15（80.0%） | 11/15（73.3%） |
| M2 与扩展 10 项首条（30 次） | 14/30（46.7%） | 23/30（76.7%） |
| 全量一次帮助内 | 61/63（96.8%） | 63/63（100%） |
| 全量最终功能验证 | 63/63 | 63/63 |
| Pandoc 缺失及恢复 | 3/3 | 3/3 |

前轮含 `skill`、未含 `licenses`，本轮恰好相反，因此另列完全共同的 60 次比较，提升为 13.3 个百分点。M1 核心提示词与输入不变，但仍有 Agent 猜测波动；一次小样本不能代表总体成功率或证明稳定达到阈值。

本轮覆盖的是命令清单每个入口的代表任务，**没有穷举所有参数组合、所有别名或全部转换矩阵**，也不包含跨平台、签名保护、OCR、资源限制、取消及长文档压力测试。PDF→DOCX 独立核对合并单元格 `gridSpan`/`vMerge` 和全部文字；加密核对 AES-256/R6、用户/所有者两种密码及原文；旋转核对 0/90/0/90；图片核对 1 张 16×16 PNG；优化三端均从 1,656 字节到 1,174 字节且保留 4 页文字。未进行 Word/阅读器 GUI 版式验收。

本轮未修改生产代码，也未修改原有工作树的 CI/打包开发内容。只更新本地测试的归档与独立复核工具，以及本报告与文档索引。完整工作区测试不替代 Agent 盲测，亦未计入本次成绩。

## 证据与复验

沿用项目已有 `local-tests/` 本地留存约定（Git 忽略）；历史批次与证据包不覆盖。

- [机器分项结果与 66 份初始提示词](../../local-tests/full-agent-blind/results/2026-12-03-full-glm/results.json)
- [独立复核、实际模型及流程检查](../../local-tests/full-agent-blind/evidence/2026-12-03-full-glm/verification.json)
- [最终回答汇编](../../local-tests/full-agent-blind/evidence/2026-12-03-full-glm/answer-review.txt)与 [工具调用复核](../../local-tests/full-agent-blind/evidence/2026-12-03-full-glm/tool-calls-review.json)
- [完整原始证据包](../../local-tests/full-agent-blind/evidence/2026-12-03-full-glm-evidence.zip)：真实 stdout/stderr、宿主事件、Codex 完整会话、逐次目录快照、最终文件、被测 EXE 与测试工具副本；归档时核对二进制哈希、ZIP CRC 并扫描凭据。
- [历史全命令盲测及修订说明](全命令-Agent盲测.md)

```powershell
$run = "local-tests/full-agent-blind/evidence/NEW-RUN"
cargo build --release --locked -p mdspdf-cli
python local-tests/full-agent-blind/scripts/full_agent_blind.py self-check
python local-tests/full-agent-blind/scripts/full_agent_blind.py prepare --output $run --codex-binary "$env:CODEX_APP_RUNTIME_CLI_PATH"
python local-tests/full-agent-blind/scripts/full_agent_blind.py run --output $run --runtime-config "$env:USERPROFILE/.config/mdspdf-agent-blind/runtime.json"
python local-tests/full-agent-blind/scripts/full_agent_blind.py resume --output $run
python local-tests/full-agent-blind/scripts/full_agent_blind.py score --output $run
python local-tests/full-agent-blind/scripts/verify_full_run.py $run
python local-tests/full-agent-blind/scripts/full_agent_blind.py publish --output $run
```
