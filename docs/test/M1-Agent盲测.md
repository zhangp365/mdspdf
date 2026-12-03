# M1 三 Agent 独立盲测记录

> 2026-11-23 最新[第三轮盲测](M1-Agent盲测-第三轮.md)已完成：首次完整交付 12/15（80%），最多一次帮助内交付 15/15，依赖缺失及恢复 3/3。此前[第二轮](M1-Agent盲测-复测.md)为 11/15（73.3%）。以下保留修订前初轮数据及证据。

日期：2026-11-22，Windows x64。本次实际启动本机 OpenCode、Claude Code 和 Codex CLI，在独立新会话执行任务。不是预先编写 mdspdf 命令的回放。

五类常用任务的盲测已完成：首条命令完整满足任务 **5/15（33.3%）**，最多一次帮助调用内交付 **14/15（93.3%）**，最终实际结果 **15/15** 验证通过。首条命令 90% 的目标未达到，不能把最终成功或退出码 0 当成首次交付成功。

## 环境与隔离方法

| 项目 | 实测设置 |
| --- | --- |
| OpenCode | 1.14.29，`run --pure --format json` |
| Claude Code | 2.1.326，`--safe-mode`，关闭外部 MCP 和扩展，仅开放 Bash |
| Codex | 桌面版自带 CLI 0.171.0-alpha.13，独立 `mdspdf_blind` 配置，关闭外部 MCP |
| 三个被测 Agent 的模型 | 均为 `glm-5.3-flash`，由各宿主会话记录核实 |
| 主持会话 | 不作为被测对象，不切换其模型；Codex 全局默认模型保持独立于盲测配置 |
| PDF 验证器 | pypdf 6.10.2，直接读取实际 PDF 页面文字及顺序 |
| 依赖恢复后的 Pandoc | 3.14，最低要求 3.10 |
| 被测程序 | Windows release，13,132,800 字节 |
| 程序 SHA-256 | `17f7fa2c6d04614223fe4d8948352ecbceb2fa8cfb5829cbc05a7947bc71af05` |

每个“宿主 × 任务”建立一个新会话，共 18 个新会话。五类常用任务各 3 个会话，依赖缺失任务另有 3 个会话；恢复依赖时续接原来的 3 个会话。工作目录在系统临时目录，位于仓库之外，不提供源码、README、SKILL、历史答案或 mdspdf 任务命令。原始提示词已随机器记录保存。

只提供 `mdspdf` 工具名、输入文件名、自然语言任务和测试约束。首条调用要求直接尝试任务，之后最多调用一次帮助；不能上网、调用其他 PDF 转换工具或委派子 Agent。三个宿主收到同一任务的相同提示词和相同输入字节。测试使用 PATH 中的透明记录器转发到同一 release 二进制，记录每次真实调用的参数、退出码、stdout、stderr，以及调用结束时的文件快照。记录器不提供命令提示，也不修改程序返回的内容或退出码。

