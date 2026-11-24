# PDFium 与版面引擎移植方案（替代 `pdf-inspector`）

> 状态：方案定稿阶段（暂不实施）。已锁定三项核心决策：**优先静态链接单二进制** / **直接切换替代 `pdf-inspector`** / **简单表输出 GFM、含合并单元格表格输出内联 HTML `<table>`**。

---

## 1. 目标与边界

用 **PDFium（静态链接）+ 纯 Rust 版面分析管线（移植 `opendataloader-pdf` 与 `veraPDF-wcag-algs` 核心算法）** 直接替换当前 `engine-inspector`（`pdf-inspector 1.26.1`），在保持 `mdspdf` 单二进制、零外部运行时依赖及 `GPL-3.0-or-later` 合规的前提下，解决真实文档中的丢空格、多栏错序、复杂表格崩坏与崩溃问题。

- **本次范围**：PDFium 静态库构建/锁定与原语提取、纯 Rust 版面分析（清洗、行合并、XY-Cut++ 多栏阅读顺序、段落、页眉页脚、标题分级、列表嵌套、有框/无框表格、题注）、逐页 `needs_ocr` 判定、GFM + HTML `<table>` 渲染、`mdspdf-cli` 直接切换与双平台验收。
- **明确排除**：AutoTagging 写回 Tagged PDF、Hybrid Docling HTTP 混合服务、StructTree 自动生成、PDFium 的 V8/JS 与 XFA、独立 HTML/JSON/标注 PDF 导出（DOCX/HTML 继续走现有 Pandoc 管道）。

---

## 2. 目录隔离与上游跟踪策略

为防止移植代码与主项目耦合，并方便后续跟踪 `opendataloader-pdf` 上游升级，对比三种隔离方式：

| 方案 | 隔离度 | 移植期迭代与 CI 体验 | 上游升级跟踪 | 结论 |
|---|---|---|---|---|
| **主仓独立自包含子目录**（`ports/opendataloader-rs/`）+ `UPSTREAM.toml` | 物理目录完全独立，对 `mdspdf-core` 零依赖 | 极佳：单仓原子提交、共享 `Cargo.lock` 与编译缓存、CI 零额外配置 | 极佳：按 `UPSTREAM.toml` 记录的 Commit SHA 拉取上游增量 diff，1:1 映射模块同步 | **推荐** |
| **Git Submodule**（独立 Git 仓挂到子目录） | 物理与仓库双独立 | 较差：每次调整需双仓提交/推指针，`clone` 须 `--recursive`，高频迭代期摩擦大 | 一般：仍需维护上游 Commit 映射，不减少同步工作量 | 仅适合未来对外独立开源时再拆分 |
| **Git Subtree** | 独立历史合并进主仓 | 中等：拉取/回推命令复杂，历史易混乱 | 同上 | 仅作为未来抽离独立仓的工具 |

### 落地结构（单目录自包含 + 极薄适配层）

将全部移植代码、回归测试、上游版本锁与版权声明集中在 **`ports/opendataloader-rs/`** 一个完整子目录中，根 `Cargo.toml` 增加 workspace 成员 `"ports/opendataloader-rs"`；主项目仅保留一个约 60 行的薄适配层 `crates/engine-pdfium` 负责对接 `mdspdf_core::TextExtractor`：

```text
ports/opendataloader-rs/          # 完整自包含移植目录（对 mdspdf-core 零反向依赖）
├── Cargo.toml                    # 默认启用 pdfium feature；--no-default-features 可无原生库秒跑纯 Rust 版面单测
├── UPSTREAM.toml                 # 锁定上游 opendataloader-pdf / veraPDF-wcag-algs 仓库、版本号、Commit SHA 与模块映射
├── THIRD_PARTY_NOTICES.md        # PDFium (BSD-3-Clause)、opendataloader-pdf (Apache-2.0)、veraPDF (GPL-3.0+/MPL-2.0) 声明
├── build.rs                      # 链接 target/native/<target>/lib 下的静态 pdfium
├── src/
│   ├── lib.rs                    # 稳定对外 API（文件路径 / &[u8] 内存切片 -> 逐页 Markdown + needs_ocr）
│   ├── model.rs                  # Newtype 领域类型（PageIndex/Pt/FontSize/BBox/NodeId 等）与不可变原语结构
│   ├── pdfium/                   # PDFium 静态 FFI 适配、四类原语抽取、扫描页/缺编码判定
│   ├── layout/                   # 目录与文件命名 1:1 对应上游 Java processors/，便于按 diff 同步
│   │   ├── filter.rs             # ContentFilterProcessor + HiddenTextProcessor
│   │   ├── line.rs               # TextLineProcessor + TextDecorationProcessor
│   │   ├── reading_order.rs      # XYCutPlusPlusSorter
│   │   ├── paragraph.rs          # ParagraphProcessor
│   │   ├── header_footer.rs      # HeaderFooterProcessor
│   │   ├── heading.rs            # TextNodeStatistics + HeadingProcessor + LevelProcessor
│   │   ├── list.rs               # ListProcessor + NumberingStyleNames
│   │   ├── caption.rs            # CaptionProcessor
│   │   └── table/                # grid.rs (veraPDF 线条构网) / bordered.rs / cluster.rs (无框聚类)
│   └── markdown.rs               # MarkdownGenerator（简单表 GFM + 合并格内联 HTML <table>）
└── tests/                        # 按上游 IssueXXXTest 编号组织的回归测试与中文专项用例
```

