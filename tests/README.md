# PDF 基线与 CLI 验收

分档表格专项最新一轮见[第三组 20 份验收](../docs/test/PDF分档表格验收-第三组20份.md)：15 份 Tier 1、5 份 Tier 2，共 745 页；[冻结样本](tier-table-round3-20.json)和[定点检查](tier-table-round3-checkpoints.json)与前两轮独立，报告包含验收边界、共性修复及性能对照。

## M3 三平台发行验收与机器报告

`0.9.0` 三平台发行的完整验收记录见 [M3 验收记录](../docs/M3验收.md)，双平台机器证据归档在 [`tests/m3/`](m3/)：

- 产物依赖与构建元数据：[windows-binary.json](m3/windows-binary.json)、[linux-binary.json](m3/linux-binary.json)、[build-info-x86_64-pc-windows-msvc.json](m3/build-info-x86_64-pc-windows-msvc.json)、[build-info-x86_64-unknown-linux-gnu.json](m3/build-info-x86_64-unknown-linux-gnu.json)
- 并发压力与强杀清理：[windows-stress.json](m3/windows-stress.json)、[linux-stress.json](m3/linux-stress.json)（`xtask/m3_stress.py`、`crates/mdspdf-cli/tests/m3.rs`）
- 3.6 质量门槛与 95 样本一致性：[windows-quality-gate.json](m3/windows-quality-gate.json)、[linux-quality-gate.json](m3/linux-quality-gate.json)、[consistency-win-linux.json](m3/consistency-win-linux.json)（`xtask/m3_consistency.py`）
- 净环境 6 类场景验收：[windows-clean-env.json](m3/windows-clean-env.json)、[linux-clean-env.json](m3/linux-clean-env.json)（`xtask/m3_clean_env.py` 与 `xtask/clean-env/` 下的三平台脚本/配置）
- Windows 控制台代码页 936/65001：[windows-console-cp.json](m3/windows-console-cp.json)（`xtask/m3_console_cp.py`）

常用 M3 复验与打包命令（Linux / macOS 将二进制路径改为 `target/release/mdspdf`）：

```text
python xtask/m3_stress.py --binary target/release/mdspdf.exe --report target/m3/stress.json
python xtask/m3_consistency.py gate --binary target/release/mdspdf.exe --report target/m3/quality-gate.json
python xtask/m3_clean_env.py --binary target/release/mdspdf.exe --pandoc-archive target/downloads/pandoc-3.10-windows-x86_64.zip --report target/m3/clean-env.json
python xtask/m3_console_cp.py --binary target/release/mdspdf.exe --report target/m3/console-cp.json
python xtask/release.py --binary target/release/mdspdf.exe --output-dir target/dist --check
python xtask/source_bundle.py --output-dir target/dist
```

## M1 验收与 Agent 盲测

M1 功能验收由 `crates/mdspdf-cli/tests/m1.rs` 和 `xtask/m1_acceptance.py` 执行，覆盖路由、签名保护、页序、拆分、报告、标准流及真实高级入口。`assets/probe.pdf` 是仓库内的最小文字 PDF，供 `doctor` 和测试复用，不包含外部用户内容。运行命令和实测边界见 [M1 验收记录](../docs/M1验收.md)。

`xtask/native.py --with-qpdf-cli` 可额外构建固定版本 qpdf CLI，仅用于对照检查入口；运行 mdspdf 仍无需独立安装 qpdf。真实引擎验收可用 `--qpdf-reference PATH` 指定该对照程序。五类常用命令回放与独立 Agent 盲测分别记录。

2026-11-22 已实际执行 OpenCode、Claude Code、Codex 的独立新会话盲测，三个宿主统一使用 GLM 5.3 Flash。分项结果、计分约定与复验入口见 [M1 三 Agent 盲测](../docs/test/M1-Agent盲测.md)，机器记录和原始提示词见 [agent-blind/2026-11-22-glm](agent-blind/2026-11-22-glm/results.json)。首条完整交付为 5/15，最多一次帮助调用内交付为 14/15，最终实际结果验证为 15/15；Pandoc 缺失提示及同会话恢复为 3/3。

同日 CLI 修订后，以相同提示词和输入重新执行全新会话盲测：首条完整交付 **11/15（73.3%）**，仍未达到 90% 目标；最多一次帮助内交付 **15/15**，最终实际结果 **15/15**，依赖缺失及同会话恢复 **3/3**。该轮分项见[修订后复测报告](../docs/test/M1-Agent盲测-复测.md)和 [agent-blind/2026-11-22-glm-rerun](agent-blind/2026-11-22-glm-rerun/results.json)，初轮数据保持原样。

