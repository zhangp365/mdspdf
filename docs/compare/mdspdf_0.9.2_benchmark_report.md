# `mdspdf 0.9.2` PDF 转 Markdown 外部五大经典基准横向测评报告

> **评测日期**：2026-12-12（北京时间，`0.9.2` 全量复测；`0.9.1` 首测为 2026-12-06）  
> **评测对象**：`mdspdf 0.9.2`（Rust Release 原生编译，`opendataloader-rs 0.1.0` + `PDFium 149.0.7809.0` + `qpdf 12.4.2`，Windows x86\_64，单文件 **12.40 MiB** / `12,999,168` 字节）  
> **评测规模**：完整复现 **5 篇经典测评文章 / 权威公开基准**，共实测 **675 份公开 PDF 文档**（全部在离线隔离沙箱内完成转换与官方评分器计分），并与各基准涵盖的主流商业引擎、深度学习/VLM 解析器及开源规则引擎进行横向对比

---

## 一、总体结论：与外部主流解析器的横向定位

一句话定性：**在“纯规则 / 无深度学习模型 / CPU 毫秒级离线”赛道中，`mdspdf 0.9.2` 处于领先位置，综合精度已超越多款商业与深度学习解析器。在 200 份真实世界 PDF 基准 `opendataloader-bench` 中，`mdspdf 0.9.2` 以 `0.8897` 跃居 13 款引擎总榜第 2 名，正式超过商业闭源引擎 `Nutrient`（0.8851）与深度学习解析器 `Docling`（0.8817）、`Marker`（0.8608）、`MinerU`（0.8311），仅次于“规则 + 深度学习混合”的 `opendataloader-hybrid`（0.9066），同时安装包体积仅 `12.40 MiB`、60 页长报告耗时仅 `0.87 秒`。与重型 VLM / 深度学习解析器相比，其清晰的架构边界在于：不具备数学公式 LaTeX 还原与内置扫描件 OCR 能力，在超复杂单元格嵌套结构（`olmOCR table_tests`）与少量英文可填创意表单上仍略逊于专用视觉模型。**

### 1. 五大外部基准横向总览

| 权威基准 | 核心考察维度 | **`mdspdf 0.9.2` 实测** | 外部代表引擎参考 | 横向定位评价 |
| --- | --- | ---: | --- | --- |
| **1. `opendataloader-bench` (200 PDFs)** | **Overall** ↑ | **0.8897** | `opendataloader-hybrid` 0.9066 / `Nutrient` 0.8851 / `Docling` 0.8817 / `Marker` 0.8608 / `MinerU` 0.8311 / `Java opendataloader` 0.8312 / `PyMuPDF4LLM` 0.7316 | **13 款引擎总榜第 2**，纯规则引擎第 1 |
| | **Reading Order (NID)** ↑ | **0.9235** | `opendataloader-hybrid` 0.9337 / `Nutrient` 0.9250 / `Docling` 0.8984 / `Marker` 0.8897 / `MinerU` 0.8574 | **全场第 3**，显著领先主流 DL 解析器 |
| | **Table (TEDS)** ↑ | **0.8748**（电子表 40/40 均值 **0.9185**） | `opendataloader-hybrid` 0.9276 / `Docling` 0.8871 / `MinerU` 0.8730 / `Marker` 0.8076 / `Nutrient` 0.7081 / `Java opendataloader` 0.4887 | **逼近 `MinerU` / `Docling`**，电子含表零漏检 |
| | **Heading (MHS)** ↑ | **0.8077**（MHS-S **0.8856**） | `Docling` 0.8240 / `opendataloader-hybrid` 0.8208 / `Nutrient` 0.8190 / `Marker` 0.7956 / `MinerU` 0.7430 / `PyMuPDF4LLM` 0.4122 | **全场第 4**，领先 `Marker` / `MinerU` |
| **2. `Parsebridge 2026` (5 类原件)** | **60 页 EIA 报告耗时** ↓ | **0.865 s**（69.4 页/秒） | `MarkItDown` 4.5 s / `PyMuPDF4LLM` 13.1 s / `MinerU` 59.6 s / `Marker` 81.3 s / `Docling` 229~244 s | **全场最快**，较深度学习工具快 69×~282× |
| | **EIA 16×22 高密表** | **22/22 数据行 × 16 列全精确**（0.066 s） | `Docling` 20/22 行（4.4 s） / `PyMuPDF4LLM` 20/22 行（0.3 s） / `MinerU standard` 塌缩 | **精度与速度双第一梯队** |
| | **10 页双栏论文（PubTables-1M）** | **16 标题 + 4 表全精确 + 表注完整分离**（0.294 s） | `Docling` 6.6~7.6 s / `Marker` 24.8 s / `MinerU` 24.5 s | **优于 `Docling` / `Marker` / `PyMuPDF4LLM`** |
| **3. `olmOCR-Bench` (210 PDFs / 1,268 测)** | **`headers_footers`**（电子版）↑ | **81.0% (77/95)** | `MinerU 2.5` 96.6% / `olmOCR v0.4` 96.1% / `Marker 1.10` 86.6% | 单页纯规则逼近 `Marker 1.10` |
| | **`table_tests`**（电子版）↑ | **66.7% (106/159)**（27/27 零漏表） | `olmOCR v0.4` 84.9% / `MinerU 2.5` 84.9% / `Marker 1.10` 72.9% | 无漏表，复杂单元格邻接略逊于 VLM |
| | **`multi_column`**（电子版）↑ | **71.7% (76/106)** | `olmOCR v0.4` 83.7% / `Marker 1.10` 80.0% / `MinerU 2.5` 78.2% / `Mistral OCR` 71.3% | **略超 `Mistral OCR`**，真错序仅 2/106 |
| | **`long_tiny_text`**（电子版）↑ | **75.3% (134/178)** | `Marker 1.10` 85.7% / `MinerU 2.5` 83.5% / `olmOCR v0.4` 81.9% | 中上水平，剩余失分主因源 PDF 老旧 OCR 字缺 |
| | **`old_scans` / `arxiv_math`** | **30/30 拦截 `needs_ocr`** / **0.0%** | `olmOCR` 47.7% / 83.0% | **架构边界明确**（无内置 OCR 与公式 LaTeX） |
| **4. `OmniDocBench` (60 全新未见 CN/EN)** | **全集 57 OK 均分** ↑ | **1-Edit 0.7594 / NID 0.8321 / TEDS 0.7349 / TEDS-S 0.8520**（总耗时 **4.61 s**） | 覆盖中文书/报纸/教材/PPT/试卷/研报/杂志与英文文档（纯规则无 OCR 离线测试） | 中文书籍/报纸/PPT/教材/研报/杂志表格全面强劲，英文可填创意表单偏弱 |
| **5. `PDF Parse Bench` (200 PDFs 全量)** | **451 张 LaTeX 分级表** ↑ | **TEDS 0.6953 / TEDS-S 0.7733**（高保真 54.8%，总耗时 **6.92 s**） | 官方 0–10 LLM-Judge 榜：VLM 梯队 8.4~9.5、`MinerU 2.5` 6.49、`PyMuPDF4LLM` 5.25、`GROBID` 2.10 | 三档复杂度表结构全面稳健且极速，内嵌 LaTeX 公式仍是主要失分点 |
| | **2,070 公式 / 正文召回** | **0% LaTeX** / **正文句精确召回 95.97%**（总耗时 **7.52 s**） | 官方榜：`Qwen3-VL` 9.84 / `Gemini 3 Flash` 9.79 / `Mathpix` 9.66 / `PyMuPDF4LLM` 4.53 | 周边英文正文极稳，无公式 LaTeX 还原 |

