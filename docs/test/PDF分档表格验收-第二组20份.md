# PDF 分档与表格验收：第二组 20 份

本轮重新选取 20 份公开 PDF，Tier 1 为 15 份、756 页，Tier 2 为 5 份、76 页，共 832 页；与原有 20 份样本的 SHA-256 不重复。保留原有 616 页作为回归，累计覆盖 40 份、1448 页。下载源、页数、生成器和 SHA-256 固定在 [样本清单](../../tests/tier-table-audit-20.json)，PDF 和运行产物保留在本地 `target/`，不提交第三方 PDF。

## 分档与验收口径

| 档位 | 主要文档 | 验收要求 |
| --- | --- | --- |
| Tier 1 | Word / LaTeX 报告、论文正文、标准和参数表 | 正文阅读顺序与表格结构由规则恢复；漏记录、错列、错合并、续表断裂属于规则 Bug。95%+ 是目标，须用人工标注的文本、单元格归属和合并跨度真值计分。 |
| Tier 2 | 原理图、复杂公式较多的文档 | 正文和可识别表格仍按规则处理；图和复杂公式用明确的局部图保真，检查裁图完整、正文未被吞掉、引用可用。 |
| Tier 3 | PPT、海报、复杂信息图 | 明确采用页图或区域图兜底，不承诺还原为可编辑表格或公式。本轮按要求未选 Tier 3 样本。 |

分档按内容适用：一份 Tier 1 参数手册中的引脚图仍需区域图保真。不能把正确裁图算成表格结构正确，也不能把表格拓扑合法或两次输出相同换算成 95% 的语义正确率。本轮没有全文人工单元格真值，**不宣称已达到 95%+**。

## 已修复的共性问题

| 优先级 | 共性问题与修复 | 真实样本证据 |
| --- | --- | --- |
| P0 | 混合页脚中的 `28/93` 未归一，续表被页脚打断。只归一首尾页码分数，保留总页数、文档号和修订号。 | STM32F030 物理页 28–33 合为 72×10；STM32G030 页 31–34 合为 55×10。 |
| P0 | 共线线段按轴排序后，带符号纵向间距把远处原理图线接到表线上。改为对称的实际区间距离。 | F030 页 66 原理图下方的复位参数表恢复为 8×7，Min / Typ / Max 保持独立。 |
| P0 | 实验表的长方法名、引用和缺失值 `-` 被判成正文，导致表体断裂和记录丢失。用多行对齐的数值尾部作为表格证据。 | EMNLP 主论文 1 页 7 的实验表恢复完整基线记录及数值归属。 |
| P1 | 多行共享模型标签与设置列粘连；两行括号补充标签被当成独立方法。只在横线限定的组内按紧凑标签、设置及数值证据恢复列和 rowspan。 | 同页实验表为 11×6，共享模型 rowspan=3；另一表的 IAG (Trivial) / IAG (Inductive) 各 rowspan=2。普通相邻方法名的反例保持独立。 |
| P1 | 两端对齐的正文被误拉成下方单栏提示框的多列表头。对只有单列内容的候选，拒绝非粗体、长完整句充当外置表头。 | NIST SP1270 页 23、28 的正文不再变成伪多列表。 |
| P1 | 图题在上方的引脚图被裁成碎片，内部标签又被误认为数据表；下方真表的标题错误地保护了这些伪表。补齐图题方向，约束图内数据证据与标题归属。 | G030 页 30 完整保留 LQFP48 四边引脚图，同时保留下方 14×4 真表。已查看最终导出的 PNG。 |
| P1 | “日期 / 版本”等短中文表头未被识别，版本数值和单元格中的图号引用被误认成坐标与内部图题。加入中文表头证据，保护密集、有文字列头的数据网格。 | ESP32-C3 中文手册页 69–72 修订表恢复为 22×3 跨页表。 |
| P1 | 二进制码字内部的四位分组空隙被拆成多个字段。以显式位宽表头和至少三条等宽二进制记录约束列细分。 | INA219 页 22 从错误的 18 列恢复为 6 列；180 个二进制字段逐项与源 PDF 比较。含两个完整码字的反例仍会拆列。 |

没有添加文件名、文档 ID、页号或具体厂商词汇分支；真实样本定位只存在于测试清单。规则均有无 PDF 依赖的合成回归用例。

## 架构与性能约束

