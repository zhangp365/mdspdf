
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

# 核心版面分析架构（opendataloader-rs）

## 1. 单向无环管线（DAG）

1. **原始采集（`pdfium/`）**
   - `pdfium/objects/raster_rules.rs` 仅做只读探针并输出 `RawPage.raster_candidates`，禁止在提取期直接修改 `RawPage.images` 或 `RawPage.lines`。
   - `pdfium/mod.rs` 通过 `PageSessionCache` 与共享 `FormFillEnv` 复用页面会话、水印对象索引与几何信息，避免二次 `Page::load` 与重复水印扫描。
   - `pdfium/rasterizer.rs` 统一渲染核心（`render.rs` 与 `export.rs` 均一致执行 `FPDF_FFLDraw`）。
2. **只读特征预计算（`layout/features/`）**
   - 每页一次性预计算 `PageFeatures`：统一基础行（`BaseLine`）、粗粒度文本保护角色（`ProvisionalTextRole`：标题/连续正文/图注锚点/短标签）、统一中英文图注词法（`layout/caption/matcher.rs`）、单次 `coalesced_rects` 与单次 `detected_grids`。
3. **独立提案与显式仲裁（`layout/arbiter/`）**
   - 表格提案器（`layout/table/proposers.rs`：旋转/有框/横竖线与底纹/无框聚类）与图表提案器（`layout/figure/proposers.rs`：图注复合/矢量图表/位图子图）均只读 `&PageFeatures`，严禁 `table <-> figure` 互相引用。
   - `RegionArbiter` 按固定顺序执行 5 条硬规则：**R1 标题与正文不可撕裂缩边** → **R2 图表网格降级移交** → **R3 结构化表格优先** → **R4 同类提案去重与嵌套合并** → **R5 一次性物化（`materialize_page`）**。
4. **拓扑冻结线与阅读顺序（`layout/mod.rs`、`layout/reading_order.rs`）**
   - 跨页边缘 Logo 清理（`figure/logo_filter.rs`）、邻接散图拼合（`figure/composite.rs`）、纯视觉页兜底（`figure/visual_page.rs`）、段落/列表/标题/图注绑定及节点 ID 分配均在 `reading_order::sort` 之前完成；冻结线之后禁止增删独立图框或吞噬正文/标题节点。
   - `reading_order.rs` 采用“正文+表格主干定栏 + 浮动图框归位”策略，区分轻微越界单栏图与跨栏横幅图。

## 2. 一等公民模型与公共抽象

- `model/` 按职责拆分为 `geometry`、`primitive`、`node`、`figure`、`table`、`config`、`export`；`LayoutNode::Figure(FigureNode)`、`FigureOrigin`、`AssetRenderPlan`、`FigureDetectionMode`、`TableInlineImagePolicy` 显式表达图表与表内图片契约，`--no-images` 与带图模式共用同一版面结构分析路径。
- 跨模块公共能力统一收口于 `layout/color.rs`、`layout/visitor.rs`、`layout/caption/matcher.rs`，避免多套重复实现。

## 3. 核心模块目录划分

- `layout/figure/`：`mod`、`proposers`、`vector_proposer`、`caption_region`、`composite`、`visual_page`、`logo_filter`、`materialize`、`text_guard`、`tests`。
- `layout/table/bordered/`：`mod`、`cell_assign`、`coarse_rows`、`normalize`、`header_detect`、`special_tables`、`continuation`。
- `layout/table/cluster/`：`mod`、`ruled_rules`、`ruled_build`、`borderless`、`columns`、`validation`、`assemble`，以及专项子模块 `compact`、`multirow`、`shaded_header`、`single_column`、`single_hrule`、`text_grid`、`vertical_rules`。

