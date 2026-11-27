# PDFium 与版面引擎移植方案（替代 `pdf-inspector`）

> 状态：**Stage 0–6 全部实施与双平台验收已完成**（2026-11-27，见 [Stage 0 预研对照](pdfium-layout-预研对照.md)、[Stage 1A 静态联编验收](PDFium-Stage1A验收.md) 与 [PDFium移植验收.md](PDFium移植验收.md)）。静态 `PDFium 149.0.7809.0` + 纯 Rust `opendataloader-rs 0.1.0` 已直接替换 `engine-inspector`，双平台单二进制体积较 M2 分别净减 2.03 MiB / 4.01 MiB，第三方许可发行材料已归集至 `assets/licenses/`。以下保留完整实施路线与验收基线作为技术存档。

---

## 1. 目标与已锁定决策

用 **PDFium（静态链接）+ 纯 Rust 版面分析引擎（移植 `opendataloader-pdf` 与 `veraPDF-wcag-algs` 核心算法）** 直接替换当前的 `engine-inspector`（`pdf-inspector 1.26.1`），在保持 `mdspdf` 单二进制、零外部运行库依赖与 `GPL-3.0-or-later` 合规的前提下，系统性解决真实文档的丢空格、多栏错序、复杂表格崩坏与崩溃问题。

| 决策项 | 锁定结论 |
|---|---|
| 1. PDFium 链接形态 | **静态链接单二进制**（Stage 1A 已实测通过，直接 C FFI，不引入 `pdfium-render`） |
| 2. 引擎切换方式 | **直接切换**（不保留双引擎过渡开关；完成移植后直接替换 `TextExtractor` 并删除 `crates/engine-inspector`） |
| 3. 表格输出策略 | **简单表输出标准 GFM 管道表；含合并单元格（`rowspan > 1` / `colspan > 1`）或多段块的复杂表输出精简内联 HTML `<table>`**；Stage 0 已证实当前 Pandoc GFM 读取不会透传 HTML 表，Stage 5 必须先补 HTML 表到 Pandoc AST 或等价桥接，再验收 DOCX 合并格 |
| 4. 目录与隔离方式 | **主仓独立自包含子目录 `ports/opendataloader-rs/` + `UPSTREAM.toml` 追踪上游 Commit**，对 `mdspdf-core` 零反向依赖 |
| 5. Linux 基线约束 | **`GLIBC <= 2.35`**（Ubuntu 22.04 基线，静态 `libstdc++` / `libgcc` / `libgcc_eh`） |

**明确排除（不做）**：AutoTagging 写回 Tagged PDF（~3,200 行 Java）、Hybrid Docling HTTP 混合服务（~5,000 行 Java）、StructTree 自动生成、PDFium V8/JS 与 XFA 表单引擎、独立 HTML/JSON/标注 PDF 导出器（DOCX/HTML 继续走现有 Pandoc 管道）。

---

## 2. Stage 1A 静态联编已定型基线与审核收口项

### 2.1 已验收落地的静态链接技术方案（来自 `PDFium-Stage1A验收.md`）

| 维度 | 已验证落地方案 | 实测指标 / 证据 |
|---|---|---|
| **PDFium 版本与来源** | `149.0.7809.0`（`chromium/7809`，`kognitos/pdfium-static` 固定提交 `63cd306f`），禁用 V8 / XFA / PartitionAlloc，SHA-256 锁定在 `engines.lock` | `xtask/native.py` 自动校验摘要、平台、版本、归档头、`/MT` 及许可证目录 |
| **FFI 绑定策略** | 放弃 `pdfium-render`（`0.9.6` 静态绑定引用了归档未导出的 `FPDFPage_TransformAnnots`），改用**直接声明所需 C FFI**（`ports/opendataloader-rs/src/pdfium/ffi.rs` + RAII 句柄 `handles.rs`） | 无冗余外部 Rust FFI 依赖，精确控制链接符号面 |
| **JPEG 符号冲突隔离** | 在可控的本项目 `libjpeg-turbo` 源码构建侧为 `jpeg_natural_order`、`jpeg_nbits_table` 加 `mdspdf_qpdf_` 前缀（不修改 Windows COFF/NASM 归档） | 带 `SMask` 真实 JPEG 解码测试像素 checksum 与基线完全一致 |
| **Linux 双 C++ ABI 隔离** | 用固定 Rust 1.96.1 工具链的 `llvm-nm` + `rust-objcopy` 将 `libc++.a` / `libc++abi.a` 全局符号统一加 `mdspdf_pdfium_` 前缀（同步改写三个 ELF 归档，留存 `symbol-renames.txt` 与 `mdspdf-patches.json`）；单独显式链接 `libgcc_eh.a`；使用 Rust 自带 LLD 读取 CREL | 动态依赖仅 `libm.so.6`、`libc.so.6`、`ld-linux-x86-64.so.2`；最高 glibc `2.35`；无 `libstdc++` / `libc++` / `libgcc_s` |
| **Windows CRT 与工具链** | 保持 `/MT`（`MT_StaticRelease`），**要求 MSVC 14.44+**（旧 14.37 缺少 `__std_min_element_f` 等静态 STL 符号） | 动态依赖仅系统 DLL（`GDI32`/`USER32`/`ADVAPI32`/`KERNEL32`/`ntdll`/`bcryptprimitives`），无 VC 运行库 DLL |
| **单二进制体积增量** | Release + thin LTO 最小探针对照 | Windows **+4.28 MiB**（4,489,216 B）；Linux **+4.70 MiB**（4,928,728 B） |
| **CI 与依赖门禁** | `xtask/check_binary.py` 切至 glibc 2.35 并禁动态 PDFium；`.github/workflows/ci.yml` 切至固定摘要 Ubuntu 22.04 镜像 | 本地 Windows + WSL Ubuntu 22.04 共 40 项 workspace 测试 + 负向测试全部通过 |

