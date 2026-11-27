# PDFium 与版面引擎移植验收（Stage 6）

验收日期：2026-11-27。本文记录按 [PDFium与版面引擎移植方案.md](PDFium与版面引擎移植方案.md) 完成 Stage 0–6 后的三方基线量化对比、双平台打包与自动化验收、架构审查结果，以及面向 M3 `mdspdf licenses` 的第三方许可发行材料收口情况。

## 1. 验收结论与架构合理性审查

**总体结论：通过。** 静态链接 `PDFium 149.0.7809.0` + 纯 Rust 版面分析引擎 `opendataloader-rs 0.1.0` 已直接替换 `engine-inspector`（仓库内零 `pdf-inspector` / `engine-inspector` 残留），在 Windows x64 与 Linux x86_64（Ubuntu 22.04 / `GLIBC <= 2.35`）均实现单二进制、零外部 PDF/C++/GCC 运行库依赖，且单二进制体积较 M2 `pdf-inspector` 版本**不增反减**。

### 1.1 架构约束核查（对照 `AGENTS.md` 与移植方案第 3 节）

| 审查维度 | 核查结果 | 证据 |
| --- | --- | --- |
| 模块隔离与零反向依赖 | 通过 | `ports/opendataloader-rs` 对 `mdspdf-core` 及外部 Rust crate 均为 **0 依赖**；主仓适配层 [engine-pdfium/src/lib.rs](../crates/engine-pdfium/src/lib.rs) 仅 **69 行**（满足 60–100 行目标） |
| 无全局可变状态 / 无 `Arc` 滥用 | 通过 | 全仓 `ports/opendataloader-rs`、`engine-pdfium`、`mdspdf-cli` 检索 `Arc<` 为 **0 处**；页内并行通过 `std::thread::scope` + `std::sync::mpsc` Channel 通信 |
| 类型安全与 Trait 抽象 | 通过 | 使用 `PageIndex`、`Pt`、`FontSize`、`NodeId`、`SelectedPageSlot`、`BBox` 等 Newtype 与 `PdfPrimitiveSource` / `TextExtractor` / `HyphenationPolicy` Trait 表达边界 |
| PDFium 会话生命周期与选页 | 通过 | `handles.rs` 使用进程级 `Once` 单次 `FPDF_InitLibrary()` + `Mutex<()>` 复用会话；超过 64 MiB 切换 `FPDF_LoadCustomDocument` 流式读取；`--pages` 仅抽取选中页面 |
| 表格双模式与 Pandoc AST 桥接 | 通过 | 简单表输出 GFM 管道表，合并格/多块复杂表输出精简内联 HTML `<table>`；`app/bridge.rs` 桥接至 Pandoc AST 保留 `<w:gridSpan>` / `<w:vMerge>` / `<w:br>`，`app/docx.rs` 与 `worker/text.rs` 覆盖 HTML 内容 |
| Stage 6 审查发现与收口修复 | 已修复 | ① 修复 `handles.rs` 在 Linux LP64 下 `u64::from(c_ulong)` 触发的 2 处 `clippy::useless_conversion`；② 清理 `engine-pdfium` 遗留未调用的 `probe_memory`；③ 在 `m2_acceptance.py` 补齐 release 级 `--allow-partial` 验收；④ 修正 `stage6_baseline.py` 锚点核对为 Pandoc 可见文本口径，避免正确转义 `2025\.` 误报缺失 |

代码规模：`ports/opendataloader-rs/src` 共 26,075 行 Rust，`ports/opendataloader-rs/tests` 共 9,159 行测试代码。

---

## 2. 三方基线量化对比

