# OCR 判定与部分解析逻辑重构方案

> 状态：**已实施**  
> 适用范围：`opendataloader-rs`、`mdspdf-core`、`engine-pdfium`、`mdspdf-cli`

---

## 1. 背景与问题调研

在 `mdspdf` 引入内嵌位图提取与矢量图表局部光栅化（切图片）能力之前，PDF 转换仅交付文字与表格文本。为避免扫描件静默输出空串或乱码，工具设计了**“单页二元 `needs_ocr` + 文档级一票否决（退出码 4）+ `--allow-partial` 跳过并退出码 7”**的护栏机制。

随着切图片功能上线（`PDF -> GFM / Markdown / DOCX / HTML` 均已支持按阅读顺序切图并内联引用），原有机制在 IEA 报告、券商研报、行业白皮书、PPT 导出的 PDF 等**“主体为电子文字 + 大量图表/插图”**的文档上已明显失配。

### 1.1 现行代码链路

| 环节 | 源码位置 | 现行逻辑 |
| --- | --- | --- |
| 单页扫描判定 | `ports/opendataloader-rs/src/scan.rs` (`evaluate_page_stats_with_vectors` / `detect_needs_ocr`) | 完全单页孤立计算，命中任意规则即置 `needs_ocr = true` |
| 资产切图导出 | `ports/opendataloader-rs/src/pdfium/export.rs` (`export_document_assets`) | `if page.stats.needs_ocr { continue; }` —— 只要标为 `needs_ocr` 直接放弃切图 |
| CLI 交付控制 | `crates/mdspdf-cli/src/worker/content.rs` (`finalize_readable_pages`) | 只要选中页面中存在任意 **1 页** `needs_ocr == true`：默认拒收整份文档并返回退出码 `4`；传 `--allow-partial` 时丢弃该页并返回退出码 `7`（`status = "partial"`） |

### 1.2 四大误杀根因

1. **纯图页规则过宽**：`valid_chars == 0 && image_coverage_ratio >= 0.05` 即触发 `needs_ocr = true`。多页电子报告中的封面摄影图、封底、整页位图插图/地图/信息图会被直接拦截。
2. **大图少字规则误杀封面与章节扉页**：`(image_coverage_ratio >= 0.70 || max_image_coverage_ratio >= 0.65) && valid_chars < 20` 即触发 `needs_ocr = true`。章节分隔页（全屏图 + `"Chapter 3"`）、带简短标题的封面、全页位图图表极易命中。
3. **矢量转曲检测误杀复杂矢量图表**：`compute_vector_glyph_metrics` 将宽高在 `1.5pt..=220pt`、面积 `<= 4%` 的所有 `line_arts` 均视为转曲字形候选。IEA 报告中的矢量地图、密集散点图/柱状图/流向图、装饰几何很容易超过 150 个路径且散布面积 `>= 10%`，当页内常规文字 `< 20` 时被误判为 `has_vector_outlined_text = true`。
4. **切图能力与交付策略脱节**：工具已经可以把位图和矢量图表切图嵌入输出文档，但旧逻辑既不给这些页切图，又因这几页逼迫用户开启 `--allow-partial`，开启后反而直接跳过丢弃了整页图表。

---

## 2. 已确认的核心策略与护栏底线

### 2.1 三项定稿决策

1. **`--allow-partial` 开关定位（保留兼容、收窄触发面）**：
   - 保留 `--allow-partial` 参数与退出码 `4` / `7` 既有契约，100% 兼容现有脚本、文档与集成测试；
   - 电子文字主导的图文文档（`BornDigital`）在带图模式下可将位图文字页和矢量转曲页作为图像保留。全部页面可交付时直接返回 `0`，JSON 列出需要 OCR 的页面。
   - 当前模式无法交付的 OCR 页默认触发退出码 `4`，通过 `--allow-partial` 跳页并交付其余内容时返回 `7`。
