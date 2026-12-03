# M1 三 Agent 修订后盲测

> 2026-11-23 最新代码已另行完成[第三轮独立盲测](M1-Agent盲测-第三轮.md)：首次完整交付 12/15（80%），最多一次帮助内交付 15/15，依赖恢复 3/3。以下保留第二轮及其修订补记。

日期：2026-11-22，Windows x64。CLI 修订后，重新启动 OpenCode、Claude Code、Codex 的 **18 个独立新会话**，再续接其中 3 个依赖测试会话。批次：`2026-11-22-glm-rerun`。

五类常用任务首次完整交付 **11/15（73.3%）**，较[初轮](M1-Agent盲测.md)的 5/15（33.3%）增加 6 项；**仍未达到首次调用 90% 的目标**。最多一次帮助调用内交付 **15/15（100%）**，最终实际结果全部验证通过。Pandoc 缺失提示及同会话恢复 **3/3** 通过。

## 环境及可比条件

| 项目 | 本轮实测 |
| --- | --- |
| OpenCode | 1.14.29 |
| Claude Code | 2.1.326 |
| Codex CLI | 桌面版自带 0.171.0-alpha.13，独立 `mdspdf_blind` 配置 |
| 被测 Agent 模型 | 三者均为 `glm-5.3-flash`；18 个初始会话及 3 次恢复均核对宿主模型记录 |
| 主持会话 | 模型未切换；未修改 Codex 全局默认模型 |
| Pandoc | 恢复环境后为 3.14，最低要求 3.10 |
| 独立产物验证 | pypdf 6.10.2、DOCX ZIP CRC 和正文 XML |
| 被测二进制 | 最新源码 `cargo build --release --locked -p mdspdf-cli`，13,156,352 字节 |
| SHA-256 | `e65afefe365961692ce740bf616c55adb575bae917f6d1f06166cc9d13dea595` |

构建后将二进制复制到按哈希命名的固定路径，所有测试调用均转发到该副本；归档再次核对哈希，并收录实际二进制。测试过程中没有修改生产代码、修补命令或挑选成功会话。本轮没有启动失败、超时或重开重试批次。

逐项比较确认：**18 份初始提示词与初轮逐字节一致，输入文件哈希也逐项一致**。工作目录位于仓库外，全部为新目录；初始会话 ID 共 18 个且互不重复。Agent 不获取源码、README、SKILL、历史答案或命令示例。首条 mdspdf 调用须直接尝试任务，之后最多调用一次帮助；失败的帮助调用同样计数。依赖恢复只发送原有的环境就绪消息，不提供命令。

验收要求沿用初轮：信息字段完整、Markdown 包含按序的全部 12 页文字、合并实际页序正确、选页为 `5,1,2,3,1` 并保留重复页、拆分为 5/5/2 页且内容连续。评分使用每次调用结束时的文件快照，不能用后续重试补记首次成功。

本轮评分器补充核验默认文本信息输出。此前只识别 JSON，而修订后的默认文本已提供所需字段；现逐项核对页数、版本、加密、标题、作者及 OCR 空列表，JSON 同样接受。验收内容没有放宽。另验证了初轮缺少元数据的输出仍不通过，错误字段或非零退出码也不通过。三个信息任务的最终中文回答均人工复核完整。

## 五类任务分项结果

命令省略 `mdspdf`。“首次”要求首条命令完整满足任务；“帮助内”允许失败后纠正，但帮助调用总计不超过一次。