样本集与 Stage 0 完全同源：[tests/pdf-baseline.json](../tests/pdf-baseline.json) 全部 **45 份、61 页**公开样本，输入 PDF、8 份参考 Markdown 与 8 份参考 DOCX 均逐一校验 SHA-256。旧版 `pdf-inspector 1.26.1` 与上游 `opendataloader-pdf 2.5.24`（纯 Java 规则模式，`--hybrid off`）的原始输出直接取自已通过 `freeze_stage0.py --verify` 校验的冻结存档 [tests/pdfium-stage0/2026-11-24](../tests/pdfium-stage0/2026-11-24/README.md)；上游 Java 峰值内存采用同一固定 JAR 在同一宿主机按相同 Win32 Job Object 口径重跑采集。

为避免“内联 HTML 合并表在 Pandoc GFM reader 下只计为 `RawBlock` 而不计入 AST `Table`”的统计盲区，[layout_metrics.py](../xtask/layout_metrics.py) 对三方统一合并统计 GFM 管道表与 HTML `<table>` 块（经 Pandoc `--from=html` 解析行列、单元格及 `rowspan`/`colspan`）。

### 2.1 三方核心指标总览（Windows x64 Release 实测）

| 维度 | `pdf-inspector 1.26.1` | `ODL Java 2.5.24`（规则模式） | `mdspdf`（`PDFium + opendataloader-rs`） |
| --- | ---: | ---: | ---: |
| 45 份提取成功 / 页数一致 | 45 / 45 | 45 / 45 | **45 / 45** |
| 16 份参考稿平均字符覆盖 | 95.77% | 95.87% | **95.87%** |
| 8 份参考 Markdown 平均相似度 | 0.717755 | 0.705928 | **0.883323** |
| 40 份非空样本对 Java 字符覆盖 / 序列相似度 | — | 基准 | **99.89% / 0.9653** |
| 4 份人工阅读顺序锚点通过数 | 2 / 4 | 2 / 4 | **3 / 4** |
| 总表数（GFM / HTML） | 50（50 / 0） | 37（37 / 0） | **34（14 / 20）** |
| 保留合并跨度单元格数（`rowspan`/`colspan` > 1） | 0 | 0 | **69** |
| 参考 DOCX 含表样本单元格平均召回 | 84.85% | 94.95% | **93.94%** |
| 45 号跨页表数 / 30 行 150 格顺序 | 9 张碎表 / 错序 | 2 张按页表 / 正确 | **1 张完整续表 / 150/150 正确** |
| 相邻汉字间空格候选总数（越少越干净） | 807 | 567 | **87**（较 Inspector -89.2%） |
| 扫描件 25–29 检出 / 30 含 OCR 层误报 / 正文误报 | 5/5 / 误报 1 / 误报 2 份 | 未提供 OCR 信号 | **5/5 / 0 误报 / 0 误报** |
| 45 份冷启动墙钟合计 / 中位数 / P95 | 7,122 ms / 69 ms / 861 ms | 71,104 ms / 1,443 ms / 2,327 ms | **4,599 ms / 89 ms / 157 ms** |
| 引擎进程内耗时合计 / 中位数（`elapsed_ms`） | 1,527 ms / 22 ms | 未单列 | **1,407 ms / 21 ms** |
| 整棵进程树峰值内存（中位数 / 最大值） | Stage 0 未采集 | 675.76 MiB / 715.54 MiB | **8.25 MiB / 76.84 MiB**（中位数 -98.8%） |

> 口径说明：Windows 峰值内存由 Win32 Job Object `PeakJobMemoryUsed` 统计，完整包含 `mdspdf` 主进程与调用 PDFium 的 `__worker` 子进程（Java 同口径包含完整 JVM）。字符覆盖仅衡量字符多重集合完整度，不替代结构评分。

### 2.2 八份参考 Markdown 样本逐份相似度