### 2.2 Stage 1A 审核发现的 5 项必收口风险（纳入后续阶段前置处理）

1. **会话生命周期（Stage 1B 必改）**：当前 `handles.rs` 的 `LibrarySession` 每次调用 `probe()` 都会执行 `FPDF_InitLibrary()` + `FPDF_DestroyLibrary()`。PDFium 在反复 Init/Destroy 场景下易触发内部字体/缓存全局状态异常；**Stage 1B 必须改为进程级单次初始化**（`OnceLock` / `Once` 初始化一次，在 `Mutex<()>` 保护下复用会话，随 worker 进程退出由系统回收）。
2. **远程 CI Windows Runner MSVC 版本核验（Stage 1B 首日核验）**：本地 Windows 使用了隔离下载的 MSVC 14.44 静态 STL，`.github/workflows/ci.yml` 的 `windows-2022` 尚未在远程 GitHub Actions 触发实跑；需立即触发一次 CI 确认 runner 的 MSVC ≥ 14.44（若不足则切 `windows-2025` 并在 `xtask/native.py` 增加 MSVC 版本前置检查）。
3. **上游静态归档供应链备份（Stage 1B/M3 收口）**：`kognitos/pdfium-static` 属第三方维护源，建议在团队可控位置留存对应版本的归档镜像或记录自建最小 GN 编译脚本，防止外部 Release 失效导致 CI 中断。
4. **扩展 FFI 符号的归档存在性预检（Stage 1B 第一步）**：鉴于 Stage 1A 曾出现“头文件有声明、静态归档缺定义”的情况，Stage 1B 动手前先用 `llvm-nm` / `dumpbin /SYMBOLS` 一次性核验原语抽取所需的 ~30 个 `FPDF_*` 符号在双平台静态归档中全部存在。
5. **跨 C++ 运行库异常路径回归（Stage 1B 补测）**：Stage 1A 仅测了简单无效头失败；Stage 1B 需补充“畸形/损坏流 PDF 触发 PDFium 内部深度错误 + qpdf 注入 C++ 异常交替执行”测试，确认 `mdspdf_pdfium_` 隔离后的 `libc++abi` 与 `qpdf` 的 `libstdc++` 在异常展开下互不干扰。

---

## 3. 目录隔离、上游跟踪与核心架构

### 3.1 单目录自包含结构（不采用 Git Submodule）

相比 Git Submodule（高频移植期双仓提交、`--recursive` 克隆与 CI 维护摩擦大），采用**主仓独立子目录 `ports/opendataloader-rs/` + `UPSTREAM.toml` 锁上游 Commit**，对 `mdspdf-core` 保持零反向依赖；未来若要独立开源，可随时通过 `git subtree split --prefix=ports/opendataloader-rs` 无痛抽离。

```text
ports/opendataloader-rs/          # 完整自包含移植目录（对 mdspdf-core 零依赖）
├── Cargo.toml                    # 默认 pdfium feature；--no-default-features 可无原生库秒跑纯 Rust 版面单测
├── UPSTREAM.toml                 # 锁定 opendataloader-pdf 与 veraPDF-wcag-algs 的版本/Commit SHA 与文件映射
├── THIRD_PARTY_NOTICES.md        # PDFium / opendataloader-pdf / veraPDF 版权与许可声明
├── build.rs                      # 链接 target/native/<target>/pdfium 静态归档（Stage 1A 已完成）
├── src/
│   ├── lib.rs                    # 对外稳定入口（文件路径 / &[u8] -> Vec<PageOutput>）
│   ├── model.rs                  # Newtype（PageIndex/Pt/FontSize/BBox/NodeId 等）与不可变原语/AST
│   ├── pdfium/                   # 直接 C FFI、单次初始化会话、原语抽取、扫描页判定
│   ├── layout/                   # 1:1 映射上游 Java processors/ 与 veraPDF 表格模块
│   │   ├── mod.rs                # 管线编排（页面并行 + 跨页顺序归约）
│   │   ├── filter.rs             # ContentFilterProcessor + HiddenTextProcessor
│   │   ├── line.rs               # TextLineProcessor + TextDecorationProcessor（含 CJK 空格策略）
│   │   ├── reading_order.rs      # XYCutPlusPlusSorter
│   │   ├── paragraph.rs          # ParagraphProcessor
│   │   ├── header_footer.rs      # HeaderFooterProcessor
│   │   ├── heading.rs            # TextNodeStatistics + HeadingProcessor + LevelProcessor
│   │   ├── list.rs               # ListProcessor + NumberingStyleNames（含中文编号扩展）
│   │   ├── caption.rs            # CaptionProcessor
│   │   └── table/                # grid.rs（veraPDF 线条构网）/ bordered.rs / cluster.rs（无框聚类）
│   └── markdown.rs               # MarkdownGenerator（简单表 GFM + 合并格内联 HTML <table>）
└── tests/
    ├── support/                  # 纯 Rust 轻量合成 PDF 生成器（pdf_builder.rs）与内存原语构造器
    ├── layout_unit.rs            # 纯内存版面算法单测（--no-default-features 可运行）
    ├── issues_regression.rs      # 对照上游 IssueXXXTest 的合成 PDF 端到端回归集
    └── zh_regression.rs          # 中文排版/表格/编号/多栏专项回归集
```