2. **纯文本与无图输出模式行为（与带图模式保持一致判定）**：
   - 在 `extract-text`、`PDF -> TXT` 及写 stdout（不导出伴随资源目录）模式下，沿用同一套文档级 `BornDigital` 判定；
   - 对 `BornDigital` 文档中的纯图/视觉页**不阻断转换，返回退出码 `0`**，并在 `warnings` 中显式报告 `visual_only_pages_omitted`，提示用户纯文本/无图模式已省略纯图/图表页。
3. **`BornDigital` 文档判定门槛（50% 文字主导）**：
   - 覆盖高图表密度报告、研究 PPT 与数据图册。非空页面中含可见原生有效文字的页面占比须 `>= 50%`，同时要求可见原生文本页 `>= 3` 且原生有效总字符数 `>= 500`。隐形 OCR 层可提取，原生文字占比只统计可见原生文字。PDFium 在缩略图上检出重复文字带时标记该页需要 OCR。

### 2.2 必须守住的护栏底线

- **纯扫描件 100% 拦截**：`olmOCR-Bench old_scans`（30/30）、单页扫描发票/订单、全扫描合同与老书，继续 100% 返回退出码 `4`（`needs_ocr`）。
- **保留 OCR 判定**。严重字体编码损坏（`EncodingCorrupted`）继续阻断默认交付。位图文字和矢量转曲也继续标记为 `needs_ocr`，达到 `BornDigital` 门槛且成功内联整页图像时可直接交付。
- **短混合文档与半扫描件护栏不变**：既有集成测试 2 页 `mixed.pdf`（1 页电子 + 1 页扫描）、10 页含 6 页扫描件的混排文档、带隐形 OCR 层的扫描书中漏做 OCR 的页面，依然准确触发 `needs_ocr`（退出码 `4`；`--allow-partial` 返回退出码 `7`）。
- **零静默盲区**：被放行的视觉/图表页，在带切图模式下确保落盘并内联引用图片，且在 JSON 报告中透明列出页码及实际内联结果，方便上层 Agent 或 VLM 按需识图。

---

## 3. 总体架构：三层解耦判断模型

将原先单页孤立的布尔判定重构为**单页信号分类 → 文档级上下文重判 → 能力感知切图与交付**三层管线：

```mermaid
flowchart TD
    S0["PDF 所选页面集合"] --> L1["第 1 层：单页原始信号分类<br/>(scan.rs: PageTextStatus)"]

    L1 --> P1["ReadableText / OcrLayered / Blank<br/>正常电子文本 / 隐形OCR层 / 空白页"]
    L1 --> P2["EncodingCorrupted / VectorOutlinedText<br/>硬不可读：编码损坏 / 高置信转曲正文"]
    L1 --> P3["VisualOnly<br/>弱信号：纯图 / 大图少字 / 复杂矢量图页"]

    P1 --> L2["第 2 层：文档级上下文重判<br/>(scan.rs: reconcile_document_readability)"]
    P2 --> L2
    P3 --> L2

    L2 --> D1["BornDigital（文字主导图文文档）<br/>可见原生文本页 >= 3 且总可见有效字 >= 500<br/>非空页中含可见原生文字的页面占比 >= 50%"]
    L2 --> D2["MixedWithScans / ScanDominant<br/>不满足电子文字主导门槛"]

    D1 --> O1["拟放行视觉页<br/>位图有文字带时仍需 OCR"]
    D2 --> O2["VisualOnly 页定性为扫描页<br/>needs_ocr = true"]
    P2 --> O3["硬不可读页始终<br/>needs_ocr = true"]

    O1 --> L3["第 3 层：切图联动与 CLI 交付<br/>(figure.rs + export.rs + content.rs)"]
    O2 --> L3
    O3 --> L3

    L3 --> R1["无 needs_ocr 页<br/>带图模式：切图内联 + 全页图兜底裁剪 + visual_only_pages<br/>无图模式：省略视觉页 + visual_only_pages_omitted<br/>均返回退出码 0"]
    L3 --> R2["BornDigital 的位图文字或转曲页已内联整页图像<br/>报告 pages_needing_ocr + ocr_pages_embedded<br/>全部页面可交付时返回退出码 0"]
    L3 --> R3["存在无法交付的 OCR 页<br/>默认返回退出码 4<br/>--allow-partial 跳页返回退出码 7"]
```