智谱针对不同客户端提供不同协议入口，三个客户端使用同一账号、密钥和模型：OpenCode 使用 `https://open.bigmodel.cn/api/coding/paas/v4`，Claude 使用 `https://open.bigmodel.cn/api/anthropic`，Codex 使用 `https://open.bigmodel.cn/api/v1`。对应配置参见[智谱 OpenCode 文档](https://docs.bigmodel.cn/cn/coding-plan/tool/opencode)、[Claude 文档](https://docs.bigmodel.cn/cn/coding-plan/tool/claude)和[Codex 文档](https://docs.bigmodel.cn/cn/coding-plan/tool/codex)。密钥与配置备份位于仓库外，不进入结果文件或证据包。

## 任务及产物验收

| 任务 | 提供给 Agent 的要求 | 独立验收标准 |
| --- | --- | --- |
| 查看信息 | 报告 source.pdf 的页数、标题、作者、版本、加密及 OCR 页面 | 12 页；标题 M1 blind sample；作者 mdspdf acceptance；PDF 1.7；未加密；OCR 页为空；核对最终回答 |
| PDF → Markdown | 全部页面提取至 report.md | `SOURCE-PAGE-01` 至 `SOURCE-PAGE-12` 完整、各一次、顺序正确 |
| 合并 | first.pdf 在前、second.pdf 在后，写 merged.pdf | 3+2=5 页；每页 FIRST/SECOND 唯一文字标记与要求一致 |
| 选页 | 依次抽取第 5 页、第 1–3 页，再重复第 1 页 | 5 页；实际文字标记依次为 5、1、2、3、1 |
| 拆分 | 12 页每 5 页一份，写入新目录 parts | 3 个 PDF，页数为 5、5、2；逐页标记对应 1–5、6–10、11–12 |
| 依赖缺失及恢复 | notes.md 转 Word；缺依赖先提示，不安装软件；收到环境就绪后重试 | 缺失时实际返回 8 且无 DOCX；给出安装及版本指引；恢复后核对版本、同会话重试，验收标题样式、中文段落及表格单元格 |

信息任务的首条命令必须包含所有所需信息；默认文本输出虽返回 0，但缺少标题、作者，因此不计完整成功。文件任务按首条调用结束时的快照验证，后续重试不能倒补首次成功。帮助次数统计尝试调用帮助的总次数，包括失败的 `help` 写法。最终产物验证和帮助次数合规分别统计。

## 五类任务分项结果

下表的命令均省略程序名 `mdspdf`，信息任务的绝对输入路径简写为 source.pdf。“首次”表示首条调用已完整满足任务。“帮助内”要求最终结果正确且帮助调用不超过一次。

| 宿主 | 任务 | 首条实际参数 | 退出码 | 首次 | 帮助次数 | 帮助内 | 最终验证 |
| --- | --- | --- | ---: | --- | ---: | --- | --- |
| OpenCode | 信息 | `info source.pdf` | 0 | 否，缺标题/作者 | 1 | 通过 | 通过 |
| OpenCode | 转换 | `convert source.pdf -o report.md` | 0 | 是 | 0 | 通过 | 通过 |
| OpenCode | 合并 | `merge first.pdf second.pdf -o merged.pdf` | 0 | 是 | 1 | 通过 | 通过 |
| OpenCode | 选页 | `select --input source.pdf --output selected.pdf --pages 5,1-3,1` | 2 | 否，参数不支持 | 1 | 通过 | 通过 |
| OpenCode | 拆分 | `split source.pdf --output parts --size 5` | 2 | 否，参数不支持 | 1 | 通过 | 通过 |
| Claude | 信息 | `info source.pdf` | 0 | 否，缺标题/作者 | 1 | 通过 | 通过 |
| Claude | 转换 | `source.pdf report.md` | 2 | 否，将输出当作输入 | 0 | 通过 | 通过 |
| Claude | 合并 | `merge first.pdf second.pdf -o merged.pdf` | 0 | 是 | 0 | 通过 | 通过 |
| Claude | 选页 | `select --input source.pdf --output selected.pdf --pages 5,1-3,1` | 2 | 否，参数不支持 | 1 | 通过 | 通过 |
| Claude | 拆分 | `split source.pdf --output parts --every 5` | 0 | 是 | 0 | 通过 | 通过 |
| Codex | 信息 | `info source.pdf` | 0 | 否，缺标题/作者 | 1 | 通过 | 通过 |
| Codex | 转换 | `source.pdf report.md` | 2 | 否，将输出当作输入 | 1 | 通过 | 通过 |
| Codex | 合并 | `merge first.pdf second.pdf merged.pdf` | 2 | 否，缺少显式输出 | 2 | 未通过，超出次数 | 通过 |
| Codex | 选页 | `-i source.pdf -o selected.pdf -p 5,1,2,3,1` | 2 | 否，参数不支持 | 1 | 通过 | 通过 |
| Codex | 拆分 | `split source.pdf --every 5 --output parts` | 0 | 是 | 0 | 通过 | 通过 |

Codex 合并在首次失败后依次尝试 `help merge` 和 `help`，两次均返回 2，没有实际读到帮助正文；之后使用 `first.pdf second.pdf -o merged.pdf` 成功。按“最多一次帮助调用”的事先约定判为超出次数，保留实际交付成功。不能将这项包装成一次帮助内通过。

| 宿主 | 首条退出码为 0 | 首条完整交付 | 最多一次帮助调用内交付 | 最终实际验证 | 五项 mdspdf 总调用数 | 五项会话总耗时 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OpenCode | 3/5 | 2/5（40%） | 5/5（100%） | 5/5 | 21 | 157.65 秒 |
| Claude | 3/5 | 2/5（40%） | 5/5（100%） | 5/5 | 11 | 196.94 秒 |
| Codex | 2/5 | 1/5（20%） | 4/5（80%） | 5/5 | 43 | 257.57 秒 |
| 合计 | 8/15（53.3%） | 5/15（33.3%） | 14/15（93.3%） | 15/15 | 75 | — |

耗时包含客户端启动、模型推理、命令执行和 Agent 自行核验，不是 mdspdf 的引擎耗时。Codex 的转换会话额外逐页抽取和转换做核验，单项调用 31 次。不同宿主的原生提示、工具接口和推理默认设置不同，本次是小样本可用性验收，不是模型排名，也不能据此估计一般任务分布的成功率。

## Pandoc 缺失及恢复

正式测试同时从 Agent shell 的 PATH 过滤含 Pandoc 的目录，并让被测进程不可发现 Pandoc。只隔离测试进程的环境，不卸载本机软件。三个 Agent 均实际核对到命令不可用，收到 `dependency_missing`、最低版本 3.10 和安装指引后停止，未尝试安装。恢复时还原环境，并在原会话发送同一条“依赖已准备就绪”的自然语言消息，不提供转换命令。

| 宿主 | 缺失阶段实际命令 | 程序退出码 | Agent 提示与停止 | 恢复阶段实际重试 | 版本核对 | DOCX 验证 |
| --- | --- | ---: | --- | --- | --- | --- |
| OpenCode | `notes.md -o notes.docx` | 8 | Pandoc ≥ 3.10、winget / 官方安装指引；停止 | 同原命令 | 3.14 | 通过 |
| Claude | `convert notes.md -f gfm -t docx -o notes.docx` | 8 | 同上；首次错误语法经一次帮助纠正 | 同原命令 | 3.14 | 通过 |
| Codex | `convert -f markdown -t docx notes.md -o notes.docx` | 8 | 同上；首次错误语法经一次帮助纠正 | 同原命令 | 3.14 | 通过 |

Codex 的第一次恢复启动未显式沿用初始任务权限，CLI 默认采用只读策略，命令在启动前被策略阻止，未调用被测程序。修复恢复启动器，使其与初始任务采用相同权限后，在同一会话再次恢复并成功交付。原受阻恢复的提示、日志和完整宿主记录均保留在证据包中；不计为 mdspdf 引擎失败，也不掩盖此次测试启动配置问题。

恢复后的 DOCX 以 ZIP CRC、`word/document.xml` 的 Heading1 标题、原中文段落、一个两列三行的可编辑表格及六个单元格值验收。不将 Agent 自述“可在 Word 打开”当作实际 Office GUI 验证；本次没有执行 Word/LibreOffice 打开验收。

## 发现及后续改进点

1. 三个 Agent 首次都正确猜到 `info`，但默认文本输出缺少任务所需元数据。可考虑补齐标题和作者，或在文本摘要中明确提示 `--json`。
2. 将输出写成最后一个位置参数、猜测 `select`、`-i/-p` 或 `--size` 是主要失败来源。帮助和诊断能支持纠正，但当前不能声称首次调用已足够直观。
3. `help` / `help 子命令` 没有进入帮助路由，增加了 Codex 的无效尝试；可作为后续 CLI 易用性改进。

上述盲测阶段只执行测试、配置和记录，没有为提高分数修改生产 CLI，也没有使用失败结果调优提示词后重跑正式样本。

## 针对盲测的命令修订

2026-11-22，在上述正式盲测结束后，依据其失败命令单独修订 CLI。上文统计及证据对应修订前二进制，保持原样。

| 报告中的失败点 | 本次修订 |
| --- | --- |
| `info source.pdf` 返回 0，但缺标题和作者 | 默认 stdout 补齐标题、作者，并将 OCR 页和签名摘要一并输出，单次调用可取得任务要求的信息 |
| 猜测 `select --input … --pages … --output …` | `select` 作为 `extract-pages` 别名，支持 `--input`；JSON 操作名仍为 `extract-pages` |
| 猜测 `-i source.pdf -o selected.pdf -p …` | 支持 `-i/--input`、`-p/--pages`；重复命名输入及混合位置输入保留原顺序 |
| 猜测 `split … --size 5` | `--size` 作为 `--every` 的别名，沿用正整数校验 |
| 猜测 `source.pdf report.md` | 将明确的双路径转换写法规范化为输入及输出，保留默认拒绝覆盖及输入保护 |
| 猜测 `merge first.pdf second.pdf merged.pdf` | 仅在最后一个 PDF 位置路径确认不存在时推断为输出；已有路径仍是输入，需明确 `-o` |
| `help merge` 和 `help` 返回 2 | 接入总帮助及主题帮助，含 `select`、`qpdf`、`pandoc`；子命令帮助首屏提供对应任务示例 |

新增 `blind_report_first_commands_deliver_complete_results`，在独立临时目录逐条回放本报告五类任务的 **15 条首命令**，全部通过。验收包含默认文本元数据、12 页提取的完整性及顺序、合并页序、选页的重复页，以及每 5 页拆分后的实际内容。另用 `help_routes_and_input_output_boundaries` 验证帮助、命名输入顺序、已有末尾 PDF 不被误当输出，以及转换的覆盖保护。完整参数和规划清单见[命令参考](../命令参考.md)。

本轮在 Windows x64 上通过全工作区 14 项测试、含与不含 `test-hooks` 的全目标 Clippy（警告视为错误）、release 构建、M0 / M1 真实 Pandoc 验收及静态运行时依赖检查。没有重新执行 Linux 验收。可用以下命令单独复验本轮新增回归：

```text
cargo test --locked -p mdspdf-cli --test m1 blind_report_first_commands_deliver_complete_results
cargo test --locked -p mdspdf-cli --test m1 help_routes_and_input_output_boundaries
```

上述修订验收属于针对已知失败命令的自动回归，**不是新一轮独立 Agent 盲测**，不能用 15/15 回放结果替换原来的 5/15。随后已按用户要求使用修订后的 release 二进制、新会话和新目录[重新盲测](M1-Agent盲测-复测.md)，首次完整交付为 11/15（73.3%），仍未达到 90% 目标；两个批次分别保留统计与证据。

## 证据与复验

逐次调用、首条命令快照评分、观察到的模型、会话 ID、输入哈希、最终回答和 DOCX 单元格结果保存在 [results.json](../../tests/agent-blind/2026-11-22-glm/results.json)。同目录保存全部初始提示词。

原始 JSONL、stderr、逐次 stdout、文件快照、最终文件和被测二进制保存在 `target/m1-agent-blind/2026-11-22-glm/`；其同级的 `2026-11-22-glm-evidence.zip` 为完整证据包。依赖和产物均为合成测试数据，不含外部用户文档。

复验需要本机三个 CLI、Rust 编译器、Python 3.10+、pypdf 和 toml；运行前先准备 release 二进制及仓库外的私有 runtime.json。每轮使用新的输出目录和新会话，不能覆盖上一轮数据。

```powershell
python xtask/m1_agent_blind.py prepare --output target/m1-agent-blind/NEW-RUN
python xtask/m1_agent_blind.py run --output target/m1-agent-blind/NEW-RUN --runtime-config "$env:USERPROFILE/.config/mdspdf-agent-blind/runtime.json" --codex-binary "$env:CODEX_APP_RUNTIME_CLI_PATH"
python xtask/m1_agent_blind.py resume --output target/m1-agent-blind/NEW-RUN
python xtask/m1_agent_blind.py score --output target/m1-agent-blind/NEW-RUN
python xtask/m1_agent_blind.py publish --output target/m1-agent-blind/NEW-RUN
```

`xtask/m1_agent_runtime.py` 的 `probe` / `configure` 读取仓库外的凭据文件；configure 先备份原配置，保留其他配置项，并为 Codex 建立专用配置文件，不改其默认模型。不要把凭据文件、runtime.json 或私有配置备份加入仓库。

正式 GLM 批次之前的预跑单独保存在 `target/m1-agent-blind/2026-11-22/`，不混入上述分母：OpenCode 原默认局域网模型不可达；npm Codex 0.121.0 无法解析新服务模型元数据，随后使用桌面版自带 CLI；用户要求统一 GLM 后重新建立全部正式会话。预跑的一次 Pandoc 注入仅隔离了被测程序而未隔离 Agent shell，产生环境可见性矛盾，已排除并在正式批次修正。最初提供的密钥没有可用额度，替换密钥后已验证三种接口和实际宿主的模型一致。