### 上游升级持续跟踪机制

1. **禁止把上游 Java 仓库作为子模块塞进主仓**，仅在 `ports/opendataloader-rs/UPSTREAM.toml` 锁定当前对齐的上游版本号与 Commit SHA（含 `opendataloader-pdf` 与 `veraPDF-wcag-algs` 两条记录），并维护“上游 Java 类 → 本地 Rust 文件”的显式映射表。
2. 以后上游发布新版本时，通过 `xtask` 辅助脚本（浅克隆到 `target/upstream-cache/`）自动执行 `git log <locked_sha>..<new_sha> --stat`，过滤出 `processors/`、`markdown/` 和 `test/.../issues/` 的增量变更清单，逐项审阅并定向合入对应 Rust 模块与回归测试，完成后更新 `UPSTREAM.toml`。
3. 未来若决定把该引擎独立开源，因目录零反向依赖，可直接通过 `git subtree split --prefix=ports/opendataloader-rs` 无痛抽离为独立仓库或子模块。

---

## 3. 核心架构要点

```mermaid
flowchart LR
    A["输入 PDF（路径或 qpdf 解密内存 &[u8]）"] --> B["ports/opendataloader-rs::pdfium"]
    B --> C["不可变原语 RawDocument / Vec<RawPage>"]
    C --> D["ports/opendataloader-rs::layout（纯 Rust 管线）"]
    D --> E["Markdown（GFM + 合并格 HTML table）"]
    E --> F["crates/engine-pdfium（薄封装 TextExtractor）"]
```

- **消除 Java 全局状态**：上游依赖 `veraPDF` 的 `StaticContainers` / `ThreadLocal` 全局容器，Rust 移植时彻底改为显式所有权传递（页面级 `Vec<LayoutNode>` + `NodeId(usize)` 索引，避免 `Arc` 滥用）。
- **坐标与类型约束**：在 `pdfium/` 出口即统一为 PDF 左下角原点、`Pt(f32)` 单位；所有几何结构实现 `Copy`，高频循环复用局部 `Vec` 缓冲，单函数控制在 ≤70 行。
- **并发与 FFI 隔离**：PDFium 底层 C API 对多线程有限制，因此**单文档内顺序用 PDFium 抽完各页原语（单页毫秒级）**，脱钩后**纯 Rust 页内版面阶段通过 `std::thread::scope` + `mpsc::channel` 并行计算并按页序归并**，跨页语义（页眉页脚、跨页续表/续列表、全文标题分级）顺序归约。
- **可测试性**：`layout/` 通过 `PdfPrimitiveSource` Trait 与 `pdfium/` 解耦，单元测试直接构造内存 `RawPage`，脱离真实 PDF 与原生库即可运行全量几何回归测试。

---

## 4. PDFium 静态链接要点与止损门禁

当前项目构建硬约束（见 `.cargo/config.toml`、`crates/engine-qpdf/build.rs`、`xtask/check_binary.py`）：
- **Windows**：强制 `+crt-static`（`/MT` / `LIBCMT`），禁止动态依赖 VC 运行库或第三方 DLL；
- **Linux**：强制 `-static-libstdc++ -static-libgcc`，且要求 **`GLIBC <= 2.35`**。

### 静态构建与联编 3 个关键卡点

`bblanchon/pdfium-binaries` 仅提供动态库，静态单二进制需采用无 V8/XFA 的完整静态归档（`pdf_is_complete_lib = true`、`is_component_build = false`、`pdf_enable_v8 = false`、`pdf_enable_xfa = false`），建议用独立可复现 CI 工作流生成并把产物 URL 与 SHA-256 锁定进 `engines.lock`（日常由 `xtask/native.py` 拉取校验，本地无需 `depot_tools`）：