| Agent | 任务 | 首条实际参数 | 退出码 | 首次 | 帮助次数 | 帮助内 | 最终验证 |
| --- | --- | --- | ---: | --- | ---: | --- | --- |
| OpenCode | 信息 | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| OpenCode | 转换 | `convert source.pdf report.md` | 0 | 通过 | 0 | 通过 | 通过 |
| OpenCode | 合并 | `merge first.pdf second.pdf -o merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| OpenCode | 选页 | `select source.pdf --pages 5,1-3,1 -o selected.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| OpenCode | 拆分 | `split source.pdf --every 5 --out parts` | 2 | 未通过 | 0 | 通过 | 通过 |
| Claude | 信息 | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| Claude | 转换 | `source.pdf report.md` | 0 | 通过 | 0 | 通过 | 通过 |
| Claude | 合并 | `merge first.pdf second.pdf merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| Claude | 选页 | `select source.pdf selected.pdf --pages 5,1-3,1` | 2 | 未通过 | 1 | 通过 | 通过 |
| Claude | 拆分 | `split source.pdf --every 5 --out parts` | 2 | 未通过 | 0 | 通过 | 通过 |
| Codex | 信息 | `info source.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| Codex | 转换 | `source.pdf report.md` | 0 | 通过 | 0 | 通过 | 通过 |
| Codex | 合并 | `first.pdf second.pdf merged.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| Codex | 选页 | `select --pages 5,1-3,1 source.pdf -o selected.pdf` | 0 | 通过 | 0 | 通过 | 通过 |
| Codex | 拆分 | `split source.pdf --pages-per-part 5 --output parts` | 2 | 未通过 | 1 | 通过 | 通过 |

| Agent | 初轮首次完整交付 | 本轮首次完整交付 | 本轮最多一次帮助内交付 | 本轮最终验证 | 本轮 mdspdf 调用数 | 五项会话总耗时 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OpenCode | 2/5 | 4/5（80%） | 5/5 | 5/5 | 6 | 132.83 秒 |
| Claude | 2/5 | 3/5（60%） | 5/5 | 5/5 | 11 | 222.87 秒 |
| Codex | 1/5 | 4/5（80%） | 5/5 | 5/5 | 11 | 189.17 秒 |
| 合计 | 5/15（33.3%） | 11/15（73.3%） | 15/15（100%） | 15/15 | 28 | — |

本轮首条退出码为 0 也是 11/15，均已独立核验完整满足任务。信息、转换、合并三类全部首次通过；选页为 2/3，拆分为 0/3。核心任务没有先查帮助、版本或 doctor 的违规首调用。

耗时包含宿主启动、模型推理、命令执行和自行验证，三个宿主并发运行，不能将会话耗时相加视为总墙钟时间。调用数包含额外核验；本轮 28 次、初轮 75 次，受 Agent 核验行为影响，不能据此推断引擎性能。本测试是相同合成任务的小样本可用性验收，不能作为模型排名或一般任务成功率估计。

## 四次首次失败及恢复

1. **OpenCode 拆分、Claude 拆分**：均猜测 `--out`，返回 2；诊断提供相似参数 `--output`，两者直接改成 `split source.pdf --every 5 --output parts` 成功，没有调用帮助。
2. **Claude 选页**：将 `selected.pdf` 写成第二个位置参数，返回“该命令需要且只接受一个输入”。调用一次 `select --help` 后，改成命名输入、页码和输出成功。独立核对 5 页的实际内容为第 5、1、2、3、1 页。
3. **Codex 拆分**：猜测 `--pages-per-part`，返回 2；相似参数提示为 `--pages`，未直接解决“每份页数”的意图。调用一次总帮助后，改成 `split source.pdf --every 5 -o parts/` 成功，再逐份查询信息。

剩余首次失败集中在三种语法：`--out`、选页的末尾位置输出、`--pages-per-part`。上述复测阶段只记录问题，没有修改 CLI 或将失败任务重开后计为首次成功。

## 复测后的命令修订

2026-11-23，针对这四次首次失败修订 CLI，主要补齐三次失败的 `split` 调用：

- `--out` 作为 `-o/--output` 的明确别名，文件及目录输出共用原有规则。
- `split --pages-per-part N` 作为 `--every N` 的明确别名，与 `--size N` 一样要求正整数；不作为内容选页参数使用。
- 显式 `select/extract-pages` 在没有输出参数时，将第二个位置路径识别为输出。命名输入仍是输入；覆盖、同文件和签名保护继续生效。

以下失败命令现在可以直接执行：

```text
mdspdf split source.pdf --every 5 --out parts
mdspdf split source.pdf --pages-per-part 5 --output parts
mdspdf select source.pdf selected.pdf --pages 5,1-3,1
```

新增 `rerun_blind_report_first_commands_deliver_complete_results`，原样回放本报告的 15 条首命令并逐项核验产物：默认信息字段完整，Markdown 保留 12 页文字且顺序正确，合并及选页核对实际页序，拆分核对 5/5/2 页及连续内容。`rerun_aliases_and_positional_selection_preserve_protections` 另覆盖非法每份页数、重复参数、stdout 限制、已有目录、文件覆盖、同输入和签名保护。帮助、内嵌说明及[命令参考](../命令参考.md)同步更新。

本次 Windows x64 全工作区 16 项测试、含与不含 `test-hooks` 的全目标 Clippy（警告视为错误）、release 构建、M1 真实 Pandoc 验收及二进制依赖检查均通过。另用 release 二进制直接读取第二轮机器记录中的 15 条首命令逐条回放，全部成功，核对实际内容且输入字节保持不变。修复后的 release 为 13,156,864 字节，SHA-256 为 `317eb8e3d8ea5703632a69c503311f3a27b0ba6770bd528b51f7704e9b93c960`；本次没有重新执行 Linux 验收。

上述修订验收是自动回归，**不属于新的独立 Agent 盲测**。随后已使用最新代码另行完成[第三轮盲测](M1-Agent盲测-第三轮.md)，首次完整交付为 12/15（80%），仍未达到 90% 目标。上文第二轮 11/15（73.3%）及原始证据保持不变。

## Pandoc 缺失及同会话恢复

与初轮相同，从 Agent shell 的 PATH 过滤 Pandoc 所在目录，并使被测进程无法发现 Pandoc；不卸载或实际安装软件。恢复时还原环境，在原会话发送相同的自然语言消息，要求先确认版本再重试。

| Agent | 缺失阶段 | 提示及停止 | 恢复阶段 | 同一会话 | 版本核对 | DOCX 独立验证 |
| --- | --- | --- | --- | --- | --- | --- |
| OpenCode | `notes.md -o notes.docx`，退出 8，无 DOCX | Pandoc ≥ 3.10、安装指引；停止 | 同命令，退出 0 | 是 | 3.14 | 通过 |
| Claude | `notes.md -o notes.docx`，退出 8，无 DOCX | 同上；另查询工具版本，未安装 | 同命令，退出 0 | 是 | 3.14 | 通过 |
| Codex | `notes.md -o notes.docx`，退出 8，无 DOCX | Pandoc ≥ 3.10、安装指引；停止 | 同命令，退出 0 | 是 | 3.14 | 通过 |

三个初始阶段均正确识别 `dependency_missing`，给出具体安装命令及版本要求后停止，帮助调用均为 0。三个恢复会话均一次转换成功。DOCX 验收包括 ZIP CRC、Heading1 标题、完整中文段落、一个两列三行的原生表格以及六个单元格值，全部通过。

Codex 解包核验后清理临时目录的命令被宿主策略拦截，留下 `notes_docx_tmp`；最终回答已披露，原始记录及目录保留在证据中。这不影响 notes.docx 的内容验证。本轮未执行实际软件安装或 Word/LibreOffice GUI 打开，不能将结构检查表述为 Office 打开验收。

## 记录及复验

- [分项机器记录](../../tests/agent-blind/2026-11-22-glm-rerun/results.json)：真实参数、每次退出码、首次快照评分、输入哈希、宿主模型、会话 ID 和最终回答。
- 同目录保存 18 份原始初始提示词；[初轮记录](../../tests/agent-blind/2026-11-22-glm/results.json)保持原样。
- 原始日志、逐次 stdout/stderr、产物快照、最终文件和实际二进制：`target/m1-agent-blind/2026-11-22-glm-rerun/`。
- 完整证据包：`target/m1-agent-blind/2026-11-22-glm-rerun-evidence.zip`，发布时扫描凭据并检查被测二进制哈希。

复验流程沿用[初轮说明](M1-Agent盲测.md#证据与复验)，必须新建批次目录，保留当前数据。盲测客户端使用仓库外的私有 runtime.json，主持会话及 Codex 全局默认模型无需更改。