主项目侧仅新增极薄的 **`crates/engine-pdfium`**（约 60–100 行），负责把 `opendataloader_rs` 适配为 `mdspdf_core::TextExtractor`。

### 3.2 上游升级跟踪机制

1. `ports/opendataloader-rs/UPSTREAM.toml` 记录当前对齐的 `opendataloader-pdf` 与 `veraPDF-wcag-algs` 仓库 URL、版本号、精确 Commit SHA，以及“上游 Java 源码/测试 → 本地 Rust 模块”映射表。
2. 上游发版后，通过 `xtask` 同步脚本浅克隆至 `target/upstream-cache/`，自动输出 `git log <old_sha>..<new_sha> --stat` 中命中 `processors/`、`markdown/` 和 `test/.../issues/` 的变更清单，按清单定向合入对应 Rust 模块与回归用例并更新 `UPSTREAM.toml`。

### 3.3 核心架构约束（严格遵循 `AGENTS.md`）

```mermaid
flowchart LR
    A["输入 PDF（路径或 qpdf 解密内存 &[u8]）"] --> B["src/pdfium（串行抽原语，进程级单次初始化）"]
    B --> C["不可变原语 RawDocument / Vec<RawPage>"]
    C --> D["src/layout 页内阶段（std::thread::scope + Channel 并行）"]
    D --> E["src/layout 跨页阶段（页眉页脚/续表/续列表/标题分级）"]
    E --> F["src/markdown（GFM + 合并格 HTML table）"]
    F --> G["crates/engine-pdfium -> mdspdf_core::TextExtractor"]
```

- **根除全局静态状态**：彻底摒弃 Java 版 `StaticContainers` / `ThreadLocal`，全部数据通过所有权传递；页面节点采用扁平 `Vec<LayoutNode>` + `NodeId(usize)` 索引，避免 `Arc` 滥用。
- **统一坐标系与低分配**：在 `src/pdfium/` 出口统一为 PDF 标准左下角原点、`Pt(f32)` 坐标，`BBox` 为 `Copy` 值类型；热循环复用局部 `Vec` 缓冲；单方法长度控制在 ≤70 行。
- **选页（`--pages`）语义**：仅抽取并分析用户选中的页面（跨页统计、字号众数、页眉页脚检测默认在选中页集合上执行），避免 500 页大文档只抽 1 页时被迫全量扫描。

---

## 4. 全阶段详细实施计划

### Stage 0：前置效果基线存档（已完成，2026-11-24）

- **目标**：用同一批样本建立「现有 `pdf-inspector 1.26.1` vs 上游 `opendataloader-pdf`（纯 Java 规则模式，关闭 `--hybrid`）」的黄金对照基线，量化确认规则版面算法的真实收益上限，并作为 Stage 2–6 移植的自动比对靶标。
- **实施步骤**：
  1. 用当前 `mdspdf baseline` 跑完 `tests/pdf-baseline.json` 的 **45 份 / 61 页**样本（原始 30 份 + 后补 7 份参考稿样本 + 已评审的 8 份 Word 痛点样本），结果存档至 `target/pdf-baseline/inspector-1.26.1/`；
  2. 使用与 `UPSTREAM.toml` 同一 Commit 的官方 `opendataloader-pdf 2.5.24` CLI，导出 `markdown,json`（**显式 `--hybrid off`**）跑同一批 PDF，存档至 `target/pdf-baseline/odl-java-ref/`；
  3. 用 `xtask/compare_markdown.py` 结合人工抽检，按“文字完整率、多栏顺序、表格保真、中文空格、耗时”产出 `docs/pdfium-layout-预研对照.md`；
  4. 同步把痛点 PDF 中可脱敏/合成复现的典型版式提炼为 `zh_regression` 场景清单。
- **验收标准**：明确产出对照报告；若某些极端痛点（如纯图片扫描表、复杂公式）连上游纯规则版也无解，在报告中标明能力边界，避免后续过度调参。

#### Stage 0 完成备注

**八份 Word 的人工总体结论以用户评审为准：OpenDataLoader 的效果远好于 Inspector。** 前次技术检查中列出的残留问题作为后续回归目标。

