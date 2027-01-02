# PDF 分档与表格验收：第三组 20 份

更新：原先列出的 SP800-61r2 无框线续表、表首记录误入表注两项规则 Bug 已修复。最新代码、独立字段对照与复测证据见下方“无框线续表与表首补修”；首轮数据保留用于对照。

## 分档方案

| 档位 | 文档类型 | 验收方式与边界 |
| --- | --- | --- |
| Tier 1 | Word / LaTeX 报告、论文正文、标准参数表 | 规则恢复正文、阅读顺序和结构化表格，目标为 95%+；漏表、错列、记录丢失、错误合并和续表断裂属于规则 Bug。正确率必须基于明确的人工真值，不能用拓扑合法或字符覆盖率代替。 |
| Tier 2 | 含原理图、复杂公式的文档 | 正文和常规表格仍用规则，复杂视觉内容允许局部裁图；裁图应完整，正文和相邻真表不能被吞掉。 |
| Tier 3 | PPT、海报、复杂信息图 | 显式采用页图或区域图兜底，不承诺恢复为可编辑表格或公式。本轮没有选入 Tier 3。 |

分档按内容适用：Tier 1 参数手册里的曲线图应导出区域图，真实参数表则必须保留结构。不能因为整份文档属于 Tier 2，就将其中普通表格的漏检视为格式边界。

新增 20 份公开 PDF，与前两轮 40 份样本的 SHA-256 不重复。其中 Tier 1 为 15 份 / 690 页，Tier 2 为 5 份 / 55 页，共 **745 页**。来源、生成器、页数和 SHA-256 固定在[样本清单](../../tests/tier-table-round3-20.json)。PDF 保存在本地忽略目录，不提交第三方文档。

## 按优先级修复的共性问题

| 优先级 | 问题与约束 | 实测结果 |
| --- | --- | --- |
| P0 | 宽单元格中，少量对齐短词形成伪列缝；投影又把跨缝的正常句子当成通栏标签忽略。检查过滤前的完整行，只有多个物理正文格中的连续换行句子共同反对该列缝，才取消细分。 | NIST SP800-218 第 16、27 页保持四列，任务描述和示例不再横向撕裂。原有数值子列回归保持。 |
| P0 | 表格下方脚注打断续表链。只允许位于页面底部、短横线以下的小字号段落 / 文字行 / 列表作为注释带；跨过注释后还要求重复表头或明确续表标记。 | SP800-61r2 第 37–38 页恢复一张 16×2 表；脚注独立保留，不进入单元格。普通正文、整宽分隔线和不同表头的反例保持阻断。 |
| P0 | 分组表头省略子列上方横线，T 形线网被合并成非法 L 形单元格，导致整表漏检。仅在网格常规构建失败后，用第一层组名、子列文字、下一层底边和连续正文列线恢复缺失的表头边界。 | ESP32-S3 中文手册第 76 页恢复为 59×20 表；RTC IO MUX 上层 colspan=2，下层 F0 / F3 独立。无标签的非法网格不强行修复。 |
| P1 | 第一页把章节色带也标成表头，而续页只重复列头；原逻辑既不接受完整前缀，也不接受最后一行，重复列头留在表体中。重复表头下的断行记录也未继续原记录。 | 使用不切开 rowspan 的最长匹配前缀，并在已跳过表头之后检查断行片段。SP800-218 第 14–28 页成为一张 54×4 表，仅保留一份列头；新记录有键时继续保留为新行。 |
| P1 | 内部图题的 “Figure” 和编号是不同 PDF 文字片段，逐片段匹配漏掉图题；曲线图网格又生成伪表，刻度片段被当成标题，裁图上沿被切掉。 | 图注锚点在特征阶段只计算一次，供网格筛查和下游共同读取；已确认图网格内的文字作为图形标签，阻止其中刻度重生为无框线表。NE555 第 8 页保留六个区域图，第 9 页完整保留曲线图。 |

没有文件名、厂商名、文档 ID 或页号分支进入产品规则。真实文件定位只出现在验收清单和专项对照脚本中。

## 架构约束

- 修改位于特征预计算、表格网格 / 列细分 / 提案筛查和续表模块。没有修改 `RawPage.images/lines`、PDFium 提取、会话缓存或渲染路径。
- 图注锚点提前放入 `PreparedPageGrid`，再移动到 `PageFeatures`，每页仍只计算一次；表格与图表提案器只读上游特征，不互相引用。
- R1–R5 顺序不变。图内标签的角色及保护范围在特征阶段确定，未在阅读顺序冻结后修改图框或吞并正文。
- `TableNoteBand` 显式表达有几何约束的注释带。没有新增依赖、`Arc`、锁或共享可变状态。
- 连续正文列缝检查按借用行迭代，不为每行分配容器；开放分组表头恢复只在原网格拓扑失败时运行。