- 修改集中在页边文本归一、特征预计算、网格与表格提案、R2 仲裁证据；不改 `RawPage.images/lines`，不改 PDFium 提取与渲染。
- `PageFeatures` 仍只构建一次；表格与图表提案器读取上游证据，不互相调用。R1–R5 的执行顺序和一次性物化保持不变。
- 没有在阅读顺序冻结后增删图框或吞并正文。带图与 `--no-images` 共用分析路径。
- 位宽用 `BinaryWordWidth` Newtype 表达，图题方向用枚举表达。没有新依赖、`Arc` 或共享可变状态；新增的记录与码字判定使用借用迭代，不为每个候选数字分配字符串。
- 性能采用同一机器、同一批 20 份 PDF、同样的 release CLI 参数，修复前后交错运行三轮；测量前已等待所有编译、fuzz 和批处理退出。单份取三次中位数，再汇总，避免一次调度噪声决定结论。

共 120 次完整 `convert --no-images --allow-partial --json` 进程调用；20 份文档中位数之和为修复前 **10.552 秒**、修复后 **10.569 秒**，变化 **+0.16%**。单份变化范围为 **−3.18%～+4.72%**，未见超过 5% 的退化；第三轮总耗时分别为 10.475 / 10.470 秒。本轮结果接近，未观察到明显的整体性能退化；这不是对所有文档、机器或 PNG 渲染耗时的保证。

[性能汇总](../../target/table-audit-round2/performance/summary.json) 保留逐份中位数和两个二进制的 SHA-256，[原始 120 次记录](../../target/table-audit-round2/performance/samples.json) 保留每次参数、退出码和耗时。候选二进制哈希与最终全量验收的 `build.json` 一致。

## 最终结果与样本台账

修复前 10 个定点场景全部失败，最终 **10/10 通过**。分页表节点从 499 个变为 497 个；跨页合并后从 472 个变为 432 个，跨页表组从 27 组变为 57 组。这些是节点与分组数量，包含图形误判筛查对象，不能理解为人工真值表的数量或准确率。

| 档位 / 样本 | 页数 | 分页表节点 | 合并后表节点 | 跨页表组 |
| --- | ---: | ---: | ---: | ---: |
| T1 NIST AI600-1 生成式 AI 报告 | 64 | 68 | 50 | 18 |
| T1 NIST CSWP29 / CSF2 | 32 | 3 | 2 | 1 |
| T1 NIST SP1270 偏差报告 | 86 | 4 | 4 | 0 |
| T1 ETSI EN300328 v2.2.2 | 101 | 27 | 27 | 0 |
| T1 EMNLP 2023 main.1 | 14 | 8 | 8 | 0 |
| T1 EMNLP 2023 main.2 | 14 | 1 | 1 | 0 |
| T1 EMNLP 2023 main.3 | 14 | 6 | 6 | 0 |
| T1 EMNLP 2023 main.4 | 15 | 6 | 6 | 0 |
| T1 EMNLP 2023 main.5 | 13 | 11 | 11 | 0 |
| T1 TI ADS1115 | 57 | 41 | 39 | 2 |
| T1 TI INA219 | 38 | 33 | 33 | 0 |
| T1 TI TPS62160 | 42 | 28 | 27 | 1 |
| T1 STM32F030 | 93 | 85 | 70 | 11 |
| T1 STM32G030 | 100 | 98 | 77 | 19 |
| T1 ESP32-C3 中文手册 | 73 | 60 | 53 | 5 |
| T2 ADI MT032 运放模型 | 6 | 0 | 0 | 0 |
| T2 ADI MT033 电压反馈 | 8 | 0 | 0 | 0 |
| T2 ADI MT090 采样保持 | 21 | 1 | 1 | 0 |
| T2 ViT，arXiv 2010.11929v2 | 22 | 10 | 10 | 0 |
| T2 RAG，arXiv 2005.11401v4 | 19 | 7 | 7 | 0 |
| **合计** | **832** | **497** | **432** | **57** |

所有下载链接在冻结清单中。两个 ST 官方链接当时拒绝下载，F030 采用 datasheets.com 公开镜像，G030 采用 CVUT 高校镜像；清单同时保留官方原址，版本和哈希以实际测试文件为准。

- 新 20 份：逐页 / 跨页两种模式的全部表节点拓扑检查和串并行确定性检查通过；402 个导出图片引用均可解析。
- 带图 / 无图导出的可比较页面正文全部一致。INA219 页 36、37 为纯视觉页，无图模式明确跳过并返回退出码 7；带图模式完整导出。没有把跳过页算作文本恢复通过。
- 用独立源 PDF 解析核对 INA219 的 **180/180 个二进制字段**，并核对 NIST AI600-1 左列 **211/211 个行动 ID**，无缺失或额外 ID。后者验证记录编号保留，不证明每条长段落完全正确。
- 原有 20 份 / 616 页重新导出，正文一致性、图片引用和预期退出码检查通过。
- 固定工具链 Rust 1.96.1：`fmt --check` 通过；无默认特性的规则测试 **363 项通过**；当前工作区测试 **580 项通过、1 项既有忽略**；两遍 `-D warnings` Clippy 通过；ASan / libFuzzer 执行 **19,618 次 / 31 秒**，未发现崩溃。