| 要求 | 完成情况与证据 |
|---|---|
| 全量同源采集 | 两套引擎均 **45/45 成功、页数匹配**；PDF、8 份参考 MD、8 份参考 DOCX 均验 SHA；Java 新采集的 8 份 MD 与用户看过的试转输入 **8/8 逐字节一致** |
| 固定版本与复现 | 新建 `ports/opendataloader-rs/UPSTREAM.toml`，锁定 ODL `v2.5.24 / 3f3e6144…`、veraPDF 算法 `1.31.49 / 70903a42…` 及 JAR/ZIP 摘要；新增 `xtask/stage0_baseline.py`，扩展 `compare_markdown.py --candidate`，保留原参考稿比对接口 |
| 长期存档 | [tests/pdfium-stage0/2026-11-24](../tests/pdfium-stage0/2026-11-24/README.md)：完整 ZIP 共 **1,162 个成员**，含 90 份 MD、全部原始 JSON/日志/515 张 Java 图片、16 份既有 Word，以及 diff、参数控制和探针；有 ZIP/逐文件/旁车 SHA 校验，清理 `target` 不会丢失基线 |
| 五维对照与人工抽检 | 已产出 [pdfium-layout-预研对照.md](pdfium-layout-预研对照.md)：覆盖文字、顺序、表格、中文空格、耗时；附 45 份机器观测、8 份补充源页抽检与 4 份阅读顺序锚点。字符覆盖不代替结构评分 |
| 回归场景与边界 | 报告已提炼 **ZH-01–ZH-14** 合成回归场景，分配至 Stage 1B–5；记录扫描页、公式、无框表、字体映射、脚注和代码的规则模式边界；未提供的知网/私有 PDF 未冒记为已覆盖 |

主要实证：31 号中文跨页展开由“右页在前”恢复为正确主序；45 号由 9 张乱序碎表变成 2 张顺序正确的按页表，30 行 / 150 个数据单元格完全一致。Java 默认规则仍有 10 号课程目录错序、13/14 无框表识别不足等反例，均与收益一起冻结。

**下游前提修正**：真实 Pandoc 3.14 探针表明，内联 HTML 合并表经 `--from=gfm --to=docx` 后得到 **0 张表、文字被丢弃**；同表用 HTML reader 可保留合并格。故表格输出策略已补记 Stage 5 桥接前置要求。Stage 0 仅完成基线和验证，不代表 Stage 2–5 的算法或下游修复已经实现。

---

### Stage 1B：PDFium 完整原语抽取层与扫描页判定（3–4 天）

- **目标**：将 Stage 1A 的最小探针升级为完整的 `RawDocument` 原语提取器，同时收口 Stage 1A 审核发现的 5 项遗留项。
- **详细任务**：
  1. **前置收口**：
     - 触发一次远程 GitHub Actions 验证 `windows-2022` MSVC 版本（不足 14.44 则切 `windows-2025` 并在 `xtask/native.py` 校验版本）；
     - 核验本阶段需新增的全部 ~30 个 `FPDF_*` C 符号在双平台静态归档中均存在定义；
     - 将 `handles.rs` 的 `LibrarySession` 重构为**进程级单次初始化** + `Mutex<()>` 会话锁。
  2. **定义 `src/model.rs` 与 `PdfPrimitiveSource` Trait**：
     - 统一领域 Newtype（`PageIndex`、`Pt`、`FontSize`、`RotationDeg`、`NodeId`、`HeadingLevel`、`BBox`）与 `RawPage { media_box, texts, lines, images, links, stats }`；
     - `layout/` 仅消费 `RawDocument`，不直接感知 PDFium。
  3. **实现四类原语抽取（`src/pdfium/`）**：
     - **文本原语（`TextSpan`）**：用 `FPDFText_CountChars` / `FPDFText_GetUnicode` / `FPDFText_GetCharBox` / `FPDFText_GetLooseCharBox` / `FPDFText_GetFontSize` / `FPDFText_GetFontInfo` / `FPDFText_GetCharAngle` / `FPDFText_GetFillColor` 提取精确字符/连续同样式片段（含旋转角、粗斜体标志、是否缺 Unicode 映射）；
     - **矢量线条（`VectorLine`）**：递归遍历 `FPDFPage_CountObjects` / `FPDFPage_GetObject`（含 `FPDF_PAGEOBJ_FORM` 内嵌 XObject 及其 CTM 矩阵变换），对 `FPDF_PAGEOBJ_PATH` 读取段点与描边/填充矩形，抽取水平线、垂直线与细矩形边框（过滤宽度/高度超出线宽阈值的实心背景色块，保留背景框坐标供后续单元格底色/隐藏字判定）；
     - **图片原语（`ImageBox`）**：遍历 `FPDF_PAGEOBJ_IMAGE`（含 Form 递归）获取页面坐标系下的图片外接框与面积占比；
     - **链接注解（`LinkAnnot`）**：通过 `FPDFLink_Enumerate` / `FPDFLink_GetAnnotRect` / `FPDFLink_GetAction` / `FPDFAction_GetURIPath` 抽取页面超链接框与 URI；
     - **内存与文件双入口**：保留 `FPDF_LoadMemDocument64`（对接 `qpdf` 解密内存切片，明文不落盘），支持选页切片 `pages: &[PageIndex]`。
  4. **扫描页与编码异常判定（`needs_ocr`）**：
     - 统计每页有效非空白字符数、缺 Unicode / `U+FFFD` / PUA 乱码字符比例、大幅图片覆盖面积比；
     - 精确复现并改进 `mdspdf` 的 `needs_ocr` 与 `has_encoding_issues` 判定（确保纯扫描页、覆盖全页图片的伪文本页被准确标记为 `needs_ocr = true`，而正常图文混排页不被误判）。
  5. **异常与稳定性测试**：
     - 补测损坏内容流、无效字体、空页、超大坐标、含中文路径与 `qpdf` 异常路径交替运行。