2026-11-23 使用最新代码完成第三轮：首条完整交付 **12/15（80%）**，最多一次帮助内交付 **15/15**，最终实际结果 **15/15**，依赖缺失及原会话恢复 **3/3**。仍未达到首次调用 90% 目标；三组拆分均首次通过，剩余首次失败为两组选页和一组信息查询。最新分项见[第三轮报告](../docs/test/M1-Agent盲测-第三轮.md)和 [agent-blind/2026-11-23-glm](agent-blind/2026-11-23-glm/results.json)，前两轮保留。

`xtask/m1_agent_blind.py` 负责准备隔离输入、启动真实 Agent、评分和证据归档。原始会话、逐次命令与文件快照保存在 Git 忽略的 `target/m1-agent-blind/`。凭据与私有运行配置保存在仓库外。

## 全命令 Agent 盲测

2026-12-19 在 Windows 上以三个模型搭配 OpenCode、Claude Code 和 Codex CLI。九组各跑 22 项，共 198 个独立初始会话。189 项常规试次首条通过 **148 项（78.3%）**，一次帮助内通过 **184 项**，最终通过 **188 项**。九项 Pandoc 缺失试次均在原会话恢复并交付了经验证的 DOCX。[盲测方法、各组成绩与计分边界](../docs/test/全命令-Agent盲测-三模型复测.md)

`xtask/agent_audit.rs` 记录实际调用参数、退出码、标准流和每次调用结束时的文件快照。常规任务用首次调用快照和最终产物计分。加解密检查整场实参，基线检查实际操作和目标 JSON 内容。原始会话、快照和逐项机器记录存放在 Git 忽略的 `local-tests/full-agent-blind/`。

2026-12-02 和 2026-12-03 的单模型三客户端数据见[初轮记录](../docs/test/全命令-Agent盲测.md)及[历史复测](../docs/test/全命令-Agent盲测-复测.md)。

## M0 公开 PDF 基线

当前Rust与固定Java规则引擎的可复用采集、汇总入口见[版面对照工具说明](../xtask/layout_probe/README.md)。运行结果写入新的 `target/` 目录，独立于已收集的材料清单与历史归档。

新增材料已单独收集：[新增50份测试材料](pdf-expansion-50/README.md)，编号46–95，共81页；含20份表格、21份Word转换样本（均有参考DOCX，其中11份含表格）。对应[清单](pdf-expansion-50.json)与[校验记录](pdf-expansion-50/validation.json)。原45份基线保持独立，此处仅记录新增材料的收集与完整性校验。

测试集包含 45 份公开 PDF，共 61 页。其中 8 份文字型 PDF 配有参考 Markdown，另有 8 份配有参考 Word（DOCX）。

## 数据来源