| 样本 | Inspector 相似度 | ODL Java 相似度 | `mdspdf` 相似度 | `mdspdf` 字符覆盖 |
| --- | ---: | ---: | ---: | ---: |
| `23-bank-report-chart-table` | 0.4191 | 0.0806 | **0.7473** | 81.98% |
| `31-art-history-spread` | 0.7434 | 0.9630 | **0.9621** | 99.50% |
| `32-erosion-statistics-table` | 0.3991 | 0.4443 | **0.7372** | 62.61% |
| `33-plant-trial-report` | 0.5344 | 0.5677 | **0.8921** | 94.26% |
| `34-poetry-analysis-slide` | 0.9625 | 0.8257 | **0.9625** | 99.36% |
| `35-mongodb-readme` | 0.8573 | 0.9478 | **0.9725** | 99.15% |
| `36-dune3d-readme` | 0.9005 | 0.8966 | 0.8600 | 99.18% |
| `37-ira-codes-paper` | 0.9258 | 0.9218 | **0.9328** | 98.15% |

说明：`32` 号字符覆盖受原 PDF 全角数字与字体 PUA 小数点映射影响，三方均为 62.61%；结构相似度提升源于合并表头与中文间距改善。

### 2.3 四份人工阅读顺序锚点核对（基于 Pandoc 解析后可见文本）

| 样本 | 验收判据 | Inspector | ODL Java | `mdspdf` |
| --- | --- | --- | --- | --- |
| `07-gazette-two-columns` | 左栏至右栏，方括号小节依次出现 | 通过 | 通过 | **通过** |
| `10-catalog-two-columns` | 左栏 8 门课完成后进入右栏 2 门课 | 通过 | 失败（右栏提前插入） | **通过** |
| `31-art-history-spread` | 左页正文续至右页上半段再进第二节 | 失败（右页置前） | 通过 | **通过** |
| `43-word-en-budget-columns` | 正文连续读完后再输出脚注 | 失败（脚注插入且 `2025.` 变列表） | 失败（脚注插入） | 失败（脚注插入；`2025\.` 正确保留为正文） |

### 2.4 重点表格、跨页续表与中文空格专项对照

| 样本 | 表格数（Insp / Java / 新） | 新引擎形态（GFM / HTML / 合并格） | 中文空格候选（Insp / Java / 新） | 关键观察 |
| --- | --- | --- | --- | --- |
| `02-poetry-commentary` | 1 / 1 / **0** | 0 / 0 / 0 | 86 / 13 / **0** | 消除中文诗词误插空格与伪表格 |
| `13-research-office-table` | 1 / 0 / **1** | 0 / 1 / 3 | 44 / 34 / **32** | 修复 Java 默认模式无框通讯表漏检 |
| `14-holdings-dense-table` | 1 / 0 / **1** | 1 / 0 / 0 | 30 / 6 / **0** | 修复 Java 默认模式弱横线持仓表漏检 |
| `15-engineering-grid-table` | 1 / 1 / **1** | 1 / 0 / 0 | 2 / 0 / **0** | 题注在表外，6 列表头与数据行完整 |
| `16-budget-continued-table` | 0 / 0 / **7** | 2 / 5 / 17 | 0 / 0 / 0 | 检出 7 张预算表并保留 17 个合并格 |
| `17-customs-continuation` | 4 / 2 / **5** | 2 / 3 / 21 | 0 / 0 / 0 | 消除 Inspector 第 2–3 页 OCR 误报 |
| `32-erosion-statistics-table` | 1 / 1 / **1** | 0 / 1 / 4 | 25 / 58 / **10** | 保留 4 个合并表头跨度格，中文空格 -82.8% |
| `33-plant-trial-report` | 1 / 1 / **1** | 0 / 1 / 4 | 134 / 25 / **6** | 保留 4 个合并格，中文空格较 Inspector -95.5% |
| `41-word-zh-tax-form` | 3 / 5 / **3** | 0 / 3 / 11 | 9 / 5 / 6 | 3 张主申报表保留 11 处合并格；单格装饰框降级为正文 |
| `45-word-ko-research-table` | 9 / 2 / **1** | 1 / 0 / 0 | 0 / 0 / 0 | 跨页续表合并为单表，30/30 行、150/150 格顺序全对 |