- **验收标准**：对上游 `samples/pdf/` 全部样本及 `tests/pdf-baseline.json` 45 份样本均可稳定抽出 `RawDocument` 零崩溃；单页抽取中位数耗时 <5ms；5 份已知扫描样本 100% 识别 `needs_ocr`。

---

### Stage 2：基础版面管线（清洗、拼行、XY-Cut++ 阅读顺序、段落）（4–5 天）

- **目标**：跑通“原始原语 → 干净文本行 → 正确多栏阅读顺序 → 合理段落”的基础链路，彻底解决多栏错序与丢空格。
- **详细任务**：
  1. **`layout/filter.rs`**（对照 `ContentFilterProcessor` + `HiddenTextProcessor`）：
     - 裁切超出 `MediaBox` / `CropBox` 的不可见越界对象；
     - 检测并去除“同坐标微小偏移重复绘制”的伪粗体/重影文本（保留粗体标记，不输出双份文字）；
     - 过滤与背景矩形同色、极小字号（如 `<1pt`）或透明度的隐藏文字（采用原语级颜色/覆盖矩形判定，**不走 Java 版慢速整页光栅渲染**，兼顾速度与准确度）。
  2. **`layout/line.rs`**（对照 `TextLineProcessor` 1,086 行 + `TextDecorationProcessor`）：
     - 将同基线（Y 容差按字号比例动态计算）且水平邻近的 `TextSpan` 聚合成 `TextLine`；
     - **中英文差异化空格插入**：显式按 Unicode 块区分 CJK（汉字/中文标点）与拉丁/数字词元——拉丁词间按字宽比例阈值补空格，CJK 连续字间仅在显著宽距（如表列/栏目间隙）才切分，避免英文阈值把中文拆成单字空格；
     - 结合矢量水平细线段判定**删除线（`~~text~~`）与下划线**（参考 `TextDecorationProcessor`）；
     - 移植 `splitTwoColumnBlocks` 处理窄栏间隙跨行黏连；
     - 基于 `LinkAnnot` 坐标重叠率将 URI 绑定到对应的行内文本片段。
  3. **`layout/reading_order.rs`**（对照 `XYCutPlusPlusSorter` 1,243 行）：
     - 完整移植 XY-Cut++：先识别跨栏通栏元素（通栏标题、通栏横线、页眉页脚候选），避免通栏元素遮蔽下方分栏沟槽；
     - 实现自适应投影间隙阈值、水平/垂直优先级决策（解决 `Issue396` 双栏段落空隙齐平导致横切错序的问题）及递归子树排序。
  4. **`layout/paragraph.rs`**（对照 `ParagraphProcessor` 789 行）：
     - 按行距倍数、首行缩进/悬挂缩进、右边界满行率、字号/字体突变判定段尾与续行，合并成 `Paragraph`；
     - 处理英文字尾连字符断词合并（`foo-\nbar` → `foobar`，保留真实复合词）与中文换行无缝拼接（不插多余空格）。
- **验收标准**：
  - `cargo test -p opendataloader-rs --no-default-features` 全绿；
  - 上游 `XYCutPlusPlusSorterTest`（32 用例）、`TextLineProcessorTest`、`TextDecorationProcessorTest`（29 用例）、`ParagraphProcessorTest` 及 `Issue294`/`Issue396`/`Issue878`/`Issue920` 回归用例全部通过；
  - 中文双栏论文与中英混排专项回归用例通过。

---

### Stage 3：文档语义结构层（页眉页脚、标题、列表、题注）（3–4 天）

- **目标**：还原文档层级结构，消除每页重复页眉页脚干扰，准确输出 Markdown 标题与多级列表。
- **详细任务**：
  1. **`layout/header_footer.rs`**（对照 `HeaderFooterProcessor`）：
     - 跨页比对页面顶部/底部区域内坐标与文本模板高度重复的块（归一化页码数字，如 `第 3 页 / Page 3`），标记为页眉/页脚并在正文输出中剔除；
     - 保护单页文档或首页大标题不被误判为页眉。
  2. **`layout/heading.rs`**（对照 `TextNodeStatistics` + `ModeWeightStatistics` + `HeadingProcessor` + `LevelProcessor`）：
     - 统计全选中文档的字符加权字号众数作为**正文基线字号**；
     - 综合字号比、粗体/独行特征、章节编号模式（含 `1.2.3`、`Chapter` 及中文 `第一章`、`一、`、`（一）`）、与前后段落间距识别标题，并映射为相对层级 `H1`–`H6`；
     - 防止列表项标签或短表格单元被误判为标题（对照 `Issue388`、`Issue905`、`Issue913`）。
  3. **`layout/list.rs`**（对照 `ListProcessor` 1,300 行 + `NumberingStyleNames`）：
     - 支持文本项目符号（`•`、`-`、`▪`、`○` 等）、有序编号（阿拉伯数字、罗马数字、字母、中文序号 `一、` / `（一）` / `1、`）以及由矢量小圆点/小方块构成的 `LineArtBullet` 列表；
     - 准确处理列表项内多行折行续接、按左缩进阶梯构建嵌套子列表（对照 `Issue755`、`Issue876`、`Issue888`）、剔除穿插在列表之间的章节标题（对照 `Issue354`、`Issue626`）以及跨页续接同一列表。
  4. **`layout/caption.rs`**（对照 `CaptionProcessor`）：
     - 识别图/表附近匹配 `Figure/Table/图/表 + 编号` 模式的独立短段落并关联为题注。
