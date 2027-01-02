
# 方案要求
    方案使用中文
    写清晰易懂，高可读方案

# 代码架构
    优先使用 Newtype。
    避免不必要的 Arc，优先通过数据结构设计减少共享所有权。
    在线程之间共享数据时，优先考虑 Channel。
    使用 Trait 和类型系统表达抽象。
    避免在高频循环中进行不必要的堆内存分配。

# git
    git commit 用英文

# CI

- Rust 改动提交前，用 `rust-toolchain.toml` 固定的工具链执行 `cargo fmt --all -- --check`。严格 Clippy 要跑两遍。用 `cargo clippy --locked --workspace --all-targets -- -D warnings` 检查默认配置，再在 `--` 前加 
- fuzz

# 核心版面分析架构（opendataloader-rs）

单向无环管线，每阶段只读上游产物：

1. **原始采集（`pdfium/`）**：`raster_rules.rs` 只读探针输出 `raster_candidates`，提取期禁止修改 `RawPage.images/lines`；页面会话与水印索引经 `PageSessionCache` + 共享 `FormFillEnv` 复用；渲染统一走 `rasterizer.rs`（`render.rs`/`export.rs` 均执行 `FPDF_FFLDraw`）。
2. **特征预计算（`layout/features/`）**：每页一次性构建 `PageFeatures`（基础行、文本保护角色、图注词法、矩形合并、网格检测），下游仅读取。
3. **提案与仲裁（`layout/arbiter/`）**：表格与图表提案器只读 `&PageFeatures`，严禁 `table <-> figure` 互相引用；`RegionArbiter` 按序执行 5 条硬规则：R1 标题正文不可撕裂缩边 → R2 图表网格降级移交 → R3 结构化表格优先 → R4 同类提案去重合并 → R5 一次性物化（`materialize_page`）。
4. **冻结线与阅读顺序（`layout/reading_order.rs`）**：Logo 清理、散图拼合、纯视觉页兜底、段落/标题/图注绑定与节点 ID 分配均在 `reading_order::sort` 之前完成，此后禁止增删图框或吞噬正文/标题节点；阅读顺序按“正文+表格主干定栏、浮动图框归位”区分单栏图与跨栏横幅图。

## 模型与公共抽象

- `model/` 按职责拆分：`geometry`、`primitive`、`node`、`figure`、`table`、`config`、`export`；图表与表内图片契约由 `FigureNode`、`AssetRenderPlan` 等类型显式表达，`--no-images` 与带图模式共用同一分析路径。
- 跨模块公共能力统一收口于 `layout/color.rs`、`layout/visitor.rs`、`layout/caption/matcher.rs`。

## 核心模块目录

- `layout/figure/`：proposers、vector_proposer、caption_region、composite、visual_page、logo_filter、materialize、text_guard。
- `layout/table/`：公共内核 `solver`、`projection`、`row_segment`、`scoring`、`pre_arbiter`、`proposers`。
- `layout/table/bordered/`：cell_assign、coarse_rows、normalize、header_detect、special_tables、continuation。
- `layout/table/cluster/`：ruled_rules、ruled_build、borderless、columns、validation、assemble；专项：borderless_special、captioned、multirow、shaded_header、single_hrule、vertical_rules。