### 2.5 样本 38–45 真实 PDF → DOCX 端到端验证

双平台（Windows Pandoc 3.14 / Linux Pandoc 3.10）对全部 8 份痛点样本执行真实 `mdspdf <pdf> -o <docx> --json`，8/8 通过 ZIP 结构校验且双平台结构指标完全一致：

| 样本 | 自动模板 | DOCX 表数 / 参考 | 单元格 / 参考 | `gridSpan` / `vMerge` / `<w:br>` | 字符召回率 | 单元格召回率 |
| --- | --- | ---: | ---: | --- | ---: | ---: |
| `38-word-zh-market-notice` | `builtin:zh` | 0 / 0 | 0 / 0 | 0 / 0 / 0 | 100.00% | — |
| `39-word-zh-contract-clauses` | `builtin:zh` | 0 / 0 | 0 / 0 | 0 / 0 / 0 | 100.00% | — |
| `40-word-bilingual-references` | `builtin:zh` | 0 / 0 | 0 / 0 | 0 / 0 / 0 | 100.00% | — |
| `41-word-zh-tax-form` | `builtin:zh` | 3 / 6 | 32 / 37 | **11 / 2 / 0** | 98.82% | 81.82% |
| `42-word-zh-engineering-diagram` | `builtin:zh` | 0 / 0（媒体 1） | 0 / 0 | 0 / 0 / 0 | 100.00% | — |
| `43-word-en-budget-columns` | `builtin:default` | 0 / 0 | 0 / 0 | 0 / 0 / 0 | 99.81% | — |
| `44-word-en-technical-manual` | `builtin:default` | 1 / 1 | 8 / 8 | 0 / 0 / 2 | 100.00% | 100.00% |
| `45-word-ko-research-table` | `builtin:default` | **1 / 1** | **155 / 155** | 0 / 0 / 0 | 100.00% | **100.00%** |

> 性能定位记录：`41-word-zh-tax-form` 在 Windows Pandoc 3.14 下 DOCX 写出耗时约 4–8 秒，而在 Linux Pandoc 3.10 下为 1.38 秒；独立计时证实 `mdspdf` 提取仅 16 ms、`gfm→json` 72 ms、`html→json` 58 ms，其余约 3.7 秒来自外部 Pandoc 3.14 DOCX writer 自身处理含大量空格分隔方框字符与 `colspan` 的列宽估算，并非本引擎性能瓶颈。

### 2.6 双平台跨 OS 一致性与 Linux 实测性能

| 指标 | Windows x64（本地） | Linux x86_64（Ubuntu 22.04 Docker） |
| --- | ---: | ---: |
| 45 份全部质量指标（覆盖率/相似度/表格/合并格/锚点/OCR） | 完全一致 | 完全一致 |
| 45 份原始 Markdown 逐字节一致率 | **40 / 45**（88.9%） | 剩余 5 份（`06`/`11`/`17`/`23`/`37`）仅未嵌入系统字体字宽度量差导致极少数单空格/标题级微小差异 |
| 45 份冷启动墙钟总耗时 / 中位数 | 4,599 ms / 89 ms | 10,340 ms / 220 ms（WSL2 宿主机挂载盘 I/O） |
| 引擎进程内耗时合计 / 中位数 | 1,407 ms / 21 ms | 2,694 ms / 51 ms |
| 峰值内存（中位数 / 最大值） | 8.25 MiB / 76.84 MiB（Job Commit） | 11.66 MiB / 78.97 MiB（`ru_maxrss` Peak RSS） |

---

## 3. 双平台自动化验收与动态依赖审计