- **验收标准**：
  - 上游 `HeaderFooterProcessorTest`、`HeadingProcessorTest`、`LevelProcessorTest`、`ListProcessorTest`、`CaptionProcessorTest`、`CaptionPlacementTest` 及 `Issue354`/`Issue388`/`Issue626`/`Issue755`/`Issue827`/`Issue876`/`Issue888`/`Issue905`/`Issue913` 全部通过；
  - 中文多级编号标题与中文嵌套列表专项用例通过。

---

### Stage 4：表格引擎（有框线表 + 合并格 + 无框聚类表）（5–6 天）

- **目标**：攻克 PDF 解析最核心的痛点，完整移植 `veraPDF-wcag-algs` 表格几何构网与 `opendataloader-pdf` 表格规范化管线。
- **详细任务**：
  1. **`layout/table/grid.rs`**（对照 `veraPDF` `LinesPreprocessingConsumer` + `TableBordersCollection`）：
     - 对页面 `VectorLine` 做容差对齐与共线线段合并（处理虚线/断线/重叠双线）；
     - 计算水平线与垂直线交点，提取封闭矩形网格与连通表格边界（`TableBorder`）；
     - 基于内部缺省分割线准确推导每个单元格的 `row_span` 与 `col_span` 网格拓扑，保证任意 `(row, col)` 坐标唯一映射到主单元格（零重叠、无漏格）。
  2. **`layout/table/bordered.rs`**（对照 `TableBorderProcessor` + `TableStructureNormalizer` + `SpecialTableProcessor`）：
     - 将页面 `TextSpan` / `ImageBox` 按中心点或重叠率落入对应 `TableCell`，处理横跨边界的文本切分，并在单元格内部递归复用行/段合并逻辑；
     - **过度合并行细分**（对照 `TableStructureNormalizer` & `Issue336`）：当外框只有少量横线但内部包含密集多行数据时，按行带聚类自动补全内部行划分；
     - **装饰框降级**：将仅含 1 行 1 列的装饰文本框/引用框降级还原为普通正文块，避免整段正文被包进 1x1 表格；
     - **跨页续表合并**（`checkNeighborTables`）：当上页末尾与下页开头的表格列数与列 X 边界高度吻合时拼接为连续表格（自动识别并去重重复表头行）；
     - **表头行判定**：结合首行粗体/底色/双线分隔/跨列总表头判定 `thead` 范围。
  3. **`layout/table/cluster.rs`**（对照 `veraPDF` `ClusterTableConsumer` + `ClusterTableProcessor`）：
     - 针对无框线表格（如三线表无竖线、财务数据列、参数对照表），将剩余非表文本按 Y 行带分组，统计跨多行的 X 列投影间隙聚类，满足最小行列数与对齐置信度阈值时构造成无框 `TableBorder`；
     - 严格控制误判护栏（防止双栏普通段落被误聚为 2 列表格）。
- **验收标准**：
  - 上游 `TableBorderProcessorTest`、`TableHeaderScopeTest`、`SpecialTableProcessorTest`、`MarkdownTableTest` 及 `Issue336`/`Issue906`/`Issue936` 全部通过；
  - 三线表、含 `rowspan`/`colspan` 复杂合并表、跨页续表、单格文本框防误判、中文复杂财务/政务表专项用例全部通过。

---

### Stage 5：Markdown 渲染与 `mdspdf-cli` 直接切换（2–3 天）

- **目标**：产出高质量 Markdown，直接替换 `engine-inspector` 并收口全链路联动细节。
- **详细任务**：
  1. **`ports/opendataloader-rs/src/markdown.rs`**（对照 `MarkdownGenerator` + `MarkdownHTMLGenerator`）：
     - 渲染标题（`#`–`######`）、段落、嵌套列表（按层级缩进）、行内粗体/斜体/删除线、超链接 `[text](url)`、图注与特殊 Markdown 元字符最小化转义；
     - **双模式表格渲染**：
       - 简单规整表（全部 `row_span == 1 && col_span == 1` 且无多块嵌套）→ 标准 GFM 管道表（转义 `|`，单元内换行转为 `<br>`）；
       - 复杂表（含任意 `row_span > 1` / `col_span > 1` 或多段/嵌套列表单元格）→ 精简语义化内联 HTML `<table>`（仅输出 `table/thead/tbody/tr/th/td` 与 `rowspan`/`colspan`，严控 HTML 实体转义 `& < >`）。
     - 按页输出 `PageOutput { page, markdown, needs_ocr, has_encoding_issues }`，确保 `extract` 与 `baseline` 口径一致。
  2. **新增薄封装 `crates/engine-pdfium`**：
     - 约 60–100 行代码实现 `mdspdf_core::TextExtractor`（`extract`、`extract_memory`、`baseline`、`baseline_memory`）。
  3. **直接替换 `engine-inspector`（精确 10 处触点）**：
     - 删除 `crates/engine-inspector/` 与 `engines.lock` 中的 `pdf-inspector` 条目；
     - 更新 `crates/mdspdf-core/src/versions.rs`（`PDFIUM_VERSION` + `OPENDATALOADER_RS_VERSION`）；
     - 更新 `crates/mdspdf-cli/Cargo.toml`、`worker/mod.rs`、`worker/content.rs`（`report["engines"]`）、`main.rs`（`--version`）、`tests/m2.rs`（L650–656）；
     - 更新 `mdspdf doctor` 输出，展示静态 PDFium 与版面引擎健康状态；
     - 清理 Stage 1A 临时 `pdfium-spike` feature 开关（或将 `native_spike` 收编进常规测试）。
  4. **关键下游联动修补**：
     - **修补 `crates/mdspdf-cli/src/app/docx.rs` 的 `is_chinese()`**：目前仅遍历 `Event::Text`/`Event::Code` 而跳过 `Event::Html`，补上对 `Event::Html` 剥离标签后的字符统计，确保全页中文合并表也能正确命中 `builtin:zh` 模板；
     - **加固 `crates/mdspdf-cli/src/worker/text.rs` 的 `html_text()`**：补充带 `rowspan`/`colspan` 属性表格的纯文本降级单测，验证 `extract-text` 与 PDF→TXT 制表符/换行输出干净；
     - **补齐并验证 PDF → DOCX 合并格桥接**：Stage 0 已证实当前 GFM reader 会丢弃 HTML 表；先实现 HTML 表到 Pandoc AST 或等价的转换，再断言 DOCX 中存在正确的 `<w:gridSpan>` / `<w:vMerge>` 和逐格文字，并覆盖 `<br>` 的单元格换行。