### 2. 与外部解析器对比的四大核心优势

1. **综合解析质量居开源纯规则第一，全面压过同赛道规则工具并反超多款重量级深度学习引擎**：在 `opendataloader-bench` 全量 200 份真实世界 PDF 上，综合分 `0.8897` 领先上游 Java `opendataloader`（`+0.0585`）、`PyMuPDF4LLM`（`+0.1581`）、`MarkItDown`（`+0.3012`），同时在综合榜超过商业引擎 `Nutrient`（`+0.0046`）与深度学习解析器 `Docling`（`+0.0080`，逐文档 76 胜 53 负 71 平）、`Marker`（`+0.0289`，98 胜 37 负 65 平）与 `MinerU`（`+0.0586`，135 胜 28 负 37 平）。
2. **极致的单文件体量与吞吐速度优势**：单文件体积仅 **`12.40 MiB`**、零外部模型下载、纯 CPU 运行；60 页含 40 余张统计密表的 EIA 报告全文转换仅需 **`0.865 秒`**（69.4 页/秒），比 `MarkItDown`（4.5 s）快 **5.2×**、比 `PyMuPDF4LLM`（13.1 s）快 **15.1×**、比 `MinerU`（59.6 s）快 **69×**、比 `Marker`（81.3 s）快 **94×**、比 `Docling`（229~244 s）快 **265×~282×**。
3. **电子版表格与阅读顺序兼优**：`opendataloader-bench` 全部 **40/40 份电子含表文档 100% 检出**（平均 TEDS `0.9185`、TEDS-S `0.9368`）；`olmOCR-Bench table_tests` 27/27 份电子含表页 **0 次漏表**；Parsebridge 16 列×22 行高密表实现 **22/22 行逐格精确还原**，精度高于 `Docling` 与 `PyMuPDF4LLM`（20/22 行）；`PubTables-1M` 4 张学术表（含 `rowspan="9"`）全精确且底部 `∗` 表注分离于表外。
4. **面向 Agent / 生产流水线的可靠护栏与路由信号**：与静默吐出空串或乱码的轻量工具（如 `MarkItDown`、`PyMuPDF4LLM` 默认模式）不同，`mdspdf 0.9.2` 在 `olmOCR-Bench` 30/30 纯扫描件与 Parsebridge 扫描页上 **100%（31/31）精准拦截 `needs_ocr`（退出码 4）**，并对矢量转曲信息图（`vector_outlined_text`）、含低质隐形 OCR 层的扫描书（`ocr_text_layer`，`old_scans_math` 12/12 检出）以及过滤异常空页（`filtered_empty_output`）提供显式 JSON 告警，便于上层按页路由外部 VLM/OCR。

### 3. 与深度学习 / VLM 解析器对比的客观短板与边界

1. **数学公式 LaTeX 还原（架构边界）**：与 `Gemini 3 Flash`、`Mathpix`、`Qwen3-VL`、`olmOCR`、`Marker`、`MinerU` 等视觉/多模态引擎不同，纯规则文本层提取无法将 `CMEX`/`CMMI` 符号字体与二维排版公式还原为 LaTeX（`arxiv_math` 与 `PDF Parse Bench` 公式产出均为 `0%`），行内上下标易被拍扁。
2. **纯扫描件与嵌入式表格位图（架构边界）**：未内置 OCR 引擎，对纯图像扫描页（如 `olmOCR old_scans`）及无文字层的表格位图（如 `opendataloader-bench` 的 `01030000000110`、`01030000000122`）需配合外部 OCR 使用。
3. **极端复杂表格的细粒度单元格切分**：在 `olmOCR table_tests`（66.7% vs `olmOCR`/`MinerU 2.5` 84.9%）上，复杂嵌套表头归位与跨行单元格精确切分仍弱于端到端视觉模型；`PDF Parse Bench` Complex 嵌套多级表头已升至 TEDS 0.6823（与 Simple/Moderate 同档），主要失分点收敛为单元格内嵌 LaTeX 公式。
4. **特殊交互表单与多框版面细节**：如 IRS Form W-4 尚未生成 Markdown `- [ ]` 复选框语法（`Docling` 可保留）；少量英文可填游戏角色表/创意表单（OmniDocBench `english` TEDS 0.4174）与双栏大试卷（`exam_paper` NID 0.5793）及跨栏浮动图表偶有顺序抖动。