工作区测试计数包含已有本地语料回归；默认忽略的 `baseline_corpus_45_samples_extract_fast_and_classify_scans` 未计入通过数。本轮新增的 12 项测试位于 [table_round2_regressions.rs](../../ports/opendataloader-rs/tests/table_round2_regressions.rs)，无需下载 PDF 即可运行。

最终机器证据：

- [全量表节点台账](../../target/table-audit-round2/verified/table-ledger.json)，含全部跨页表的起止页、行列数和表头。
- [定点回归结果](../../target/table-audit-round2/verified/checkpoints.json)、[自动问题列表](../../target/table-audit-round2/verified/issues.json)、[源码与二进制证明](../../target/table-audit-round2/verified/build.json)。自动问题列表为空，`source_stable=true`。
- [180 个二进制字段比较](../../target/table-audit-round2/verified/binary-cell-truth.json)、[行动 ID 比较](../../target/table-audit-round2/verified/genai-action-id-truth.json)。
- [带图及无图导出目录](../../target/table-audit-round2/verified/convert)、[原有 20 份重跑结果](../../target/table-audit-round2/legacy-verified/results.json)。
- [工作区测试日志](../../local-tests/table-audit-round2/workspace-verified.log)、[默认 Clippy](../../local-tests/table-audit-round2/clippy-default-verified.log)、[test-hooks Clippy](../../local-tests/table-audit-round2/clippy-hooks-verified.log)、[fuzz 日志](../../local-tests/table-audit-round2/fuzz-verified.log)。

## 核查范围与尚未证明的部分

逐页与跨页两种分析模式均递归检查表格，包括列表内与单元格内的嵌套表。检查拓扑、串行/自动并行确定性、带图/无图正文一致性、图片引用与退出码；另用 PyMuPDF 扫描全部 832 页作为独立候选来源。候选可能是图、面板或表的碎片，不能用候选数直接算召回率。

已查看每份文档的两张源页，共 40 张，重点覆盖多级表头、旋转页、引脚表、正文与提示框、原理图与相邻数据表；针对修复点额外查看源页和导出区域图。所有表节点经过自动检查，但没有逐个单元格人工签字，台账中的 `requires_manual_review` 有意保留。

本轮仍有两个明确边界：论文中的单列长提示模板可能导出为段落或代码块，文字保留但未保证恢复为一列表；NIST SP1270 页 36 等复杂信息图的“图或表”语义分类仍需人工复核。后者应采用区域图验收，不能计入结构化表格通过率。Tier 2 也不承诺把裁图中的复杂公式恢复为可编辑 LaTeX。

## 可复现方式

需要项目固定的 Rust 工具链，以及 Python 3.10+ / PyMuPDF。`run` 和 `bench` 要求空输出目录，保留旧证据，拒绝覆盖已有结果。

```powershell
python tools/benchmarks/tier_table_audit.py prepare
cargo build --locked --release -p mdspdf-cli
cargo build --locked --manifest-path xtask/layout_probe/Cargo.toml --target-dir target
python tools/benchmarks/tier_table_audit.py run --output target/table-audit-round2/reproduce --jobs 3
python tools/benchmarks/tier_table_audit.py check --output target/table-audit-round2/reproduce
python tools/benchmarks/tier_table_audit.py scan --output target/table-audit-round2/reference-reproduce
python tools/benchmarks/tier_table_audit.py bench --baseline target/table-audit-round2/before/mdspdf.exe --candidate target/release/mdspdf.exe --output target/table-audit-round2/performance-reproduce --repeats 3
cargo fmt --all -- --check
cargo test --locked -p opendataloader-rs --no-default-features
cargo test --locked --workspace -- --test-threads=1
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks -- -D warnings
python xtask/fuzz.py --target layout_markdown --seconds 30
```

基线来自本轮修改前的 `5956844`，本地冻结了可执行文件，不能用修复后的源码重新构建来冒充基线。运行目录中的 `build.json` 固定产品源码哈希与二进制哈希，`commands.json` 和每次执行的 `.run.json` 保留参数、耗时、退出码。`table-ledger.json` 是全量表节点台账，`checkpoints.json` 对应 [真实 PDF 定点回归](../../tests/tier-table-audit-checkpoints.json)。