- **验收标准**：`cargo clippy --locked --workspace --all-targets -- -D warnings` 与 `cargo test --locked --workspace --features mdspdf-cli/test-hooks` 全部通过；仓库内零 `pdf-inspector` / `engine-inspector` 残留。

---

### Stage 6：全量基线对比、双平台打包验收与合规收尾（2–3 天）

- **详细任务**：
  1. **三方基线量化对比**：用新 `mdspdf baseline` 重跑 Stage 0 的全部样本集，与 `pdf-inspector 1.26.1` 及上游 `opendataloader-pdf`（Java）做三方对照（相似度、阅读顺序、表格准确率、耗时、峰值内存），产出 `docs/PDFium移植验收.md`；
  2. **双平台自动化验收**：在 Windows x64 与 Linux Ubuntu 22.04（含远程 GitHub Actions CI）全量通过：
     - `xtask/check_binary.py`（Windows `/MT` 零外部 DLL；Linux `GLIBC <= 2.35` 零动态 C++/GCC/PDFium/qpdf）；
     - `xtask/acceptance.py`、`m1_acceptance.py`、`m2_acceptance.py`（含新增合并格 DOCX 与中文全表模板用例）；
     - 密码内存流、大文件超时、Ctrl+C 取消、`--allow-partial` 部分交付与中文路径。
  3. **许可证与第三方声明**：合并 `ports/opendataloader-rs/THIRD_PARTY_NOTICES.md` 与 `target/native/<target>/pdfium/licenses/` 到项目发行材料，供后续 M3 `mdspdf licenses` 命令直接打包。

---

## 5. 原有测试体系的移植与承接方案

本移植同时涉及两套测试资产：**上游 `opendataloader-pdf` 的 Java 测试套件**（145 文件 / 1,113 用例）与 **`mdspdf` 既有 Rust/Python 测试验收体系**。

### 5.1 上游 145 个 Java 测试文件的精确处置策略

对上游源码全量盘点后，**不需要盲目全搬**——约 45% 属于本次明确排除的功能，实际需移植的核心测试约 **75–80 个文件 / ~500 个用例**：

| 上游测试类别 | 文件数 | 用例数 | 处置方式 | 对应移植阶段 |
|---|---:|---:|---|---|
| **Reading Order 单测**（`XYCutPlusPlusSorterTest`、`Issue294`、`Issue396HeaderAndFooter`） | 3 | 50 | **全量移植**（纯内存单测，零 PDF 依赖） | Stage 2 |
| **Processors 核心单测/集成**（过滤、拼行、装饰、段落、页眉页脚、标题、列表、表格、题注） | 26 | 126 | **核心移植**（去除 StructTree/Java 文件锁相关约 6 个文件，其余全部平移） | Stage 2–4 |
| **`issues/IssueXXXTest` 专项回归集**（双栏、断行、Type3、嵌套列表、细分表、编号表行等） | 32 | 234 | **核心移植**（依托自建轻量 `pdf_builder.rs` 合成 PDF 全链路验证） | Stage 2–4 |
| **Markdown / Text 输出测试**（`MarkdownGeneratorTest`、`MarkdownTableTest` 等） | 4 | 35 | **全量移植**（重点覆盖简单表 GFM 与合并格 HTML `<table>`） | Stage 5 |
| **基础工具与编码回归**（`TextNodeStatistics`、`ModeWeightStatistics`、`ToUnicode`、`Type3D0` 等） | 15 | 80 | **择优移植**（跳过 Java 专有 `StaticLayoutContainers` 与 JSON 集成） | Stage 1B–3 |
| Hybrid 混合服务测试（Docling/Triage/PictureDesc） | 23 | 191 | **跳过**（本次不含 Hybrid） | — |
| AutoTagging / StructTree 写回测试 | 16 | 71 | **跳过**（本次不含 AutoTagging） | — |
| HTML/JSON 序列化、Java CLI、脱敏规则、Java 句柄关闭测试 | 26 | 326 | **跳过**（由 `mdspdf` 自身测试体系覆盖） | — |