| 测试集 | 份数 | 选用内容与参考标注 |
| --- | ---: | --- |
| [OmniDocBench v1.0](https://huggingface.co/datasets/opendatalab/OmniDocBench/blob/f5f559bddf50e36f7f9899d842d0006f13ce8afc/README.md) | 24 | 采用 `ori_pdfs/` 原始单页切片。按同名 `.jpg` 查找 [OmniDocBench.json](https://huggingface.co/datasets/opendatalab/OmniDocBench/blob/f5f559bddf50e36f7f9899d842d0006f13ce8afc/OmniDocBench.json) 中的标注。其中 5 页配有 [v1.0 官方 Markdown 参考稿](https://github.com/opendatalab/OmniDocBench/tree/337cc26965893db3ef53ddc119a6d6bb5bde096f/demo_data/omnidocbench_demo/mds)。原始切片与标注可能存在页眉、页脚等差异，人工复核以 PDF 为准。 |
| [olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench/blob/54a96a6fb6a2bd3b297e59869491db4d3625b711/README.md) | 7 | 使用 `multi_column`、`old_scans` 和 `old_scans_math`，用于检查英文多栏、手写扫描和旧书。按 PDF 相对路径匹配 [各子集 JSONL](https://huggingface.co/datasets/allenai/olmOCR-bench/tree/54a96a6fb6a2bd3b297e59869491db4d3625b711/bench_data) 中的测试用例。 |
| [ExtractBench](https://huggingface.co/datasets/llamaindex/ExtractBench/blob/f9b910906cd7e73cc9eb5379a8d5d935c67b92c4/README.md) | 3 | 从 [short 子集](https://huggingface.co/datasets/llamaindex/ExtractBench/blob/f9b910906cd7e73cc9eb5379a8d5d935c67b92c4/short.jsonl) 选取标有 `source:real` 和 `structure:S3` 的多页文件。上游提供字段参考值，续表版式可对照 PDF 复核。 |
| [READoc](https://github.com/icip-cas/READoc/tree/afa047715184ac319046ce0230a6109cd270e6fc/data) | 3 | 采用 GitHub README 渲染的两份多页 PDF 和一篇双栏论文。上游配对的参考稿分别来自 README 源稿及论文 LaTeX 转写。 [READoc 论文](https://aclanthology.org/2025.findings-acl.1128/) |
| [DocX-Bench](https://zenodo.org/records/22828089) | 6 | 选取带文字层的单页 PDF 和上游同编号的参考 DOCX，覆盖中文公告、合同、表格、图文、中英混排和英文双栏。 |
| [office2pdf Business Golden Mocks](https://github.com/developer0hye/office2pdf/tree/e02eee43b7b96c2666c0d2233c8d77b74d77b144/tests/golden_mocks/business) | 2 | 选取两份两页合成业务文档。参考 DOCX 是上游源文件，PDF 由 Microsoft Word 导出，覆盖技术手册和跨页续表。 |

[样本清单](pdf-baseline.json)记录 PDF、参考 Markdown 和参考 DOCX 的固定来源版本、上游路径及 SHA-256，并列出页数、语言和逐份复核重点。`focus_pages` 从 1 开始。源文件和采集结果保存在 Git 忽略的 `target/` 中。数据集及源文件的使用条件见上游数据卡。

## 样本覆盖

| 类别 | 编号 | 份数 / 页数 | 复核重点 |
| --- | --- | ---: | --- |
| 正文 | 01–06、34–35、38–40、44 | 12 / 15 | 中文段落、标题层级、条款编号、代码示例、中英混排 |
| 多栏 | 07–12、31、37、43 | 9 / 12 | 中英文双栏、通栏标题、双页展开、公式与参考文献 |
| 表格 | 13–18、32、41、45 | 9 / 17 | 单页密集表格、合并单元格、列映射及跨页重复表头 |
| 图文 | 19–24、33、36、42 | 9 / 11 | 横版幻灯片、图注位置、示意图与正文的对应 |
| 扫描和图像页 | 25–30 | 6 / 6 | 5 份无文字层 PDF 的 OCR 提示、1 份带 OCR 文字层的旧书 |

## 下载和采集

在仓库根目录执行。先按[项目 README](../README_ZH.md#从源码构建)构建 release 版本，然后下载固定样本。脚本使用 Python 3.10+ 标准库，首次下载约 36 MB。DocX-Bench 只下载选中 ZIP 条目的字节范围，并校验解压后的文件。PDF 和参考文件使用同一个样本编号和名称，可按扩展名区分。再次执行时会校验并复用已下载的文件。

```text
python xtask/fetch_baseline.py
```

Windows 采集命令

```text
python xtask/baseline.py target/pdf-baseline/inputs --binary target/release/mdspdf.exe --output target/pdf-baseline/windows-with-word
```

Linux 采集命令。使用项目的 glibc 2.35 容器构建时，将二进制路径换成 `target/linux/release/mdspdf`。

```text
python xtask/baseline.py target/pdf-baseline/inputs --binary target/release/mdspdf --output target/pdf-baseline/linux-with-word
```

下载完成后可以断网运行采集。每次采集使用新的输出目录，方便保留多轮结果。单文件的默认超时为 60 秒，可用 `--timeout-seconds` 设置。

## Markdown 对比

带参考稿的样本编号为 23、31–37。用采集目录运行以下命令，Linux 将第一个路径换成实际采集目录。使用自定义下载路径时，用 `--references` 指定该路径。

```text
python xtask/compare_markdown.py target/pdf-baseline/windows-with-word --output target/pdf-baseline/windows-with-word/markdown-diff
```

每份样本会生成实际提取稿 `*.actual.md` 和逐行差异 `*.diff`。差异中 `-` 表示参考稿独有的行，`+` 表示提取稿独有的行。报告按 PDF 的 SHA-256 匹配采集结果，并校验参考 Markdown 的 SHA-256。缺少采集结果或提取失败时，报告注明对应状态，命令返回非零。

比对报告的 `markdown_similarity` 为 0–1 的字符序列相似度，统一 Unicode NFC 并忽略空白，保留字符顺序及 Markdown 和 HTML 标记。它适合定位和跟踪输出变化。页眉页脚、图片链接和等价的表格写法也会影响该值。涉及表格单元格、阅读顺序和图文对应时，以逐行差异和原 PDF 分项复核。

## Word 对比

样本 38–45 在 `target/pdf-baseline/inputs/` 中同时提供 PDF 和同名参考 DOCX，共 8 组、10 页 PDF。M0 的 `baseline` 可采集这些 PDF 的文字提取结果和耗时。PDF → DOCX 的端到端数据由 M2 评估脚本采集。

比对 Word 产物时，按清单的 `review` 检查正文是否可编辑，标题、条款编号和阅读顺序是否正确，表格是否保留为可编辑单元格。分页、分栏、图注和重复表头结合原 PDF 复核。

## 结果复核

1. 打开采集目录的 `summary.csv`，核对是否有 45 行样本记录、每行 `exit_code` 是否为 0、每份 `pages` 是否与清单一致。用 `input` 找到样本，用该行的 `id` 找到对应的 JSON 和日志。
2. 对照清单的重点页和上游标注，复核正文完整性、阅读顺序、表格单元格及图文对应。填写 `text_completeness`、`reading_order`、`table_cells` 和 `layout_notes`，并把异常定位到页码。空白表示尚未评分。
3. 查看样本 25–29 的 `pages_needing_ocr` 是否包含第 1 页。样本 30 结合提取内容检查可搜索的 OCR 文字层。逐份 JSON 还记录了编码异常标志和引擎耗时。

采集退出码 0 表示成功写出该文件的 baseline JSON。质量评分需要逐页对照参考资料。比较耗时时，记录各轮的二进制版本、运行环境和超时设置。

## M2 验收与 Word 对比

```text
cargo test --locked --workspace --features mdspdf-cli/test-hooks
python xtask/m2_acceptance.py --binary target/release/mdspdf.exe --qpdf-reference target/native-build/x86_64-pc-windows-msvc/qpdf/qpdf/qpdf.exe
python xtask/m2_evaluate.py --binary target/release/mdspdf.exe --inputs target/pdf-baseline/inputs --output target/m2/windows
```

`m2.rs` 在启用 test-hooks 时运行真实终端信号测试；依赖本机 Python。设置 `MDSPDF_BASELINE_DIR` 后可运行 `baseline_path_and_decrypted_memory_agree`，核对全部 45 份样本的路径与内存解密结果。

评估脚本保存逐份报告、日志和 `summary.csv`。38–45 的字符召回率按 NFC 归一化并忽略空白，计算参考文字字符多重集合的覆盖比例，不反映字符顺序；同时比较 DOCX 表格数、单元格数和媒体数。`reading_order` 与 `layout_notes` 留给原 PDF / Markdown 的逐页视觉复核。自动评估不把空白列计为通过。

安装了 LibreOffice 时向评估命令添加 `--soffice PATH`，验证 DOCX 可转成 PDF；Windows 仍需在 Word 中人工打开 38–45，记录表格和页眉页脚等版式。M2 历史结果见 [M2 验收记录](../docs/M2验收.md)。

内置模板可用 `python xtask/make_templates.py --pandoc PATH_TO_PANDOC_3_10` 复现，来源版本与文件 SHA-256 保存在 engines.lock。

## PDFium 移植三方基线对比（Stage 6）

现行版本已切换为静态 PDFium + `opendataloader-rs`，可基于冻结的 Stage 0 存档复跑三方量化对比与样本 38–45 DOCX 验证：

```text
python xtask/freeze_stage0.py --verify
python xtask/stage6_baseline.py --binary target/release/mdspdf.exe --jar target/tools/opendataloader-2.5.24/opendataloader-pdf-cli-2.5.24.jar --output target/pdfium-stage6/rerun
```

双平台机器证据归档于 [tests/pdfium-stage6/2026-11-27](pdfium-stage6/2026-11-27/windows-summary.json)，完整对照结论见 [PDFium 移植验收](../docs/PDFium移植验收.md)。