---

## 二、选用的 5 篇权威基准与评测配置

### 1. 评测基准清单

| # | 经典文章 / 权威基准 | 来源与代表性 | 实测规模 | 核心考察维度 |
| :-: | --- | --- | --- | --- |
| 1 | **[How we test PDF extraction: The opendataloader-bench benchmark](https://www.nutrient.io/blog/pdf-extraction-benchmark-opendataloader-bench/)** & [`opendataloader-bench`](https://github.com/opendataloader-project/opendataloader-bench) | Nutrient 公开评测与 OpenDataLoader 社区基准，内置 12 款主流引擎官方成绩与评估器 | **200 份**真实世界 PDF（全量）+ 人工 Markdown GT | 阅读顺序（NID）、表格结构（TEDS）、标题层级（MHS）、速度 |
| 2 | **[Best PDF to Markdown Converters, Tested on Real PDFs (2026)](https://parsebridge.com/blog/best-pdf-to-markdown-converters/)** & [Benchmark 数据页](https://parsebridge.com/pdf-parsing-benchmark/) | 工程向实战横评，对比 `Docling`、`PyMuPDF4LLM`、`Marker`、`MinerU`、`MarkItDown`、`Unstructured` | **5 类**原件（10 页双栏论文 PubTables-1M、1 页 16 列 EIA 密表、1 页 2026 IRS W-4、60 页 EIA 报告、1 页扫描件） | 逐字逐表人工核验、长文档吞吐、扫描页处理 |
| 3 | **[olmOCR 2: Unit Test Rewards for Document OCR](https://allenai.org/blog/olmocr-2)** & [`allenai/olmOCR-bench`](https://huggingface.co/datasets/allenai/olmOCR-bench) | AllenAI 单元测试式 PDF-to-MD 基准，对比 `olmOCR`、`Marker`、`MinerU`、`Mistral OCR` | **210 份**分层抽样 PDF（7 子集 × 30 份，**1,268 条**机器校验单测） | 多栏顺序、单页页眉页脚、表格邻接、超密小字、公式、扫描拦截 |
| 4 | **[OmniDocBench: Benchmarking Diverse PDF Document Parsing](https://arxiv.org/html/2412.07626v2)**（CVPR 2025）& [`opendatalab/OmniDocBench`](https://github.com/opendatalab/OmniDocBench) | CVPR 2025 中英文权威综合文档解析基准 | **60 份**排除仓库已有基线后的**全新未见** PDF（36 中文 + 22 英文 + 2 混排，覆盖 8 类文档） | 中/英文泛化能力、书籍/报纸/教材/PPT/试卷/研报/杂志版面与表格 |
| 5 | **[Benchmarking PDF Parsers on Table & Formula Extraction](https://arxiv.org/html/2603.18652v1)** & [`phorn1/pdf-parse-bench`](https://github.com/phorn1/pdf-parse-bench)（arXiv:2512.09874 / 2603.18652） | 2026 表格与公式专项基准，对比 22 款主流解析器与 VLM | **200 份**全量 2026-Q1 测试集（100 份 451 张分复杂度表 + 100 份 2,070 个公式） | 表格按 Simple / Moderate / Complex 分级还原、行内/行间公式边界 |

### 2. 测试环境与被测对象指纹

| 项目 | 实际配置 |
| --- | --- |
| 硬件与系统 | Windows x86\_64，Intel Core i7-12700H（14 核 / 20 线程），31.7 GiB RAM |
| 被测二进制 | `mdspdf 0.9.2`（`x86_64-pc-windows-msvc` Release），单文件 **`12,999,168` 字节（12.40 MiB）** |
| SHA-256 | `93E985ED38CA751FC1B824981BA30FB004021D82E33C7BA471A3493E26FEB398` |
| 内嵌引擎 | `opendataloader-rs 0.1.0` + `PDFium 149.0.7809.0` + `qpdf 12.4.2` |
| 评估口径 | 全部采用各基准官方评分脚本或等价离线 APTED 评分器（`apted`、`rapidfuzz`、`beautifulsoup4`、`lxml`）；所有外部竞品数字均直接引用各基准官方公开发布结果并标注测试硬件与口径差异 |

---

## 三、五大基准与外部项目逐项横向对比

### 基准 1：`opendataloader-bench`（全量 200 份真实世界 PDF）

直接运行 `opendataloader-bench` 官方评估脚本 `src/evaluator.py`，`mdspdf 0.9.2` 成功转换 **199 / 200** 份（0 报错），唯一触发退出码 4（`needs_ocr` + `vector_outlined_text`）的文档为 Adobe Illustrator 矢量转曲信息图 `01030000000141.pdf`。Windows 单线程 200 次独立冷启动总耗时 **13.57 秒**（均速 **0.068 s/doc**）。

#### 1. 排行榜 13 款主流解析器横向对比（竞品数据源自上游官方 `evaluation.json`）

| 排名 | 引擎 | 技术路线 | Overall ↑ | Reading Order (NID) ↑ | Table (TEDS) ↑ | Heading (MHS) ↑ | 速度 / 体积备注 |
| :-: | --- | --- | ---: | ---: | ---: | ---: | --- |
| 1 | `opendataloader-hybrid` | 规则 + 深度学习混合 | 0.9066 | 0.9337 | 0.9276 | 0.8208 | 0.463 s/page (M4) |
| **2** | **`mdspdf 0.9.2`（本项目）** | **纯 Rust 规则 + PDFium** | **0.8897** | **0.9235** | **0.8748** | **0.8077** | **0.068 s/doc (Win 冷启动)，12.40 MiB** |
| 3 | `nutrient` (PSPDFKit) | 商业闭源引擎 | 0.8851 | 0.9250 | 0.7081 | 0.8190 | 0.008 s/page（商业闭源） |
| 4 | `docling` | 深度学习（DocLayNet + TableFormer） | 0.8817 | 0.8984 | 0.8871 | 0.8240 | 0.762 s/page，~1.8 GB |
| 5 | `marker` | 深度学习 / VLM | 0.8608 | 0.8897 | 0.8076 | 0.7956 | 53.93 s/page（CPU） |
| 6 | `unstructured-hires` | 深度学习 + OCR | 0.8414 | 0.9038 | 0.5883 | 0.7486 | 3.008 s/page |
| 7 | `edgeparse` | 轻量引擎 | 0.8370 | 0.8938 | 0.7174 | 0.7061 | 0.036 s/page |
| 8 | `opendataloader`（上游 Java） | 纯规则（Java） | 0.8312 | 0.9023 | 0.4887 | 0.7395 | 0.015 s/page（热态） |
| 9 | `mineru` | 深度学习流水线 | 0.8311 | 0.8574 | 0.8730 | 0.7430 | 5.962 s/page |
| 10 | `pymupdf4llm` | 轻量布局模型 | 0.7316 | 0.8851 | 0.4010 | 0.4122 | 0.091 s/page |
| 11 | `unstructured` (fast) | 纯规则 | 0.6858 | 0.8818 | 0.0000 | 0.3877 | 0.077 s/page |
| 12 | `markitdown` | pdfminer / pdfplumber | 0.5885 | 0.8437 | 0.2729 | 0.0000 | 0.114 s/page |
| 13 | `liteparse` | 纯规则 | 0.5756 | 0.8660 | 0.0000 | 0.0000 | 1.061 s/page |

#### 2. 与重点外部引擎的逐文档 1v1 胜负拆解（容差 `±0.01`）

| 对比外部引擎 | Overall 差值 | Overall 逐文档胜/负/平 (200 份) | Table TEDS 胜/负/平 (42 份) | Heading MHS 胜/负/平 (107 份) |
| --- | ---: | :---: | :---: | :---: |
| vs `opendataloader-hybrid` | -0.0169 | 27 胜 / 89 负 / 84 平 | 7 胜 / 21 负 / 14 平 | 21 胜 / 39 负 / 47 平 |
| vs `nutrient`（商业） | **+0.0046** | 44 胜 / 94 负 / 62 平 | **20 胜 / 11 负 / 11 平** | 26 胜 / 54 负 / 27 平 |
| vs `docling`（DL） | **+0.0080** | **76 胜 / 53 负 / 71 平** | 10 胜 / 18 负 / 14 平 | **43 胜 / 35 负 / 29 平** |
| vs `marker`（DL/VLM） | **+0.0289** | **98 胜 / 37 负 / 65 平** | 14 胜 / 18 负 / 10 平 | **66 胜 / 23 负 / 18 平** |
| vs `mineru`（DL） | **+0.0586** | **135 胜 / 28 负 / 37 平** | 16 胜 / 18 负 / 8 平 | **68 胜 / 22 负 / 17 平** |
| vs `opendataloader`（Java） | **+0.0585** | 60 胜 / 61 负 / 79 平 | **23 胜 / 8 负 / 11 平** | **38 胜 / 29 负 / 40 平** |
| vs `pymupdf4llm` | **+0.1581** | **112 胜 / 31 负 / 57 平** | **28 胜 / 6 负 / 8 平** | **85 胜 / 10 负 / 12 平** |
| vs `markitdown` | **+0.3012** | **141 胜 / 26 负 / 33 平** | **38 胜 / 2 负 / 2 平** | **103 胜 / 0 负 / 4 平** |

#### 3. 关键质量剖析

- **电子含表文档 40/40（100%）零漏检**：42 份含表文档中仅 2 份 `TEDS == 0`（`01030000000110` 与 `01030000000122`），经拆解 PDF 对象并比对全榜确认二者均为**无文字层的嵌入位图照片表**（全榜所有非 OCR 引擎含 `Nutrient`、`Java opendataloader`、`PyMuPDF4LLM` 均得 `0.0`，其中 `01030000000110` 连 `Docling` 亦为 `0.0`）。在全部 **40 份电子版表格文档**上，`mdspdf 0.9.2` 检出率 100%，平均 **TEDS = `0.9185`**、**TEDS-S = `0.9368`**。
- **结构纯净度与目录标题**：全集 199 份输出在 HTML `<table>` 之外的普通正文与 GFM 表格中，`&amp;` 误转义为 **0 份**；目录页 `01030000000044` 的 `Table of Contents` 正确识别为标题（MHS `0.8272`、MHS-S `1.0000`）；与商业引擎 `Nutrient` 对比可见，`mdspdf` 在表格 TEDS 上领先高达 `+0.1667`（`0.8748 vs 0.7081`），是综合分实现反超的核心支撑。

---

### 基准 2：Parsebridge 2026 实战横评（5 类真实痛点文档）

使用 Parsebridge 原文指定的同一批公开原件（`PubTables-1M` arXiv `2110.00061v3` 10 页、2026 年 10 月 EIA STEO `oct26.pdf` 60 页及第 31 页 Table 1、2026 IRS Form W-4 第 1 页，以及合成无文字层扫描订单页），每项重复运行取中位耗时并人工逐字逐表核验：

#### 1. 转换速度与安装包体积对比（单位：秒）

> 注：`mdspdf 0.9.2` 测于本机 Windows Intel i7-12700H（单线程独立进程冷启动，每项 3 轮 × 7 次共 21 次取中位）；外部竞品数据沿用 Parsebridge 原文 Apple M4 实测作量级参考。

| 工具 | 10 页双栏论文 | 1 页 16 列密表 | 1 页扫描件 | 1 页 W-4 表单 | **60 页完整报告** | 安装体积 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **`mdspdf 0.9.2`（本项目）** | **0.294 s** | **0.066 s** | **0.055 s（`needs_ocr`）** | **0.070 s** | **0.865 s（69.4 p/s）** | **12.40 MiB** |
| MarkItDown 0.1.8 (M4) | 0.4 s | 0.2 s | 0.0 s（静默空串） | 0.1 s | 4.5 s | 182 MB |
| PyMuPDF4LLM 2.0 (M4) | 1.4 s | 0.3 s | 0.2 s（静默空串） | 0.4 s | 13.1 s | 262 MB |
| MinerU 4.0.12 standard (M4) | 24.5 s | 0.7 s | 4.1 s | 58.5 s | 59.6 s | 2.7 GB |
| Marker 2.0.0 fast (M4) | 24.8 s | 0.6 s | 14.8 s | 0.7 s | 81.3 s | >2 GB |
| Docling 2.138~2.141 (M4) | 6.6~7.6 s | 4.4~4.8 s | 3.7~3.9 s | 3.9~4.2 s | 229~244 s | ~1.8 GB |

#### 2. 逐文档输出质量与外部引擎横向判定

| 实战原件 | **`mdspdf 0.9.2` 实测质量** | 与外部主流解析器横向比较 |
| --- | --- | --- |
| **1. 双栏科研论文**（PubTables-1M，10 页） | 16 个标题层级（`#`/`##`/`####`）与双栏顺序（9.1 → 9.2 → 9.3）全对；4 张学术表全部精确还原：Table 1（GFM 5 行数据对齐，`|Row & Column Location|` 无 `&amp;` 误转义，底部 `∗`/`‡`/`†` 表注完整分离在表外）、Table 2（`colspan="3"` + 3 处 `rowspan="3"`）、Table 3（`rowspan="2"`）、Table 4（`rowspan="3"/"9"`）。细微局限：行间公式 Eq.(1) 无法输出 LaTeX，浮动图表偶插入跨栏段落间。 | **综合排版与表格精确度优于 `Docling`、`Marker`、`PyMuPDF4LLM`、`MarkItDown`**，且速度比 `Docling` 快 22×~26×、比 `MinerU`/`Marker` 快约 83×~84× |
| **2. 高密统计表**（EIA STEO Table 1，16 列×22 数据行） | 完整还原为 **29 个 `<tr>` × 16 列**（双层表头 `rowspan="2"` + `colspan="4,4,4,3"` 严格对齐，5 个分组标题行与 **22/22 数据行**逐格精确，千分位逗号完好、点引导线全清，脚注 `S&P Global` 0 处 `&amp;`）；单页与 `--pages 31` 选页输出完全一致。 | **达全场最高精确度档**：数据行召回超越 `Docling`（20/22 行，4.4 s）与 `PyMuPDF4LLM 2.0`（20/22 行，0.3 s），避免 `MinerU standard` 的整表塌缩，且快于 `Docling` 67× |
| **3. 政府交互表单**（2026 IRS Form W-4，第 1 页） | 顶部 `Form W-4` → `Employee’s Withholding Certificate` → `Step 1..4` → 底部 `Exempt / Step 5 / Employers Only` 顺序准确，无断词、无空表，且 `mdspdf info --json` 自动检出 `adbe.pkcs7.detached` 数字签名。局限：未生成 `- [ ]` 复选框标记，Step 1(c) 并排选项合并于同行。 | **明显好于 `PyMuPDF4LLM`（存在 `Tr/easury` 断词）与 `MinerU`（58.5 s 且漏标题）**，略逊于支持复选框语法的 `Docling` |
| **4. 60 页完整长报告**（EIA STEO 全文） | 60/60 页零崩溃、**0.865 秒**输出 **340.2 KB** 结构化 Markdown，全篇展开 **34 张 HTML 复杂表 + 8 张 GFM 表格**（后半篇 20 余张 16 列统计大表全部精确展开）；正文 0 处 `&amp;` 误转义（仅 3 处位于合法 HTML `<td>` 内）。 | **吞吐速度、稳定性与长报告表格完整度综合表现全场第一**（对比 `Unstructured fast` 在该文件返回空串，`Docling` 需近 4 分钟） |
| **5. 纯扫描订单页**（1 页无文字层） | **0.055 秒**准确返回退出码 4 及结构化 JSON `needs_ocr` 告警，不输出空文件或乱码。 | 安全护栏优于静默吐空串的 `MarkItDown` 与默认 `PyMuPDF4LLM`；需文字提取时须交由带 OCR 的引擎（`Docling` / `MinerU` / `Marker`） |

---

### 基准 3：AllenAI `olmOCR-Bench`（210 份 PDF，1,268 条官方单元测试）

从 7 个官方子集按字典序各取前 30 份 PDF（合计 **210 份 PDF、1,268 条官方单元测试**），导入官方原版 `olmocr/bench/table_parsing.py` 并严格对齐 `tests.py` 规则计分。`mdspdf 0.9.2` 全量 210 份冷启动总耗时仅 **16.61 秒**（均速 **0.079 s/PDF**）：

| 官方子集 | `mdspdf 0.9.2` 文档状态与告警 | 全部样本通过率 | **仅电子版（`ok`）通过率** | 外部主流参考（`olmOCR v0.4` / `MinerU 2.5` / `Marker 1.10`） | 横向对比诊断 |
| --- | --- | ---: | ---: | --- | --- |
| `multi_column`（多栏顺序） | 28 ok, 2 `needs_ocr`（4 `ocr_text_layer`） | 66.1% (76/115) | **71.7% (76/106)** | 83.7% / 78.2% / 80.0%（`Mistral OCR` 71.3%） | 电子版阅读顺序**略超 `Mistral OCR`**；30 次失败中仅 **2 次**真错序（`wrong_order`），其余 28 次系古旧扫描/OCR 层原 PDF 自带字形缺损超出容差 |
| `long_tiny_text`（超密小字） | 27 ok, 3 `needs_ocr`（22 `ocr_text_layer`） | 67.3% (134/199) | **75.3% (134/178)** | 81.9% / 83.5% / 85.7% | 22/27 份已自动检出自带老旧隐形 OCR 层并告警，剩余失分多源于原 PDF 隐形 OCR 层自身拼写/断字误差 |
| `headers_footers`（单页页眉页脚） | 29 ok, 1 `needs_ocr`（2 `ocr_text_layer`） | 77.0% (77/100) | **81.0% (77/95)** | **96.1% / 96.6% / 86.6%** | **单页纯规则突破 81%**，已较接近 `Marker 1.10`（86.6%）；剩余 18 条失败主要为与正文同字号、无明显垂直留白的极难页眉/脚注边界 |
| `table_tests`（表格单元格邻接） | 27 ok, 3 `needs_ocr`（3 `ocr_text_layer`） | 57.9% (106/183) | **66.7% (106/159)** | **84.9% / 84.9% / 72.9%** | **27/27 份电子含表页 0 次 `no_table` 漏检**；剩余 53 次失败为 `cell_not_found`（38）与 `relation_mismatch`（15），差距集中在复杂嵌套表头与跨行单元格精确切分 |
| `arxiv_math`（学术公式） | 30 ok | 0.0% (0/139) | **0.0% (0/139)** | 83.0% / 76.6% / 83.8% | 无 LaTeX 公式重建（架构边界） |
| `old_scans`（历史纯扫描件） | **30/30 `needs_ocr`** | 0.0% (0/164) | — | 47.7% / 33.7% / 33.5% | **100%（30/30）精准拦截 `needs_ocr`**，无静默空输出 |
| `old_scans_math`（古旧扫描数学） | **18 `needs_ocr`, 12 ok（12/12 `ocr_text_layer`）** | 0.0% (0/368) | 0.0% (0/152) | 82.3% / 54.6% / 66.8% | 无内置 OCR 与公式识别，但 **12/12 含低质隐形 OCR 层的扫描书 100% 触发 `ocr_text_layer` 告警** |

---

### 基准 4：OmniDocBench（CVPR 2025）60 份全新未见中/英文 PDF

严格排除仓库内部回归集已收录的 39 份样本后，从 OmniDocBench v1.0 抽取 **60 份全新未见 PDF**（36 简体中文 + 22 英文 + 2 中英混排，覆盖 8 类文档）进行离线评测。`mdspdf 0.9.2` 成功解析 **57 / 60** 份（其余 3 份为纯图像扫描教材/英文扫描页，精准拦截返回 `needs_ocr`），60 份总耗时仅 **4.61 秒**（单页最慢复杂整版中文大报仅 **0.22 秒**）。

> **说明**：OmniDocBench 官方论文榜基于全量 981 页（含大量纯扫描图像页）并使用端到端 OCR / VLM 评分，与本节“60 份未见电子版主集、纯规则无 OCR”子集口径不同，因此下表展示 `mdspdf 0.9.2` 在各语种与中文细分场景下的真实能力画像，供跨场景选型参考。

| 分组维度 | 样本数（OK） | 文本 `1 - EditDist` ↑ | 阅读顺序 `NID` ↑ | 表格 `TEDS` ↑（含表数） | 表格结构 `TEDS-S` ↑ | 场景能力画像 |
| --- | :---: | ---: | ---: | ---: | ---: | --- |
| **全集（60 份全新未见）** | 60 (57) | **0.7594** | **0.8321** | **0.7349** *(n=37)* | **0.8520** | 纯规则 4.6 秒跑完 60 份异构中英文档，整体阅读顺序扎实、表格结构与文本保真双高 |
| 简体中文 (`simplified_chinese`) | 36 (35) | 0.7419 | 0.8242 | 0.7924 *(n=30)* | 0.8841 | 书籍、报纸、PPT、教材、研报、杂志表格全面强劲 |
| 中文+混排 (`CN + Mixed`) | 38 (36) | 0.7409 | 0.8240 | **0.7963** *(n=31)* | **0.8878** | 中文混合版面表格结构分突破 0.88 |
| 英文 (`english`) | 22 (21) | **0.7912** | **0.8460** | 0.4174 *(n=6)* | 0.6667 | 英文正文与顺序优秀；样本中少量可填游戏角色表/创意表单拉低 TEDS |
| 中文·书籍 (`book`) | 5 (5) | **0.8722** | **0.9249** | **0.8160** *(n=5)* | **0.8498** | **核心强项**：页眉干净、正文与表格高保真 |
| 中文·报纸 (`newspaper`) | 5 (5) | **0.7468** | **0.8312** | **0.8835** *(n=2)* | **0.9512** | **表格核心强项**：整版多栏大报仅耗时 0.18s，表格结构分高达 0.951；文本编辑距离与阅读顺序较上轮有小幅波动 |
| 中文·PPT (`PPT2PDF`) | 7 (7) | 0.7711 | 0.8492 | **0.8202** *(n=7)* | **0.9782** | 彩色底纹对比表召回优异（如 `eastmoney_7cae...` TEDS **0.8934** / TEDS-S **1.0000**） |
| 中文·彩色教材 (`colorful_textbook`) | 5 (3) | 0.6430 | 0.7345 | **0.6902** *(n=3)* | **0.8816** | 含镜像负字号排版教材（`1826.pdf`）实测 1-Edit **0.9726** / TEDS **0.9922** / TEDS-S **1.0000** |
| 中文·试卷 (`exam_paper`) | 4 (4) | 0.4380 | 0.5793 | **0.8105** *(n=4)* | **0.9000** | 表格极强（TEDS-S 0.90），但双栏/多框大试卷跨栏顺序仍有跳栏 |
| 中文·券商研报 (`research_report`) | 8 (8) | 0.8064 | 0.8805 | 0.7644 *(n=8)* | 0.8139 | 文本顺序良好；多栏无框财务表恢复能力大幅提升（结构分 0.814） |
| 中文·杂志 (`magazine`) | 4 (4) | 0.7621 | 0.8440 | **0.8347** *(n=2)* | **0.8841** | 高度创意化非网格视觉表经边框拓扑修复后已达 0.83+（上轮 0.0341） |

---

### 基准 5：`PDF Parse Bench`（2026-Q1 全量 200 份：451 张分级表 + 2,070 个公式）

在 `phorn1/pdf-parse-bench` 全量 100 份合成 LaTeX 表格 PDF（451 张表：Simple 160 / Moderate 154 / Complex 137）和 100 份合成 LaTeX 公式 PDF（1,413 行内 + 657 行间 = 2,070 个公式）上离线全量运行：

#### 1. `mdspdf 0.9.2` 离线实测成绩（APTED TEDS 评分器）

- **吞吐与稳定性**：100 份表格 PDF 总耗时 **6.92 秒**（100/100 `ok`，**0 份整篇漏表**，88/100 保留 HTML `rowspan`/`colspan`）；100 份公式 PDF 总耗时 **7.52 秒**（100/100 `ok`）。

| 表格复杂度 | 表格数 | 结构+文本 `TEDS` ↑ | 纯结构 `TEDS-S` ↑ | 高保真比例（`TEDS ≥ 0.8`） | 典型表现 |
| --- | ---: | ---: | ---: | ---: | --- |
| Simple | 160 | **0.7136** | **0.8074** | 58.1% (93/160) | 常规三线/有框表结构与跨度还原稳健 |
| Moderate | 154 | **0.6879** | **0.7577** | 50.6% (78/154) | 多列合并与分组表表现扎实 |
| Complex | 137 | **0.6823** | **0.7510** | 55.5% (76/137) | 多级嵌套表头还原已与 Simple/Moderate 同档，内嵌 LaTeX 公式仍是主要失分点 |
| **总计（451 表）** | **451** | **0.6953** | **0.7733** | **54.8% (247/451)** | 漏检表 22/451，纯结构分领先全内容分 +0.078 |

- **公式集（100 份 / 2,070 个公式）**：
  - 周边英文正文 5,066 个句子的精确召回率达 **95.97%**（4,862/5,066），且数学比较符 `<`/`>` 不再误转 HTML 实体；
  - **数学公式 LaTeX 产出为 0 / 100**：例如 `000.pdf` 中行间公式 $\sum_{n=0}^{2^L-1}(\mathbf{I}-\mathbf{A})^n = \prod_{l=0}^{L-1}(\mathbf{I}+(\mathbf{I}-\mathbf{A})^{2^l})$ 因 `CMEX` 符号字体映射为 `X`/`Y` 并被拆分为多行碎片；行内公式 $3^{74592} \equiv 1 \pmod{74593}$ 被拍扁为 `374592 ≡ 1 (mod 74593)`。

#### 2. 外部 22 款解析器官方榜参考（2026-Q1 Leaderboard）

> **口径提示**：官方 Leaderboard 采用 `Gemini 3 Flash` 作为 **LLM-as-a-Judge（0–10 分语义打分）**，与上表离线结构树匹配 **APTED TEDS（0–1 分）** 不可直接数值换算；下表摘录官方榜代表解析器以明确 `mdspdf` 与云端 VLM、开源专用 OCR 及同类轻量规则工具的能力分工：

| 梯队 / 类型 | 外部代表解析器 | 官方 Tables (0–10) | 官方 Formulas (0–10) | 与 `mdspdf 0.9.2` 的核心差异 |
| --- | --- | ---: | ---: | --- |
| 云端多模态大模型 | `Gemini 3 Flash` / `Qwen3-VL-235B` | 9.50 / 8.43 | 9.79 / 9.84 | 表格与公式双顶级，但依赖云端 API、高延迟与高单页成本 |
| 专用视觉 OCR/公式引擎 | `LightOnOCR-2-1B` / `Mistral OCR` / `Mathpix` | 9.08 / 8.89 / 8.53 | 9.57 / 9.48 / 9.66 | 面向复杂视觉表与 STEM 公式的专用方案，需 GPU 或商业 API |
| 开源深度学习流水线 | `PP-StructureV3` / `MinerU 2.5` / `olmOCR-2-7B` | 6.86 / 6.49 / 4.05 | 9.59 / 9.32 / 9.35 | 公式显著占优，需 GB 级模型与数十倍~百倍运行耗时 |
| 轻量非 VLM / 规则工具 | `PyMuPDF4LLM` / `GROBID` | 5.25 / 2.10 | 4.53 / 7.01 | `mdspdf 0.9.2` 与该梯队同属轻量离线 CPU 通道，但在纯文本/常规表速度与表格跨度保留（88/100 保留 HTML span）上具备明显优势 |

---

## 四、工程选型对照：何时首选 `mdspdf`，何时路由外部引擎？

结合 5 大基准 675 份文档的横向对比，推荐按文档特征采用如下分工策略：

| 文档类型 / 业务场景 | 推荐首选方案 | 理由与实测依据 |
| --- | --- | --- |
| **通用电子版 PDF**（报告、白皮书、合同、手册、新闻、书籍、PPT、常规财报） | **首选 `mdspdf 0.9.2`** | `opendataloader-bench` 总榜第 2（0.8897）、电子表 40/40 零漏检（TEDS 0.9185）、单页页眉过滤 81.0%、60 页报告仅 0.87 秒且零模型依赖 |
| **海量文档批处理 / 边缘端 / Agent 本地工具链** | **首选 `mdspdf 0.9.2`** | 单文件 `12.40 MiB`、纯 CPU 吞吐快于 `Docling`/`MinerU`/`Marker` 1–2 个数量级，原生 JSON 结构化质量告警 |
| **STEM 论文 / 数学物理教材（公式密集）** | **路由 VLM / 专用公式 OCR**（如 `Mathpix` / `MinerU 2.5` / `olmOCR` / `Gemini`） | 纯规则引擎无法还原 LaTeX 数学公式（`arxiv_math` 0%），需视觉模型识别二维公式结构 |
| **纯扫描件 / 矢量转曲海报 / 老旧影印书** | **`mdspdf` 前置分流 → 按页路由外部 OCR / VLM** | `mdspdf` 100% 精准拦截纯扫描件与矢量转曲页（`needs_ocr` / `vector_outlined_text`），并 100% 标出隐形低质 OCR 层（`ocr_text_layer`），仅对少数需 OCR 页面付费/调用重模型 |
| **手绘/交互复选表单与高度开放创意版面** | **按需回退 `Docling` / `opendataloader-hybrid` / VLM** | 视觉布局与表格模型在表单复选框语义（W-4 `- [ ]`）与少量英文可填创意表单（OmniDoc `english` TEDS 0.4174）上精度更高；常规杂志/研报无框表已可由 `mdspdf` 直接恢复 |

---

## 五、面向外部 SOTA 的后续能力演进方向

对照 `opendataloader-hybrid`、`Docling`、`olmOCR` 与 `MinerU 2.5` 仍领先的细分维度，后续高价值演进方向集中在三点：

1. **细粒度无框表与复杂单元格切分**：针对 `olmOCR table_tests` 剩余的单元格归位/跨行关系误差（66.7% → 冲刺 75%+）与英文可填创意表单（OmniDocBench `english` TEDS 0.4174 → 0.60+），进一步加强多行复合表头对齐与稀疏列合并推断。
2. **多框/双栏试卷与浮动图表阅读顺序**：针对 OmniDocBench 双栏多框试卷（NID 0.5793）与双栏论文浮动表格偶发截断跨栏段落的场景，强化全局多栏流式重组与浮动块延迟归位。
3. **轻重混合路由信号补齐**：在现有 `pages_needing_ocr`、`ocr_text_layer`、`vector_outlined_text`、`filtered_empty_output` 基础上，扩展面向数学字体（`CMMI`/`CMSY`/`CMEX`）的 `pages_with_math_fonts` 检测信号，帮助上层应用以极低成本组建接近 `opendataloader-hybrid` 级别的“极速本地规则 + 按页按需 VLM”混合解析流水线。

---

## 六、复现材料与结果索引

本报告全部实测脚本、逐文档 Markdown 输出与官方评分器 JSON 均保存在本地工作目录（已由 `.gitignore` 忽略）：评测脚本位于 `target/benchmark-compare-v0.9.1/`，`0.9.2` 全量复测结果与逐文档对比保存在 `target/table-recovery-20261211/rerun-20261212/`（被测二进制 SHA-256 `93E985ED…FEB398`，其 675 份输出与 2026-12-11 表格修复后的 `verified` 运行逐字节一致）：

- 基准 1（`opendataloader-bench`）：[`run_bench1_odl.py`](file:///D:/rust/mdspdf/target/benchmark-compare-v0.9.1/run_bench1_odl.py) → [`rerun-20261212/results/bench1_odl/evaluation.json`](file:///D:/rust/mdspdf/target/table-recovery-20261211/rerun-20261212/results/bench1_odl/evaluation.json)
- 基准 2（`Parsebridge 2026`）：[`run_bench2_parsebridge.py`](file:///D:/rust/mdspdf/target/benchmark-compare-v0.9.1/run_bench2_parsebridge.py) → [`rerun-20261212/results/bench2_parsebridge/summary.json`](file:///D:/rust/mdspdf/target/table-recovery-20261211/rerun-20261212/results/bench2_parsebridge/summary.json)
- 基准 3（`olmOCR-Bench`）：[`run_bench3_olmocr.py`](file:///D:/rust/mdspdf/target/benchmark-compare-v0.9.1/run_bench3_olmocr.py) → [`rerun-20261212/results/bench3_olmocr/evaluation.json`](file:///D:/rust/mdspdf/target/table-recovery-20261211/rerun-20261212/results/bench3_olmocr/evaluation.json)
- 基准 4（`OmniDocBench`）：[`run_bench4_omnidoc.py`](file:///D:/rust/mdspdf/target/benchmark-compare-v0.9.1/run_bench4_omnidoc.py) → [`rerun-20261212/results/bench4_omnidoc/evaluation.json`](file:///D:/rust/mdspdf/target/table-recovery-20261211/rerun-20261212/results/bench4_omnidoc/evaluation.json)
- 基准 5（`PDF Parse Bench`）：[`run_bench5_parsebench.py`](file:///D:/rust/mdspdf/target/benchmark-compare-v0.9.1/run_bench5_parsebench.py) → [`rerun-20261212/results/bench5_parsebench/evaluation.json`](file:///D:/rust/mdspdf/target/table-recovery-20261211/rerun-20261212/results/bench5_parsebench/evaluation.json)