---

## 4. 各层详细设计

### 4.1 第 1 层：单页信号分类（`ports/opendataloader-rs/src/scan.rs`）

#### 4.1.1 领域类型设计（遵循 Newtype 与 Enum 抽象）

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ValidCharCount(pub usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct PageRatio(pub f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualPageKind {
    /// 整页/大面积位图主导（coverage >= 0.70 或单图 >= 0.65，且 valid_chars < 20）
    FullPageRaster,
    /// 局部/中幅纯图无字（coverage >= 0.05 且 valid_chars == 0）
    PartialRaster,
    /// 无字/少字但含大量非字形行排列矢量图元（地图、复杂图表、矢量插画）
    VectorGraphic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageTextStatus {
    #[default]
    ReadableText,
    OcrLayered,
    Blank,
    RasterText,
    VisualOnly(VisualPageKind),
    VectorOutlinedText,
    EncodingCorrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentReadabilityKind {
    BornDigital,
    MixedWithScans,
    ScanDominant,
    Empty,
}
```

`PageStats` 保留现有全部公开字段（含 `needs_ocr: bool` 以保持向后兼容），新增：
- `pub valid_chars: ValidCharCount`
- `pub text_status: PageTextStatus`
- `pub is_visual_only: bool`

#### 4.1.2 单页分类优先级

按从“确定不可读”到“正常/弱信号”的严格顺序判定：

1. **`EncodingCorrupted`（硬不可读）**：
   - `body_chars >= 10 && body_invalid_ratio >= 0.35` 或 `valid_chars < 15 && body_corrupted >= 10`（沿用现有 `is_unmapped_leader` 装饰点引导线豁免）。
2. **`VectorOutlinedText`（高置信度矢量转曲正文，硬不可读）**：
   - 仅在 `valid_chars < 20` 时检测，采用下节 4.1.3 的收紧算法。
3. **`OcrLayered`（带隐形 OCR 层）**：
   - 沿用现有 `dominant_image && is_ocr_layered_text(...)`，不触发 `needs_ocr`，保留 `ocr_text_layer` 告警。
4. **`VisualOnly(kind)`（弱信号，交由第 2 层定性）**：
   - `FullPageRaster`：`dominant_image && valid_chars < 20`；
   - `PartialRaster`：`valid_chars == 0 && image_coverage_ratio >= 0.05`；
   - `VectorGraphic`：`valid_chars < 20` 且未通过 `VectorOutlinedText` 行聚类验证，但存在覆盖页面至少 10% 的显著矢量图形，或存在大量显著矢量图元（路径数 `>= 150` 且散布面积占比 `>= 0.10`）。
5. **`Blank`（空白页）**：
   - `valid_chars == 0` 且不满足上述图像/矢量条件。
6. **`ReadableText`（正常电子文本页）**：
   - 其余所有含有效可读字符的页面。

#### 4.1.3 收紧矢量转曲文字检测（消除矢量图表/地图误杀）

原实现将 `1.5pt..=220pt` 的路径一律算作字形候选，极易误杀矢量地图与复杂图表。重构为**三级排字特征验证**（使用单次收集与就地排序，避免高频循环堆分配）：

1. **真实字形尺寸窗**：
   - 宽 `2.0pt <= w <= 42.0pt`，高 `2.0pt <= h <= 36.0pt`，面积 `<= 0.04 * page_area`；
   - 宽高比 `w / h` 落在 `0.08..=12.0`（排除极细网格线、坐标轴线与分隔线）。
2. **字号高度集中度**：
   - 计算候选路径高度中位数 `median_h`；
   - 候选路径宽度需有变化，以排除规则排列的等尺寸标记。
   - 至少 **60%** 候选路径高度落在 `[0.45 * median_h, 2.2 * median_h]` 范围内（转曲正文高度集中，图表/地图路径高度离散）。
3. **水平伪文本行聚类**：
   - 按垂直中心 `cy` 排序，相邻容差 `0.6 * median_h` 聚合成行；
   - 行内按 `left` 排序，统计水平连续段（相邻间隔 `<= 3.0 * median_h`）；
   - 同时满足：
     - 有效“伪文本行”（单行含 `>= 8` 个连续字形）数量 **>= 4**；
     - 落入有效行的字形路径总数 **>= 120**；
     - 有效行字形联合包围盒占页面积比例 **>= 0.10**。

未通过上述三级验证、但原始 `line_arts` 满足旧数量与散布条件（`>= 150` 且散布 `>= 0.10`）且 `valid_chars < 20` 的页面，降级归类为 `VisualOnly(VisualPageKind::VectorGraphic)`。

---

### 4.2 第 2 层：文档级上下文重判

在 `opendataloader-rs` 完成所有选中页面提取后（`pdfium::extract_document` 末尾及 `RawDocument` 辅助入口），统一执行 `reconcile_document_readability(doc: &mut RawDocument) -> DocumentReadabilityKind`，保证 `mdspdf info`、`mdspdf convert`、`mdspdf extract-text`、`mdspdf baseline` 的判定 **100% 一致**。

#### 4.2.1 文档级统计与门槛常量

仅统计非空白页（`text_status != PageTextStatus::Blank`），记总数为 $N$：

- $N_{\text{native}}$：`PageTextStatus::ReadableText` 中含可见有效字符的页数
- $N_{\text{ocr\_layer}}$：`PageTextStatus::OcrLayered` 页数
- $N_{\text{text}} = N_{\text{native}} + N_{\text{ocr\_layer}}$
- $C_{\text{native}}$：所有 `ReadableText` 页的可见有效字符总数
- $R_{\text{native}} = N_{\text{native}} / N$

门槛常量：
```rust
const BORN_DIGITAL_MIN_NATIVE_PAGES: usize = 3;
const BORN_DIGITAL_MIN_NATIVE_CHARS: usize = 500;
const BORN_DIGITAL_MIN_TEXT_PAGE_RATIO: f32 = 0.50;
```

判定规则：
- 若 $N = 0$ → `DocumentReadabilityKind::Empty`；
- 若同时满足：
  1. $N_{\text{native}} \ge 3$
  2. $C_{\text{native}} \ge 500$
  3. $R_{\text{native}} \ge 0.50$
  → **`DocumentReadabilityKind::BornDigital`**；
- 否则若 $N_{\text{text}} > 0$ → **`DocumentReadabilityKind::MixedWithScans`**；
- 否则 → **`DocumentReadabilityKind::ScanDominant`**。

#### 4.2.2 逐页回写规则

| 页面 `text_status` | `BornDigital` | `MixedWithScans` / `ScanDominant` |
| --- | --- | --- |
| `ReadableText` / `OcrLayered` / `Blank` | `needs_ocr = false`, `is_visual_only = false` | `needs_ocr = false`, `is_visual_only = false` |
| `VisualOnly(_)` | **`needs_ocr = false`**, **`is_visual_only = true`** | **`needs_ocr = true`**, `is_visual_only = false` |
| `EncodingCorrupted` / `VectorOutlinedText` / `RasterText` | **`needs_ocr = true`**, `is_visual_only = false` | **`needs_ocr = true`**, `is_visual_only = false` |

PDFium 在文档重判后检查拟放行的位图页。若缩略图存在重复排列的高对比度文字带，将该页标为 `RasterText`。`needs_ocr` 描述页面能否直接得到文字，交付阶段另行检查能否内联整页图像。

#### 4.2.3 关键边界场景验算

| 场景 | $N$ | $N_{\text{native}}$ | $C_{\text{native}}$ | $R_{\text{native}}$ | 文档判定 | 最终行为 |
| --- | --- | --- | --- | --- | --- | --- |
| IEA 报告（120 页，含 15 页封面/章节大图/全页图表） | 120 | 105 | >50,000 | 87.5% | `BornDigital` | **exit 0**，15 页切图内联，无需 `--allow-partial` |
| 高图表密度研报 / PPT（10 页：5 页正文 + 5 页全页图表） | 10 | 5 | 2,500 | 50.0% | `BornDigital` | **exit 0**，5 页切图内联，无需 `--allow-partial` |
| 单页纯扫描件（`old_scans` 30 份 / 扫描发票） | 1 | 0 | 0 | 0.0% | `ScanDominant` | **exit 4 (`needs_ocr`)**，100% 拦截 |
| 单页矢量转曲信息图（`01030000000141.pdf`） | 1 | 0 | 0 | 0.0% | `ScanDominant` | **exit 4 (`needs_ocr` + `vector_outlined_text`)** |
| 既有测试夹具 `mixed.pdf`（2 页：1 页字 + 1 页扫描） | 2 | 1 (<3) | 17 (<500) | 50.0% | `MixedWithScans` | **exit 4**；`--allow-partial` 返回 **exit 7** |
| 4 页电子+扫描（2 页字 + 2 页扫描） | 4 | 2 (<3) | 800 | 50.0% | `MixedWithScans` | **exit 4**；`--allow-partial` 返回 **exit 7** |
| 10 页扫描主导混排（4 页字 + 6 页扫描） | 10 | 4 | 2,000 | 40.0% (<50%) | `MixedWithScans` | **exit 4**；`--allow-partial` 返回 **exit 7** |
| 50 页隐形 OCR 扫描书 + 3 页漏 OCR 扫描页 | 50 | 0 | 0 | 0.0% | `MixedWithScans` | **exit 4**，精准拦截 3 页漏 OCR 页 |
| 50 页电子报告 + 1 页严重编码乱码页 | 50 | 49 | 30,000 | 98.0% | `BornDigital`（硬不可读不降级） | **exit 4**；`--allow-partial` 跳过坏页返回 **exit 7** |
| 显式局部选页 `--pages 1` 仅提取封面纯图页 | 1 | 0 | 0 | 0.0% | `ScanDominant`（按选中页集评估） | **exit 4**（选中范围 100% 无正文，拦截合理） |

---

### 4.3 第 3 层：切图联动、兜底渲染与 CLI 报告

#### 4.3.1 视觉页切图兜底（`ports/opendataloader-rs/src/layout/figure.rs` & `layout/mod.rs`）

对于 `stats.is_visual_only && !stats.needs_ocr` 的页面，在 `layout::analyze_document` 末尾（`prune_document_images` 之后）执行一次视觉页资产完整性检查 `ensure_visual_page_figure`：

1. **常规位图页**：若该页已有至少 1 个有效可导出的 `LayoutNode::Image`（且非多图条带拼接封面），直接复用现有 `export.rs` 导出原图/位图；页内少量可见文字（如标题、图注）照常保留。
2. **多图拼接 / 叠加矢量图形的整页视觉页**：若 `VisualPageKind::FullPageRaster` 且页面同时存在多张位图拼合（`images.len() >= 2`）或显著叠加矢量路径/标题（`line_arts.len() >= 10`），可合并生成单个覆盖可视内容包围盒的 `LineArtNode { is_figure: true }`（并移除被其覆盖的碎图节点），交由 `export.rs` 的 `render_page_crop` 一次性渲染合成图，避免封面拆碎或丢失叠加艺术字。
3. **全页矢量图 / 地图兜底**：若 `nodes` 中**既无 `Image` 也无 `LineArt(is_figure=true)`**（例如面积超过 `MAX_FIGURE_PAGE_RATIO = 0.88` 的全页矢量图表，或无坐标轴特征的矢量世界地图/示意图），自动聚合该页所有非空图形边界（`images ∪ line_arts ∪ lines ∪ rects` 与 `page_box` 求交），当包围盒宽/高均 `>= 20pt` 时生成 1 个 `LineArtNode { is_figure: true }`，走 `export.rs` 统一切图落盘与内联引用。

> [!IMPORTANT]
> 该兜底仅针对 `is_visual_only && !needs_ocr` 页面生效，不会改变常规图文混排页中 `MAX_FIGURE_PAGE_RATIO = 0.88` 的图表防误框保护，确保常规正文段落和表格识别零回退。

若常规导出未能为视觉页生成资产，导出阶段再渲染一次整页。CLI 根据实际内联结果报告 `visual_only_pages`，无法内联的页报告 `visual_only_pages_not_exported`。

`BornDigital` 的 `RasterText` 和 `VectorOutlinedText` 页在资产导出时保留整页。整页为单张、未裁切的原图时优先复用位图导出，多图或矢量叠加改为整页渲染。图像成功写出并内联后，按原页序交付，并将页码列入 `pages_needing_ocr` 和 `ocr_pages_embedded` 告警。

#### 4.3.2 按输出模式的 CLI 行为与 JSON 报告（`crates/mdspdf-cli/src/worker/content.rs`）

引入明确的输出交付语义（通过函数/枚举表达）：

| 命令 / 输出模式 | 存在 `needs_ocr` 页 | 无 `needs_ocr` 页，但存在 `visual_only_pages` |
| --- | --- | --- |
| `mdspdf info` | `pages_needing_ocr: [...]`，exit `0` | `pages_needing_ocr: []`、`visual_only_pages: [...]`，exit `0` |
| `convert`（GFM/MD 文件、DOCX、HTML，**带切图**） | `BornDigital` 的位图文字和矢量转曲页成功内联时正常交付。无法交付的 OCR 页默认 exit `4`，`--allow-partial` 跳过并 exit `7` | **exit `0`**；切图内联输出；报告 `visual_only_pages` + warning `code: "visual_only_pages"` |
| `convert`（TXT、GFM/MD 写 stdout） / `extract-text`（**无切图**） | 默认 exit `4`；`--allow-partial` 跳过并 exit `7` | **exit `0`**；省略视觉页；报告 `visual_only_pages` + warning `code: "visual_only_pages_omitted"` |

新增非阻断告警格式（与现有 `encoding_issues` / `ocr_text_layer` 告警结构完全一致）：

```json
{
  "code": "visual_only_pages",
  "pages": [1, 14, 42],
  "message": "页面以图片或图表为主，已按图片导出并内联引用"
}
```

无切图模式下：

```json
{
  "code": "visual_only_pages_omitted",
  "pages": [1, 14, 42],
  "message": "纯文本或标准输出模式省略了这些页的图片，保留可提取的正文；如需保留图片请转换为文件型 Markdown、DOCX 或 HTML"
}
```

---

## 5. 模块改动清单（后续实施蓝图）

实施时需严格遵守仓库代码规范（单方法不超过 70 行、文件顶部统一导库、不写不必要注释、不引入多余 `Arc`）：

1. **`ports/opendataloader-rs/src/model.rs`**
   - 定义 `ValidCharCount`、`PageRatio`、`VisualPageKind`、`PageTextStatus`、`DocumentReadabilityKind`；
   - 扩展 `PageStats` 字段（`valid_chars`、`text_status`、`is_visual_only`）。
2. **`ports/opendataloader-rs/src/scan.rs`**
   - 拆分字形候选筛选、中位高度计算、水平伪文本行聚类为多个短小纯函数，替换原 `compute_vector_glyph_metrics`；
   - 重构 `evaluate_page_stats_with_vectors` 输出 `PageTextStatus`；
   - 新增 `reconcile_document_readability(doc: &mut RawDocument) -> DocumentReadabilityKind`（及可复用的页统计切片入口，便于单元测试）。
3. **`ports/opendataloader-rs/src/pdfium/mod.rs`**
   - 在 `extract_document` 收集完所选页面后调用 `reconcile_document_readability(&mut raw)`。
4. **`ports/opendataloader-rs/src/layout/figure.rs` & `ports/opendataloader-rs/src/layout/mod.rs`**
   - 新增 `ensure_visual_page_figures`：对 `is_visual_only && !needs_ocr` 页保障切图节点生成（含全页矢量图兜底与多图拼接封面整页合成）。
5. **`ports/opendataloader-rs/src/markdown.rs`、`crates/mdspdf-core/src/traits.rs`、`crates/engine-pdfium/src/lib.rs`**
   - `PageOutput`、`ExtractedPage` 透传 `is_visual_only: bool`。
6. **`crates/mdspdf-cli/src/worker/content.rs` & `crates/mdspdf-cli/src/main.rs`**
   - `run_info` 报告 `visual_only_pages` 字段；
   - `emit_page_quality_warnings` 根据是否带切图输出 `visual_only_pages` 或 `visual_only_pages_omitted` 告警；
   - `finalize_readable_pages` 将成功内联的 OCR 页计入 `processed_pages`，并对无法交付的 OCR 页保留退出码 `4` / `7`。
7. **`docs/命令参考.md` & `crates/mdspdf-cli/src/cli.rs`**
   - 补充 `visual_only_pages` / `visual_only_pages_omitted` 说明，明确 `--allow-partial` 仅用于真正不可读扫描/乱码页。

---

## 6. 验证与回归测试计划

### 6.1 单元测试（`ports/opendataloader-rs`）

- **单页矢量转曲精准度**：
  - 构造矢量地图/散点图/大色块（`>= 150` 路径、尺寸离散或无水平行排列）→ 归类 `VisualOnly(VectorGraphic)` 而非 `VectorOutlinedText`；
  - 保留既有 `benchmark_regressions.rs`（10 行 × 22 列 = 220 个转曲字形）→ 仍判定 `VectorOutlinedText` 且 `needs_ocr = true`。
- **文档级上下文重判**：
  - 10 页图文报告（5 页正文 >= 500 字 + 5 页封面/全页位图/全页矢量图）→ `BornDigital`，`needs_ocr` 全为 `false`，`is_visual_only` 准确命中 5 页；
  - 1 页纯扫描、2 页 `mixed.pdf`（1 字 + 1 扫描）、4 页（2 字 + 2 扫描）、10 页（4 字 + 6 扫描）→ 均不进入 `BornDigital`，扫描页保持 `needs_ocr = true`；
  - 50 页隐形 OCR 书含 3 页漏 OCR 扫描页 → 保持 `MixedWithScans`，准确检出 3 页 `needs_ocr`；
  - 50 页电子报告含 1 页严重编码乱码页 → 坏页保持 `needs_ocr = true`。
- **视觉页切图兜底**：
  - 构造 `BornDigital` 文档中含 1 页全页矢量图（覆盖 `> 90%` 且无坐标轴）→ `analyze_document` 自动产出 `LineArt(is_figure=true)`，经 `extract_bytes_with_assets` 落盘 PNG 并内联 Markdown。

### 6.2 CLI 集成与基准回归（`crates/mdspdf-cli` + 真实语料）

- `cargo test --workspace` 全量通过（验证 `m1.rs`、`m2.rs` 既有退出码 4/7 与 `--allow-partial` 契约无回归）；
- 新增 CLI 集成测试：模拟多页 IEA 风格图文 PDF（正文 + 封面大图 + 全页矢量图），验证：
  - `mdspdf info` → `pages_needing_ocr: []`、`visual_only_pages: [...]`；
  - `mdspdf convert in.pdf -o out.md`（**不加 `--allow-partial`**）→ 退出码 `0`、`out_assets/` 含视觉页切图且 `out.md` 内联引用、`warnings` 含 `visual_only_pages`；
  - `mdspdf extract-text in.pdf -o out.txt`（**不加 `--allow-partial`**）→ 退出码 `0`、`warnings` 含 `visual_only_pages_omitted`。
- 真实基准复测：
  - `olmOCR-Bench old_scans`（30/30 保持拦截退出码 `4`）；
  - `01030000000141.pdf`（保持矢量转曲拦截退出码 `4`）；
  - `eia_steo_full.pdf` 与真实 IEA PDF 样本（无误拦截、切图完整）。