| 验收项 | Windows x64 | Linux x86_64（Ubuntu 22.04 固定摘要镜像） |
| --- | --- | --- |
| `cargo fmt --all -- --check` | 通过 | 通过 |
| `xtask/sync_licenses.py --check --require-native` | 通过（26 文件，9 组组件） | 通过（26 文件，9 组组件） |
| `test_native_checks.py`（CRT/符号/MSVC/归档安全/许可防漂移） | 5/5 通过 | 5/5 通过 |
| `cargo test -p opendataloader-rs --no-default-features` | 102/102 通过 | 102/102 通过 |
| `cargo clippy --workspace --all-targets`（含/不含 `test-hooks`，`-D warnings`） | 均 0 警告通过 | 均 0 警告通过 |
| `cargo test --workspace --features mdspdf-cli/test-hooks`（含 45 份路径 vs 内存一致） | 202/202 通过（1 ignored） | 202/202 通过（1 ignored） |
| `xtask/check_binary.py --require-pdfium` | 通过：`/MT` 静态 CRT，仅系统 DLL，零 PDFium/qpdf/VC DLL | 通过：仅 `libm`/`libc`/`ld-linux`，最高 **`GLIBC_2.35`**，零动态 C++/GCC/PDFium/qpdf |
| `xtask/acceptance.py`（M0：中文、表格、图片、模板、真实 Pandoc 超时清理） | 通过 | 通过 |
| `xtask/m1_acceptance.py`（M1：路由、选页、拆分、qpdf 对照、Pandoc 高级入口） | 通过 | 通过 |
| `xtask/m2_acceptance.py`（M2+Stage 5/6：加密 R6、内存流、合并格 DOCX、中文全表模板、JPEG+SMask、`--allow-partial`、中文路径） | 43/43 通过（Pandoc 3.14） | 43/43 通过（Pandoc 3.10） |
| 真实终端信号取消（Ctrl+Break / SIGINT 返回 130 + 事务清理） | 通过（`m2.rs`） | 通过（`m2.rs`） |
| 远程 GitHub Actions CI | 未触发（本地仓库无远端 remote） | 未触发（CI 工作流已同步至最新门禁） |

### 单二进制 Release 体积对照（对比 M2 `pdf-inspector`）

| 平台 | M2 旧版（`pdf-inspector 1.26.1`） | Stage 6 新版（静态 `PDFium + opendataloader-rs`） | 净变化 | 新版 SHA-256 |
| --- | ---: | ---: | ---: | --- |
| Windows x64 | 14,026,752 B (13.38 MiB) | **11,894,784 B (11.34 MiB)** | **-2.03 MiB (-15.2%)** | `b450234e6095aa76c14dd74f6031a71441375460b21a2ad0d2a8cff20a6d0962` |
| Linux x86_64 | 18,686,568 B (17.82 MiB) | **14,485,744 B (13.81 MiB)** | **-4.01 MiB (-22.5%)** | `a9b51d04c90bd9c459f1c04e6cddd91aa71dfa4e368f17955f061577daf94bf1` |

---

## 4. 许可证与第三方发行材料收口

已完成项目发行材料的统一归集与校验机制，面向 M3 `mdspdf licenses` 命令开箱就绪：

- 更新移植目录声明：[ports/opendataloader-rs/THIRD_PARTY_NOTICES.md](../ports/opendataloader-rs/THIRD_PARTY_NOTICES.md)，补全 `opendataloader-pdf 2.5.24`（Apache-2.0）、`veraPDF-wcag-algs 1.31.49`（GPL-3.0-or-later OR MPL-2.0）、`PDFium 149.0.7809.0`（BSD-3-Clause AND Apache-2.0）、`kognitos/pdfium-static`（MIT）、PDFium 内置 14 项依赖与 Linux `libc++`/`libc++abi` 符号隔离说明。
- 新建统一发行材料目录 `assets/licenses/`（通过 `.gitattributes` 统一 LF 换行），共 **26 个文件、9 组组件**：
  - [THIRD_PARTY_NOTICES.md](../assets/licenses/THIRD_PARTY_NOTICES.md)：面向最终用户的汇总第三方声明；
  - [manifest.json](../assets/licenses/manifest.json)：机器可读清单（锁定组件版本、SPDX、来源、声明路径与 LF 归一化 SHA-256）；
  - `pdfium/`：合并自 `target/native/<target>/pdfium/LICENSE` 与全部 15 个 `pdfium/licenses/*` 原始文本（已校验 Windows 与 Linux 两套归档归一化内容 100% 一致）；
  - `native/`：合并自 `target/native/<target>/licenses/` 的 `qpdf`、`zlib`、`libjpeg-turbo` 全部 6 个原始许可与 NOTICE；
  - `upstream/`：保留 `opendataloader-pdf` 的 `LICENSE` 与 `NOTICE`（履行 Apache-2.0 第 4(d) 条），以及 `veraPDF-wcag-algs` 的 `LICENSE.MPL`（GPLv3 全文位于根目录 [LICENSE](../LICENSE)）。