### 5.2 `ports/opendataloader-rs` 的三层测试架构

1. **第一层：纯内存版面单元测试（~200 用例，`cargo test -p opendataloader-rs --no-default-features`）**
   - 直接在 `tests/support/mock_page.rs` 提供极简构造辅助（按坐标生成 `TextSpan`、`VectorLine`、`ImageBox`、`LinkAnnot`），覆盖 `XYCutPlusPlusSorter`、`line`、`paragraph`、`header_footer`、`heading`、`list`、`table`、`markdown`；
   - **最大优势**：不依赖静态 PDFium 编译产物，改算法时毫秒级反馈，CI 也可独立校验纯 Rust 模块。
2. **第二层：合成最小 PDF 全链路回归测试（平移 ~30 个 `IssueXXXTest`，~230 用例）**
   - 上游 `IssueXXXTest` 并非提交庞大二进制 PDF，而是用 PDFBox 现场画出极简测试 PDF（固定页面尺寸 + Standard-14 字体坐标文本 + 线段/矩形 + 链接注解）再断言 Markdown 输出顺序与结构；
   - 在 `ports/opendataloader-rs/tests/support/pdf_builder.rs` 实现一个约 **200–300 行、零外部依赖的纯 Rust 合成 PDF 生成器**（直接输出合法 PDF 1.7 字节流 + xref），即可把上游 `Issue336`、`Issue396`、`Issue755`、`Issue878` 等经典回归用例原汁原味平移为 **PDFium 抽取 → 版面分析 → Markdown 断言** 全链路测试，无需在仓库堆砌几十 MB 二进制测试文件。
3. **第三层：中文专项与真实文档回归（`zh_regression.rs` + 基线比对）**
   - 专门补齐上游英文测试覆盖不到的中文场景：CJK 字间零误插空格、中英数字混排间距、中文双栏论文、中文编号标题与列表（`第一章`、`一、`、`（一）`、`1、`）、中文复杂合并单元格财务/政务表、以及扫描页/伪文本层 `needs_ocr` 判定；
   - 真实样本通过 `xtask/baseline.py` + `xtask/compare_markdown.py` 对照 Stage 0 存档结果跑全量防退化检查。

### 5.3 现有 `mdspdf` 测试与验收体系的承接与更新

| 现有测试资产 | 处置方式 | 具体改动要点 |
|---|---|---|
| `crates/mdspdf-cli/tests/m0.rs`、`m1.rs` | **全量保留并跑通** | 核对 `info` / `convert` / `baseline` JSON 报告中 `engines` 字段名变更，更新对应断言 |
| `crates/mdspdf-cli/tests/m2.rs` | **保留并小改** | L650–656 的直接内存提取一致性测试由 `InspectorEngine` 改为 `PdfiumEngine`；新增加密 PDF 内存流走 PDFium 提取的完整断言 |
| `crates/mdspdf-cli/src/worker/text.rs` 单测 | **保留并增补** | 新增带 `rowspan`/`colspan` 属性的 HTML `<table>` 纯文本降级测试 |
| `crates/mdspdf-cli/src/app/docx.rs` 单测 | **新增** | 新增“主体为中文 HTML 合并单元格表格时 `is_chinese()` 返回 `true`”的单元测试 |
| `xtask/acceptance.py`、`m1_acceptance.py` | **全量保留** | 随引擎切换更新版本/引擎名预期字段，其余端到端行为零退化 |
| `xtask/m2_acceptance.py` | **保留并增补** | 增加 2 项真实 Pandoc 验收：① 含合并单元格 PDF → DOCX 后解压 `word/document.xml` 断言存在 `<w:gridSpan>` / `<w:vMerge>`；② 全中文表格 PDF → DOCX 命中 `builtin:zh` |
| `xtask/check_binary.py`、`test_native_checks.py` | **已升级，持续执行** | Stage 1A 已升级至 glibc 2.35 + PDFium 静态归档与负向测试；切换完成后正式将 `--require-pdfium` 纳入默认 release 门禁 |
| `xtask/pdfium_acceptance.py` | **Stage 5 后收编** | 切换完成后不再需要单独构建 `native_spike` 双探针，将 JPEG/Flate + PDFium 共存与异常交替回归收编到 `m2_acceptance.py` 或 workspace 集成测试中 |
| `xtask/baseline.py`、`compare_markdown.py` | **核心验收工具** | 对比 Stage 0 存档的 `pdf-inspector` 与上游 Java 基线，作为每次大改动后的质量回归门禁 |

---

## 6. 总体工期与体量预估

- **代码体量**：`ports/opendataloader-rs/` 主代码约 **8,500 ~ 13,500 行 Rust**，回归测试与 `pdf_builder` 约 **4,500 ~ 6,500 行**；`crates/engine-pdfium` 薄适配层约 **60 ~ 100 行**。
- **阶段工作量参考**：Stage 0（0.5–1 天）→ Stage 1B（3–4 天）→ Stage 2（4–5 天）→ Stage 3（3–4 天）→ Stage 4（5–6 天）→ Stage 5（2–3 天）→ Stage 6（2–3 天），合计约 **20–26 人日**（按模块拆分并行推进或借助 AI 翻译 + 单测驱动可明显压缩）。