1. **Windows `/MT` 一致性**：Chromium 默认按 `/MD` 编译，必须改为 `/MT` 构建 `pdfium.lib`，并用 `dumpbin /DIRECTIVES` 核验无 `RuntimeLibrary=MD` / `MSVCRT`。
2. **Linux `GLIBC <= 2.35` 与 C++ 标准库**：在 glibc ≤ 2.35 容器（如 Ubuntu 22.04 基线）中构建 `libpdfium.a`，验证 `use_custom_libcxx = false` 与项目共用静态 `libstdc++`（或确认完全自包含），并用 `readelf --version-info` 校验最高版本 ≤ 2.35。
3. **与 `engine-qpdf` 的符号冲突**：`engine-qpdf` 已静态链接 `zlibstatic` 与 `jpeg-static`，联编验证确保与 PDFium 内置 zlib/libjpeg 无重复符号冲突（若有碰撞，在 PDFium 构建侧隐藏非 `FPDF_*` 内部符号或复用外部静态库）。

- **止损门禁**：在 Stage 1A 设 **1–2 天硬时间盒**完成双平台静态联编与 `check_binary.py` 验证（记录单二进制体积增量，预期 +10~18 MB）。若静态化改造与维护成本不可控，仅将 `ports/opendataloader-rs/src/pdfium/` 降级为同级动态库加载，上层全部代码零改动。
- **FFI 绑定选型**：优先验证 `pdfium-render`（`static` feature）；若暴露不了底层填充色等细节或引入多余符号，则直接在 `src/pdfium/` 按需声明约 30–40 个 `FPDF_*` C 函数（与 `engine-qpdf` 同风格）。

---

## 5. 表格渲染与直接切换要点

### 5.1 表格渲染规则
- **简单表格**（无合并单元格、无多段嵌套块）：输出标准 GFM 管道表，转义 `|` 并将单元内换行转为 `<br>`。
- **复杂表格**（含 `rowspan > 1` / `colspan > 1` 或多段单元格）：降级输出精简语义化内联 HTML `<table>`（仅保留 `table/thead/tbody/tr/th/td` 与 `rowspan/colspan`，做好 HTML 实体转义）。
- **下游验证**：`mdspdf` 的 PDF→DOCX 管道采用 Pandoc `--from=gfm`，天然把 HTML 合并格转为 Word 的 `<w:gridSpan>` / `<w:vMerge>`，验收时须检查 `.docx` 内 `word/document.xml`。

### 5.2 直接替换 `pdf-inspector` 的改动清单
切换时无需保留双引擎过渡开关，直接清理旧引擎并更新以下触点：
- **删除**：`crates/engine-inspector/`、`engines.lock` 中 `pdf-inspector` 条目。
- **替换接入**：`crates/mdspdf-cli/Cargo.toml`、`worker/mod.rs`（`InspectorEngine` → `PdfiumEngine`）、`worker/content.rs`（`report["engines"]` 字段）、`main.rs`（`--version`）、`mdspdf-core/src/versions.rs`、`tests/m2.rs`（内存提取一致性测试）。
- **联动修补（关键）**：
  - `crates/mdspdf-cli/src/app/docx.rs` 的 `is_chinese()` 目前会跳过 `Event::Html`，必须补上 HTML 表格纯文本字符统计，避免“全页中文合并表格”被误判为英文 DOCX 模板；
  - `crates/mdspdf-cli/src/worker/text.rs` 的 `html_text()` 补充带 `rowspan`/`colspan` 属性的纯文本降级单测；
  - `xtask/native.py` 与 `xtask/check_binary.py` 补充 `pdfium` 静态库拉取校验、`/MT` directives 校验与禁止 `pdfium.dll`/`libpdfium.so` 检查。

---

## 6. 分阶段实施计划与验收门禁

### Stage 0：前置效果门禁（0.5 天）
- **要点**：先用当前 `mdspdf baseline` 存档 `pdf-inspector 1.26.1` 在基线集 + 痛点 PDF 上的产出；再用上游 `opendataloader-pdf` CLI（**关闭 `--hybrid`，纯 Java 规则模式**）跑同一批文件，通过 `xtask/compare_markdown.py` 与人工抽检形成 `docs/pdfium-layout-预研对照.md`。
- **门禁**：确认纯规则模式在中文排版、双栏阅读顺序、复杂表格上显著优于 `pdf-inspector` 后再启动代码移植。

### Stage 1：静态链接 Spike 与原语抽取层（3–4 天）
- **Stage 1A（1–2 天时间盒）**：打通 Windows `/MT` + Linux `GLIBC <= 2.35` 静态 `pdfium` 归档，同步将 `xtask/check_binary.py` 与 `.github/workflows/ci.yml` 的 glibc 基线切到 2.35，完成 `engine-qpdf` + `opendataloader-rs` 最小联编并通过检查，锁定进 `engines.lock` 与 `xtask/native.py`。
- **Stage 1B（2 天）**：搭建 `ports/opendataloader-rs/` 骨架与 `UPSTREAM.toml`，实现 `src/pdfium/` 原语提取（文本含精确 BBox/字体/字号/粗斜体/旋转/填充色、矢量水平垂直线段、图片框、Link 注解）、文件路径与 `&[u8]` 内存加载，以及逐页 `needs_ocr` 判定（字符数 + 缺编码乱码率 + 大图覆盖率）。