## 验收范围

对全部页面分别运行逐页表格和跨页合并分析，递归检查列表及单元格中的嵌套表；检查所有表节点的拓扑、串行 / 自动并行确定性、带图 / 无图正文一致性、图片引用和退出码。另以 PyMuPDF 扫描全部 745 页的表格候选，并查看每份文档两张源页，额外复核修复点源页及最终裁图。

自动候选中包含曲线图、面板和图形碎片，不能直接当作人工表格真值。修复前自动台账也没有拓扑错误，仍存在本文列出的漏表和错列，因此不把“自动问题列表为空”称为内容正确率。

专项独立对照包括：

- SP800-218：源 PDF 的 **47 个任务编号**与合并表一致；逐页 **47 个任务单元格**的文字字符多重集合与源格一致；合并后只有一份列头。
- ESP32-S3 第 76 页：管脚序号 **1–57** 连续完整；**57 个管脚名称**、**1,140 个正文格**与独立解析的源文字一致，其中 **619 格非空、521 格为空**。坐标对照使用恢复后的物理格边界，并在原 PDF 旋转矩阵下归一坐标。

字段对照采用 NFKC 归一并忽略空白，保留大小写、标点和符号；比较字符多重集合，因此不证明格内字符顺序。这些专项结果证明编号、指定字段及其物理归属，不代表全部文档的人工语义正确率。没有全文人工单元格与阅读顺序真值，**不宣称已达到 Tier 1 的 95%+ 目标**。

## 首轮运行与性能

最终结果见下方机器证据。性能使用同机、相同 60 份 PDF 和相同 release CLI 参数，在所有编译、语料任务和 fuzz 结束后，修复前后交错运行三轮，共 360 次完整进程调用；单份取中位数后汇总，并单独汇总原有 40 份与新增 20 份。冻结的修复前二进制来自本轮起点 `9a22656`，不以修改后的源码冒充基线。

| 语料 | 页数 | 分页表节点 | 合并后表节点 | 图片引用 |
| --- | ---: | ---: | ---: | ---: |
| 新增20份 | 745 | 409 | 359 | 523 |
| 原第一组20份 | 616 | 298 | 269 | 348 |
| 原第二组20份 | 832 | 494 | 429 | 407 |

全部 **60 份 / 2,193 页**的分页和合并模式均完成递归表节点检查，串并行确定性、拓扑、图片引用和可比较页面正文一致性检查通过。新增 20 份的 409 个分页表节点全部经过检查；节点数包含误判筛查对象，不是人工真值表的数量。

新增定点检查从修复前 **1/8** 提升为 **8/8**；原第二组 **10/10** 定点检查仍通过。新增 20 份共有 523 个图片引用，均可解析。五份参数手册共有 17 个纯视觉页在无图模式明确跳过、返回预期退出码 7；带图模式完整导出，跳过页未计为文字恢复通过。

固定工具链 Rust 1.96.1：`fmt --check`、两遍 `-D warnings` Clippy 通过；无默认特性规则测试 **376 项通过**，工作区含 test-hooks 测试 **606 项通过、1 项既有忽略**。工作区计数包含已有本地语料回归。ASan / libFuzzer 使用项目脚本的 nightly 工具链，完成 **3,112 次 / 31 秒**，未发现崩溃。

| 性能语料 | 修复前中位数之和 / 秒 | 修复后中位数之和 / 秒 | 变化 |
| --- | ---: | ---: | ---: |
| 新增20份 | 11.810 | 11.807 | -0.03% |
| 原有40份 | 24.716 | 24.726 | +0.04% |
| 全部60份 | 36.525 | 36.533 | +0.02% |

测量参数为 `convert --no-images --allow-partial --json`。单份中位数变化范围为 **-5.30%～+4.24%**，没有超过 5% 的退化；原有 40 份中位数之和增加约 11 毫秒。本轮整体耗时接近基线，这不是对所有文档、机器或 PNG 渲染耗时的保证。逐份三次耗时和二进制哈希均保留在性能证据中。

新增样本逐份台账：