- 新增 [xtask/sync_licenses.py](../xtask/sync_licenses.py)（`--sync` / `--check --require-native`），已接入 `xtask/test_native_checks.py`、`.github/workflows/ci.yml` 与 `xtask/ci-linux.sh`，防止未来升级原生依赖时发行许可漂移。

---

## 5. 机器证据存档与复现命令

本轮双平台机器证据归档于 [tests/pdfium-stage6/2026-11-27/](../tests/pdfium-stage6/2026-11-27/)（含 `windows-binary.json`、`linux-binary.json`、`windows-m2-acceptance.json`、`linux-m2-acceptance.json`、`windows-summary.json`、`linux-summary.json`、`reading-order.json` 与 45 份逐份 `samples.csv`）；完整运行日志、逐份 Markdown 与生成的 DOCX 保存在 Git 忽略的 `target/pdfium-stage6/`。

```text
python xtask/freeze_stage0.py --verify
python xtask/sync_licenses.py --check --require-native
python -m unittest discover -s xtask -p "test_native_checks.py"
cargo test --locked -p opendataloader-rs --no-default-features
cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks -- -D warnings
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --features mdspdf-cli/test-hooks
cargo build --locked --release -p mdspdf-cli
python xtask/check_binary.py target/release/mdspdf.exe --require-pdfium
python xtask/acceptance.py --binary target/release/mdspdf.exe
python xtask/m1_acceptance.py --binary target/release/mdspdf.exe --qpdf-reference target/native-build/x86_64-pc-windows-msvc/qpdf/qpdf/qpdf.exe
python xtask/m2_acceptance.py --binary target/release/mdspdf.exe --qpdf-reference target/native-build/x86_64-pc-windows-msvc/qpdf/qpdf/qpdf.exe
python xtask/stage6_baseline.py --binary target/release/mdspdf.exe --jar target/tools/opendataloader-2.5.24/opendataloader-pdf-cli-2.5.24.jar --output target/pdfium-stage6/rerun
```

Linux 完整构建与验收入口为 `bash xtask/ci-linux.sh`（在固定摘要 `ubuntu:22.04` 容器中执行）。

---

## 6. 能力边界与后续 M3 事项

1. **规则模式能力边界**：与 Stage 0 冻结边界一致，纯本地规则引擎不提供纯扫描页 OCR 识别（已 100% 准确报告 `needs_ocr`）、不还原复杂数学公式完整语义、且 43 号双栏跨栏脚注隔离仍留作后续版面演进项。
2. **远程 CI 触发**：当前本地仓库无远端 Git remote，尚未在 GitHub Actions 远端 runner 实跑；`.github/workflows/ci.yml` 已接入全部最新门禁，且 `xtask/native.py` 内置 MSVC ≥ 14.44 前置检查（推送后若 `windows-2022` runner 工具集不足可直接切 `windows-2025`）。
3. **M3 发行承接**：`mdspdf licenses` 命令实现、净环境断网验收、并发压力测试、Windows Microsoft Word 人工打开复核与完整 GPL 对应源码发布归档按规划归入 M3 里程碑。