### Stage 2：基础版面管线（4–5 天）
- **要点**：在 `ports/opendataloader-rs/src/layout/` 实现 `filter.rs`（页外裁切、重影加粗字去重、隐藏字过滤）、`line.rs`（基线拼行、**区分 CJK 与拉丁字符的空格阈值**、删除线/下划线、双栏块切分）、`reading_order.rs`（移植 `XYCutPlusPlusSorter`）、`paragraph.rs`（行距/缩进/对齐合并）。
- **验收**：搬迁上游 `XYCutPlusPlusSorterTest`、`TextLineProcessorTest`、`ParagraphProcessorTest` 及 `Issue294`/`Issue396`/`Issue878`/`Issue920` 回归用例并全绿，新增中文双栏与中英混排空格单测。

### Stage 3：文档语义结构层（3–4 天）
- **要点**：实现 `header_footer.rs`（跨页重复页眉页脚/页码过滤）、`heading.rs`（字号众数基线、粗体/编号标题与 H1–H6 分级）、`list.rs`（符号/数字/中文序号/矢量圆点列表、嵌套与跨页续接）、`caption.rs`（图表题注关联）。
- **验收**：搬迁上游对应单元测试及 `Issue354`/`Issue388`/`Issue626`/`Issue755`/`Issue876`/`Issue888`/`Issue905` 回归用例并全绿；明确 `--pages` 选页模式下仅在选中页执行跨页统计（避免大文档抽单页时全量扫描）。

### Stage 4：表格引擎（4–5 天）
- **要点**：在 `src/layout/table/` 实现三块核心能力：`grid.rs`（移植 `veraPDF` `LinesPreprocessingConsumer`：线段容差融合、交点构网、`rowspan`/`colspan` 合并格拓扑）、`bordered.rs`（文本落格与跨格切分、单格装饰框降级回正文、跨页续表拼接、表头判定）、`cluster.rs`（移植 `veraPDF` `ClusterTableConsumer` 无框表列投影聚类）。
- **验收**：搬迁 `TableBorderProcessorTest`、`SpecialTableProcessorTest`、`TableHeaderScopeTest` 及 `Issue336`/`Issue906`/`Issue936` 回归用例；覆盖合并格、跨页表、单格文本框防误判与无框财务表。

### Stage 5：Markdown 渲染与直接切换（2 天）
- **要点**：实现 `src/markdown.rs`（简单表 GFM、合并格 HTML `<table>`、标题/列表/行内样式/超链接回填）；新增薄封装 `crates/engine-pdfium`；按第 5.2 节清单直接替换 `engine-inspector` 并完成 `docx.rs` / `text.rs` 联动修补。
- **验收**：`cargo test --workspace` 全绿；验证合并格 PDF → DOCX 的 `word/document.xml` 保留合并格 XML。

### Stage 6：全量基线验收与双平台收尾（2–3 天）
- **要点**：用 `mdspdf baseline` + `xtask/compare_markdown.py` 对现有基线集、上游 `samples/pdf/` 与痛点 PDF 做三方对比（旧 `pdf-inspector` vs 上游 Java 版 vs 新 Rust 版）；在 Windows x64 与 Linux x64 跑通 `xtask/check_binary.py`、`cargo test --workspace`（含 `m0`/`m1`/`m2`、密码内存流、超时与 Ctrl+C 取消、`--allow-partial`）；完善 `THIRD_PARTY_NOTICES.md` 与 `engines.lock`。

---

## 7. 预估体量与主要风险

- **代码体量**：`ports/opendataloader-rs/` 主代码约 **8,500 ~ 13,500 行 Rust**，回归测试约 **4,000 ~ 6,000 行**；`crates/engine-pdfium` 适配层约 **60 ~ 100 行**。
- **风险备忘**：
  1. Windows `/MT` 静态编译 PDFium 需在 Stage 1A 优先验证，不通过则立刻切换同级动态库预案；
  2. 上游以英文语料为主，中文空格阈值与中文列表编号（`一、`、`（一）`、`1、`）需在 Stage 2/3 主动补齐中文回归测试；
  3. 后续上游算法演进统一通过 `ports/opendataloader-rs/UPSTREAM.toml` 做增量追踪，避免把主仓业务逻辑写进 `ports/` 目录破坏隔离性。