| 档位 / 来源 | 页数 | 分页表节点 | 合并后表节点 |
| --- | ---: | ---: | ---: |
| T1 [NIST SP800-218 / SSDF](https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-218.pdf) | 36 | 17 | 3 |
| T1 [NIST SP800-61r2](https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-61r2.pdf) | 80 | 14 | 13 |
| T1 [NIST SP800-30r1](https://nvlpubs.nist.gov/nistpubs/Legacy/SP/nistspecialpublication800-30r1.pdf) | 95 | 45 | 40 |
| T1 [ACL 2024 long.3](https://aclanthology.org/2024.acl-long.3.pdf) | 18 | 15 | 15 |
| T1 [ACL 2024 long.4](https://aclanthology.org/2024.acl-long.4.pdf) | 20 | 5 | 5 |
| T1 [ACL 2024 long.5](https://aclanthology.org/2024.acl-long.5.pdf) | 17 | 17 | 17 |
| T1 [ACL 2024 long.6](https://aclanthology.org/2024.acl-long.6.pdf) | 11 | 3 | 3 |
| T1 [ACL 2024 long.7](https://aclanthology.org/2024.acl-long.7.pdf) | 15 | 12 | 12 |
| T1 [LM358](https://www.ti.com/lit/ds/symlink/lm358.pdf) | 68 | 41 | 29 |
| T1 [TL072](https://www.ti.com/lit/ds/symlink/tl072.pdf) | 89 | 49 | 41 |
| T1 [LM317](https://www.ti.com/lit/ds/symlink/lm317.pdf) | 45 | 21 | 21 |
| T1 [NE555](https://www.ti.com/lit/ds/symlink/ne555.pdf) | 39 | 23 | 22 |
| T1 [SN74HC595](https://www.ti.com/lit/ds/symlink/sn74hc595.pdf) | 41 | 25 | 24 |
| T1 [TMP102](https://www.ti.com/lit/ds/symlink/tmp102.pdf) | 33 | 30 | 30 |
| T1 [ESP32-S3 中文手册](https://www.espressif.com/sites/default/files/documentation/esp32-s3_datasheet_cn.pdf) | 83 | 67 | 59 |
| T2 [ADI MT-034](https://www.analog.com/media/en/training-seminars/tutorials/MT-034.pdf) | 6 | 0 | 0 |
| T2 [ADI MT-035](https://www.analog.com/media/en/training-seminars/tutorials/MT-035.pdf) | 12 | 0 | 0 |
| T2 [ADI MT-036](https://www.analog.com/media/en/training-seminars/tutorials/MT-036.pdf) | 9 | 0 | 0 |
| T2 [BERT / 1810.04805v2](https://arxiv.org/pdf/1810.04805v2) | 16 | 10 | 10 |
| T2 [ResNet / 1512.03385v1](https://arxiv.org/pdf/1512.03385v1) | 12 | 15 | 15 |

最终机器证据：

- [新增20份全表台账](../../target/table-audit-round3/release-final/table-ledger.json)、[源码与二进制](../../target/table-audit-round3/release-final/build.json)、[8项定点结果](../../target/table-audit-round3/release-final/checkpoints.json)、[独立字段对照](../../target/table-audit-round3/release-final/field-truth.json)。
- [第一组20份台账](../../target/table-audit-round3/legacy1-final/table-ledger.json)、[第二组20份台账](../../target/table-audit-round3/legacy2-final/table-ledger.json)、[第二组10项定点结果](../../target/table-audit-round3/legacy2-final/checkpoints.json)。三组运行目录中的 `commands.json`、逐次 `.run.json` 和 `build.json` 固定了命令、退出码、耗时、源码哈希和执行文件哈希。
- [新增20份带图 / 无图产物](../../target/table-audit-round3/release-final/convert)、[40张源页索引](../../target/table-audit-round3/review/source-page-index.json)。另查看了修复点源页、五份 Tier 2 的代表性导出图，以及修复后的 NE555、INA219 和 TPS62160 图页。
- [360次性能记录](../../target/table-audit-round3/performance/samples.json)、[逐份中位数及哈希](../../target/table-audit-round3/performance/summary.json)、[新旧语料分组汇总](../../target/table-audit-round3/performance/group-summary.json)。性能候选哈希与最终三组质量运行的 CLI 哈希一致。
- [严格检查命令与退出码](../../target/table-audit-round3/checks.json)、[工作区日志](../../local-tests/round3-check-workspace.log)、[默认Clippy](../../local-tests/round3-check-clippy-default.log)、[test-hooks Clippy](../../local-tests/round3-check-clippy-hooks.log)、[fuzz日志](../../local-tests/round3-check-fuzz.log)。

## 无框线续表与表首补修

SP800-61r2 第 71–72 页的两项已知问题已关闭：第 71 页全部 **47 条**缩略语进入结构化表，第 72 页 **15 条**记录接续为一张 **62×2** 表。`CCIPS`、`CERIAS` 两条恢复到表首；`CERT®/CC` 的上标和两个 `CIRC` 对应的不同释义均保留。说明句单独作为正文段落，不再误标表注。

修复分三处完成：

- 行聚合沿用已有上下标吸附规则，补充 `®`、`™` 两类商标字符。它们仍需满足小字号、基线距离和横向宿主约束，不能以普通独立行切断无框线表块。
- 原列几何匹配失败时，仅对连续页面、页尾接页首的两列无框线缩略语记录检查物理文字列起点、字号、短缩略语与文字释义、页内及页间字母序；每页至少三条、没有列头行或合并格。两页末列右边界可随最长释义变化，文字列起点须在 3pt 内一致。字母序重启、列偏移、正文阻断或其他结构继续拒绝合并。
- 表注绑定不再仅凭邻近把无编号的完整单行长说明句转成表注。显式编号表注、无句号的长表题仍保持原来的绑定行为；词法评分和正文判定复用同一份首行文字，不新增候选循环中的文本拼接。

补修仍在原有表格行聚合、续表判定及图表说明绑定阶段完成。没有修改提取结果、R1–R5 或阅读顺序冻结线。续表回退检查借用既有单元格文字，无逐行 `String` 或容器分配；每页物理列坐标继续由 `TablePageSegment` 保存，不把两页的外框强行缩放成同宽。

独立对照从源 PDF 的两列文字和记录基线建立 47+15 条真值，不依赖恢复后表框来确定记录数。分页、合并两种模式各检查 **124 个字段，合计 248/248 通过**；同时确认说明句节点为正文。字符比较仍采用 NFKC、忽略空白的字符多重集合，证明字段内容与逐行归属，不额外声称格内字符顺序正确。新增六项规则回归，第三组专项测试共 **19 项**；真实 PDF 定点从 8 项扩为 **10 项**。

已复跑全部 **60 份 / 2,193 页**：三组自动问题清单均为空，串并行、表拓扑、带图 / 无图可比较页面的正文及图片引用检查通过；第三组 **10/10**、原第二组 **10/10** 定点通过。第三组分页表仍为 **409** 个，合并后从 **359** 变为 **358** 个；前两组分别保持 **298/269**、**494/429** 个分页 / 合并表。逐页结构和单元格内容对照仅在目标第 71–72 页产生预期变化，其他 **59 份文档表格不变**。补修前后 60 份、两种模式共 **120/120** 组全文字符多重集合相同，记录只是回到正确结构，未增加或丢失文字。

最终源码使用固定 Rust 1.96.1 完成格式检查、两遍严格 Clippy；无默认特性规则测试 **382 项**、工作区含 test-hooks 测试 **612 项**通过，保留 1 项既有忽略。ASan / libFuzzer 完成 **17,668 次 / 31 秒**，未发现崩溃。

补修性能在所有编译、质量复测与 fuzz 完成后测量。同机同参数 `convert --no-images --allow-partial --json`，与本次补修前冻结的上轮最终二进制对全部 60 份统一预热一轮，再交错运行五轮；预热的 120 次调用单独保存，不进入统计，正式统计共 **600 次**完整进程调用。每份取五次中位数后汇总。基线摘要为 `1e95a71604da1a82d94084c9305a4dbf811466544158d3b709fa0c6ff0d03fb0`，候选摘要为 `24ece680f9de940585c4b0c1f275d296b4c5733e7ff971449bb68e19fdcd81dc`，后者与三组最终质量运行一致。

| 语料 | 补修前中位数之和 / 秒 | 补修后中位数之和 / 秒 | 变化 |
| --- | ---: | ---: | ---: |
| 新增20份 | 11.806 | 11.853 | +0.40% |
| 原有40份 | 24.652 | 24.632 | -0.08% |
| 全部60份 | 36.458 | 36.485 | +0.07% |

单份中位数变化范围为 **-3.63%～+4.44%**。此结果针对本机这 60 份文档的无图转换，不替代其他机器或 PNG 渲染性能验证。[600次正式记录](../../target/table-audit-round3/followup/final/performance-warm/samples.json)、[120次预热](../../target/table-audit-round3/followup/final/performance-warm/warmups.json)、[分组汇总](../../target/table-audit-round3/followup/final/performance-warm/group-summary.json)、[二进制及逐份中位数](../../target/table-audit-round3/followup/final/performance-warm/summary.json)均已保留。

初次未预热的 360 次测量出现明显轮间波动，例如 SP800-30r1 同一个基线二进制三次分别为 2.17、3.48、1.73 秒。该批新增 20 份汇总 +5.52%，原有 40 份 -0.55%，全部 +1.58%；不把它解释为稳定的规则开销，也不删除异常值。完整[初测记录](../../target/table-audit-round3/followup/final/performance/samples.json)与[初测汇总](../../target/table-audit-round3/followup/final/performance/group-summary.json)保留；后续统一预热并对全部 60 份增加重复次数，没有仅挑选波动样本或有利结果。

补修产物：

- [新增20份台账](../../target/table-audit-round3/followup/final/new20/table-ledger.json)、[10项定点](../../target/table-audit-round3/followup/final/new20/checkpoints.json)、[独立字段对照](../../target/table-audit-round3/followup/final/new20/field-truth.json)、[源码及二进制摘要](../../target/table-audit-round3/followup/final/new20/build.json)。
- [原第一组20份](../../target/table-audit-round3/followup/final/legacy1/table-ledger.json)、[原第二组20份](../../target/table-audit-round3/followup/final/legacy2/table-ledger.json)、[原第二组10项定点](../../target/table-audit-round3/followup/final/legacy2/checkpoints.json)。
- [各页表格变化对照](../../target/table-audit-round3/followup/final/table-changes.json)、[全文字符保留对照](../../target/table-audit-round3/followup/final/text-preservation.json)、[固定工具链检查](../../target/table-audit-round3/followup/final/checks.json)。

## 后续真值扩充与格式边界

跨页表中复杂共享标签、部分空白格的语义延续仍需更多人工真值判断，不能仅凭合法 rowspan 认定完全正确。这些结构问题继续按规则改进项跟踪。

格式边界另行验收：复杂公式的裁图不等于可编辑 LaTeX；图内嵌入的位图小表仍按区域图验收。

## 复现

需要项目固定 Rust 工具链、Python 3.10+ 和 PyMuPDF。使用空输出目录保留旧证据。

```powershell
python tools/benchmarks/tier_table_audit.py prepare --manifest tests/tier-table-round3-20.json --inputs target/table-audit-round3/inputs
cargo build --locked --release -p mdspdf-cli
cargo build --locked --release --manifest-path xtask/layout_probe/Cargo.toml --target-dir target
python tools/benchmarks/tier_table_audit.py scan --manifest tests/tier-table-round3-20.json --inputs target/table-audit-round3/inputs --output target/table-audit-round3/reference-reproduce
python tools/benchmarks/tier_table_audit.py run --manifest tests/tier-table-round3-20.json --inputs target/table-audit-round3/inputs --output target/table-audit-round3/reproduce --probe target/release/layout-probe.exe --jobs 2
python tools/benchmarks/tier_table_audit.py check --output target/table-audit-round3/reproduce --checkpoints tests/tier-table-round3-checkpoints.json
python tools/benchmarks/tier_table_round3_truth.py --output target/table-audit-round3/reproduce
python tools/benchmarks/tier_table_audit.py bench --manifest tests/tier-table-round3-20.json --inputs target/table-audit-round3/inputs --baseline target/table-audit-round3/before/mdspdf.exe --candidate target/release/mdspdf.exe --output target/table-audit-round3/performance-reproduce --repeats 3
cargo fmt --all -- --check
cargo test --locked -p opendataloader-rs --no-default-features
cargo test --locked --workspace --features mdspdf-cli/test-hooks -- --test-threads=1
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks -- -D warnings
python xtask/fuzz.py --target layout_markdown --seconds 30
```

19 项规则回归位于 [table_round3_regressions.rs](../../ports/opendataloader-rs/tests/table_round3_regressions.rs)，无需下载 PDF。真实 PDF 的 [10 个定点场景](../../tests/tier-table-round3-checkpoints.json)和[独立字段对照工具](../../tools/benchmarks/tier_table_round3_truth.py)可以复跑。

上述 `bench` 命令复跑新增 20 份；本机完整 60 份对照使用冻结的 [60 份性能清单](../../target/table-audit-round3/performance-inputs/manifest.json)，将 `--manifest` 换为该清单、`--inputs` 换为 `target/table-audit-round3/performance-inputs` 即可。该目录用原三个输入目录的文件创建本地硬链接，源文件内容及摘要不变。

复现本次两项补修的增量性能时，使用完整 60 份清单，将 `--baseline` 改为 `target/table-audit-round3/followup/before/mdspdf.exe`，增加 `--warmups 1` 并将 `--repeats` 改为 `5`，为 `--output` 指定新的空目录；补修前基线的源码对应关系保存在 [provenance.json](../../target/table-audit-round3/followup/before/provenance.json)。
