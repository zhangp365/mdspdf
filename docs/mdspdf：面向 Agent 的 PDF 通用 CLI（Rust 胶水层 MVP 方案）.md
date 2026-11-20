# mdspdf：面向 Agent 的 PDF 通用 CLI

版本 v0.3 草案 · 2026-11-20

## 1. 目标与首版范围

用 Rust 实现统一的 PDF CLI。每个受支持的平台只发行一个可运行文件 `mdspdf`（Windows 为 `mdspdf.exe`），内置 pdf-inspector、qpdf 和 Pandoc WASM。Agent 拿到文件即可离线调用首版功能，无需训练、另装组件或联网下载运行资源。

首版重点交付三类任务：

- **读内容**：查看 PDF 信息和扫描页提示，提取文字型 PDF 的内容，输出纯文本、Markdown 或可编辑 Word。
- **处理文件和页面**：校验、合并、拆分、选页、重排、旋转、加水印、结构优化、加解密、提取内嵌图片、图片转 PDF。
- **转换文档**：提供常用的 Markdown、DOCX、HTML 互转，并支持 Word 样式模板。

首版识别和报告可能需要 OCR 的页面。本地 OCR、云端 OCR、整页渲染为图片、按目标体积压缩、高保真版式还原和 GUI 都在首版范围之外。扫描型 PDF 仍可合并、拆分、旋转和加密。首版目标是覆盖常见 PDF 工作流，实际覆盖率以目标用户的任务分布和完整交付率为准。

## 2. 三个组件的分工

| 组件 | 职责 | 单文件内的集成方式 |
| --- | --- | --- |
| pdf-inspector | 读取 PDF 内容，逐页提取文字、位置和 Markdown，标记疑似需要 OCR 的页面 | Rust crate 编译进 `mdspdf`，关闭本地 OCR 功能 |
| qpdf | 校验 PDF、读取文件结构、编辑页面、加解密和访问图片流 | 以静态库链接进 `mdspdf`，Rust 经 C ABI 直接调用 |
| Pandoc WASM | 转换文档格式，应用 DOCX 模板和 Lua 过滤器 | 将 `pandoc.wasm` 嵌入 `mdspdf`，由编译进 Rust 的 Wasmtime 加载 |

`mdspdf` 负责解析参数、选择能力、校验输入、管理临时文件、提交产物、统一报告和错误。按职责设置适配器，页码、密码文件、产物路径都使用 `mdspdf` 自身的约定。

- **PDF → Markdown** 由 pdf-inspector 提取并写出。
- **合并、拆分和页面编辑** 由 qpdf 处理。
- **PDF → Word** 由 pdf-inspector 提取结构，`mdspdf` 通过 qpdf 读取内嵌图片，再交给 Pandoc WASM 写出 DOCX。
- **DOCX、Markdown、HTML 互转** 由 Pandoc WASM 处理。PDF 命令的参数由 `mdspdf` 定义和解释。

### 2.1 qpdf 的 Rust 调用

- 合并、拆分、抽页、重排、旋转、校验、结构优化和加解密，优先通过官方 `qpdfjob-c.h` 调用 QPDFJob，由 Rust 构造任务、处理返回值并收集诊断。页数、元数据和对象流读取通过 `qpdf-c.h` 实现。Rust 适配器统一管理句柄和缓冲区的生命周期，C++ 异常留在 C ABI 边界内处理。需要 C++ 专有接口时，只为缺失操作增加薄的 `extern "C"` 封装。
- 图片提取由 qpdf 枚举页面资源并读取图片流，`mdspdf` 负责将支持的图片流转换为可打开的 JPEG 或 PNG，并记录源页码。不支持的编码、颜色空间或蒙版单独报告，原始解码像素不能直接当作图片文件写出。
- 文字水印由 `mdspdf` 用 Rust 生成带字体的叠加页，再由 qpdf 叠加到目标页。图片转 PDF 也由 Rust 生成页面、尺寸和图片内容，qpdf 负责 PDF 对象和写出。两项分别验证中文字体显示和 JPEG、PNG 页面尺寸及透明度。

[pdf-inspector Rust API](https://github.com/firecrawl/pdf-inspector/blob/v1.26.1/docs/rust-api.md) · [qpdf 库概览](https://qpdf.readthedocs.io/en/stable/overview.html) · [qpdf C API](https://github.com/qpdf/qpdf/blob/main/include/qpdf/qpdf-c.h) · [QPDFJob 接口](https://qpdf.readthedocs.io/en/stable/qpdf-job.html)

### 2.2 Pandoc WASM 的 Rust 调用

M0 选择并锁定兼容 Wasmtime 的上游 WASI Preview 1 构建。Rust 通过 Wasmtime 实例化模块，为每次转换创建独立的 WASI 环境，并验证锁定模块的命令入口、参数、标准流及退出状态。Pandoc 3.10.2 的发布说明明确提到了 Wasmtime 兼容性，可作为原型的版本选择依据。

Rust 将本次转换所需的源文件、模板、图片、配置和过滤器准备在私有数据目录中，把路径映射为 WASM 内部相对路径。输入资源以只读方式提供，输出写入单独的可写目录，Rust 校验后再提交到用户指定位置。WASM 不继承宿主工作目录、环境变量或网络访问。运行时为每次调用设置时间、内存和输出上限。

[Pandoc WASM 发布说明](https://github.com/jgm/pandoc/releases/tag/3.10.2) · [Pandoc WASM 构建目标](https://github.com/jgm/pandoc/blob/main/Makefile) · [Wasmtime WASI Preview 1](https://docs.wasmtime.dev/api/wasmtime_wasi/p1/index.html)

## 3. 命令设计

位置参数传输入，`-o` 指定输出。常见组合支持短写法，需要指定动作时直接使用英文子命令。

### 3.1 常用短写法

```text
mdspdf report.pdf -o report.docx
mdspdf report.pdf -o report.md
mdspdf a.pdf b.pdf -o merged.pdf
mdspdf notes.md -o notes.docx
mdspdf report.docx -o report.md
```

`mdspdf convert report.pdf -o report.docx` 和 `mdspdf merge a.pdf b.pdf -o merged.pdf` 是对应的显式写法。PDF 转 Markdown 默认输出 GFM。可用 `-f pdf` 和 `-t gfm` 明确指定格式，`-t markdown` 明确请求 Pandoc Markdown 时由 Pandoc 转换提取结果。显式文本格式可在省略 `-o` 时写入标准输出。显式格式与输出后缀冲突时提示更正。多个本地 PDF 输出到一个 PDF 时，按输入顺序合并。

### 3.2 PDF 子命令

| 命令 | 作用 |
| --- | --- |
| `mdspdf info in.pdf --json` | 输出页数、元数据、加密状态及可判定的扫描页 |
| `mdspdf validate in.pdf` | 校验文件结构 |
| `mdspdf extract-text in.pdf -o out.txt` | 提取纯文本，可用 `--pages` 限定范围 |
| `mdspdf split in.pdf --every 5 -o parts/` | 每 5 页拆成一个 PDF |
| `mdspdf extract-pages in.pdf --pages 1-3,5 -o out.pdf` | 按指定序列选页，允许用 `--pages 5,1-3` 重排 |
| `mdspdf rotate in.pdf --degrees 90 --pages 2-4 -o out.pdf` | 顺时针旋转指定页面 |
| `mdspdf watermark in.pdf --text "内部资料" -o out.pdf` | 添加文字水印 |
| `mdspdf optimize in.pdf -o out.pdf` | 优化 PDF 结构，报告处理前后的体积 |
| `mdspdf encrypt in.pdf --owner-password-file owner.txt --password-file user.txt -o locked.pdf` | 加密。只提供所有者密码时，文件可以无打开密码读取 |
| `mdspdf decrypt locked.pdf --password-file user.txt -o out.pdf` | 使用有效的打开密码或所有者密码解密，以内置版本的实际能力为准 |
| `mdspdf extract-images in.pdf -o images/` | 导出 PDF 中的内嵌图片 |
| `mdspdf images-to-pdf a.png b.jpg -o album.pdf` | 依输入顺序将图片转换为 PDF |

所有 PDF 页码从 1 开始。转换和旋转中的 `--pages` 表示作用范围，抽页中的 `--pages` 表示输出页序。超范围、冲突的主操作、未知参数或无法辨认的输入组合均返回用法错误及适用命令示例。用 `--` 分隔选项和以连字符开头的文件名。根命令和子命令的帮助由 `mdspdf` 提供。

### 3.3 组件的高级能力

```text
mdspdf pandoc --defaults=book.yaml
mdspdf pandoc -o style.docx --print-default-data-file=reference.docx
mdspdf qpdf --show-npages invoice.pdf
```

`mdspdf pandoc …` 将已支持的 Pandoc 参数按原顺序传给 WASM，保留标准输入、输出和引擎返回的退出状态。`--defaults`、模板、Lua 过滤器和本地图片通过沙箱内路径访问。参数中指定的文件及 `--resource-path` 中显式声明的资源目录由 Rust 按需提供给沙箱。首版验收 `--defaults` 的相对引用，所需文件未提供时返回可操作的路径提示。Pandoc WASM 无法联网获取资源或启动外部程序，依赖外部程序的 JSON 过滤器和 PDF 写出不受支持。

`mdspdf qpdf …` 提供经过验证的 qpdf 检查选项，例如 `--show-npages` 和 `--check`，并通过 QPDFJob 库执行。入口帮助列出支持项，保留该范围内 qpdf 的输出和退出状态。写入操作使用 `mdspdf` 自有命令，以统一校验输出路径、覆盖策略和产物提交。pdf-inspector 通过 `info`、`extract-text` 和 PDF → Markdown 暴露读取能力，位置数据由适配器保留，供后续结构化接口使用。

根命令短写法只接受 `mdspdf` 定义的输入输出组合和选项。高级选项由相应入口解析，每个入口在 `--help` 中说明支持范围。 [Pandoc WASM 限制](https://pandoc.org/releases.html#pandoc-3.9-2026-02-03) · [qpdf 检查选项](https://qpdf.readthedocs.io/en/stable/cli.html#pdf-inspection)

## 4. PDF 转 Word 和 Markdown

1. **预检**。核对输入、选页和加密状态。对选中页面逐页提取并判断文字质量。输出范围的完整性检查使用逐页结果，快速抽样仅用于概况。统一转换 pdf-inspector 与 CLI 的页码基数。
2. **处理扫描页**。选中范围有无法提取的扫描页时，默认返回 `needs_ocr`，不提交产物。使用 `--allow-partial` 并指定输出文件后，可以生成包含可读页面的文档，同时报告已输出页和缺失页。全范围没有可读内容时仍失败。
3. **提取结构**。使用 pdf-inspector 的逐页 Markdown 接口，保留源 PDF 页码。对选页、中文、跨页表格和多栏阅读顺序做样本验证。
4. **回填图片**。Word 流程通过 qpdf 读取选中页的内嵌图片，按源页码关联并追加到对应页内容附近。记录近似位置警告，验证跨页复用图片和图像格式不受支持时的行为。图片未能回填时登记对应页和原因。
5. **写出**。GFM 直接写出。Word 流程将固定输入格式、图片、模板和内置过滤器交给 Pandoc WASM。运行时检查 DOCX 包和媒体关系后提交产物。验收时再将文字、标题、表格和布局与原 PDF 对照。

内置默认 Word 模板和中文模板。用户用 `--reference-doc style.docx` 指定模板时优先使用该文件。内置模板可通过配置选择，默认根据提取文字的语言选择。参考文档提供样式、页边距、纸张和页眉页脚。用户显式提供的 Lua 过滤器在内置过滤器之后按参数顺序执行。 [Pandoc 参考文档选项](https://pandoc.org/MANUAL.html#option--reference-doc)

## 5. Agent 的调用与报告

`mdspdf --help` 首屏给出转换、合并、拆分和查看信息的可执行示例。Agent 可以从工具注册、项目说明或 SKILL.md 获得工具名和适用任务。发行文件中内嵌使用说明，可用 `mdspdf skill` 输出，用户可按宿主的方式注册。

- `--json` 将单个报告对象写到标准输出，诊断写到标准错误。转换使用 `--json` 时通过 `-o` 将文档写到文件。
- 报告包含 `schema_version`、`status`、操作、产物清单、页码、所用引擎版本及警告。文件大小变化、签名状态变化和部分交付都需要体现。
- `mdspdf` 自有命令保留输入，默认拒绝覆盖。单文件产物可用 `--force` 明确替换目标。拆分和图片提取写入新目录。临时产物验收成功后再提交，取消、超时和失败时清理未提交产物。
- Agent 根据错误码选择下一步，并把影响交付的警告告诉用户。PDF 中的文本和元数据按数据处理。使用密码文件传递凭证，结构化日志和帮助示例中不记录密码内容。

**部分交付示例**（`--allow-partial --json`）

```json
{
  "schema_version": 1,
  "status": "partial",
  "operation": "convert",
  "outputs": ["report.docx"],
  "processed_pages": [1, 2],
  "skipped_pages": [3],
  "engines": {"pdf-inspector": "x.y.z", "qpdf": "x.y.z", "pandoc-wasm": "x.y.z"},
  "warnings": [{"code": "needs_ocr", "pages": [3]}]
}
```

| 退出码 | 含义 | 报告中的标记 |
| --- | --- | --- |
| 0 | 操作完整完成，可以带警告 | |
| 2 | 命令用法或输出路径有问题 | `invalid_arguments`、`output_exists` |
| 3 | 输入缺失、损坏或需要正确密码 | `invalid_pdf`、`password_required` |
| 4 | 所选页面需要 OCR，未提交产物 | `needs_ocr` |
| 5 | 内置模块校验失败、WASM 初始化失败、引擎执行或产物写出失败 | `payload_integrity_failed`、`wasm_init_failed`、`engine_failed` |
| 6 | 超时或超出资源限制 | `resource_limit` |
| 7 | 已按请求生成部分产物 | `status=partial` |

上表用于 `mdspdf` 自有命令。高级入口在引擎正常返回时保留对应退出码。参数超出支持范围、WASM 陷阱、初始化失败和资源超限由宿主报告。`--json` 请求统一报告时使用 `mdspdf` 自有命令。

## 6. 单可执行文件的打包与运行

每个目标平台和架构有一个可直接执行的发行文件，内含全部三个组件、模板、过滤器、Agent 使用说明和许可声明。校验和、对应源码与构建材料可在同一发行页单独下载。

```text
mdspdf / mdspdf.exe
├─ Rust CLI 与编译进来的 pdf-inspector
├─ 静态链接的 qpdf 与非系统依赖
├─ 编译进来的 Wasmtime 与嵌入的 pandoc.wasm
└─ 内嵌的版本清单、模板、过滤器、使用说明和许可文本
```

1. **锁定组件**。`engines.lock` 记录引擎和 WASM 运行时版本、源码来源、构建选项及下载件的 SHA-256。发布构建校验 `pandoc.wasm`，嵌入模块、默认数据所需资源、模板和过滤器。验证最终文件的体积和动态库依赖。各平台锁定同一份 WASM 模块，平台差异由 Rust 宿主和原生库处理。
2. **静态链接 qpdf**。以固定源码版本构建 qpdf 静态库，构建时同步固定压缩、JPEG 和加密依赖。Windows 验证 MSVC C++ 运行时的链接方式，Linux 和 macOS 检查动态加载项符合声明的系统依赖基线。发行文件无需另装 `libqpdf`、第三方 DLL 或共享库。
3. **运行方式**。qpdf 直接从 Rust 调库，Pandoc 从可执行文件内的 WASM 字节加载。临时目录只存放本次任务的数据和中间产物，无需具备执行权限。PDF 页面操作和默认 PDF → Markdown 路径按需初始化对应引擎。M0 验证目标 Agent 环境的动态代码限制，有限制时验证 Wasmtime 的 Pulley 解释模式能否运行同一模块，同时记录启动、内存和耗时。
4. **平台发布**。先验证 Windows x64、Linux x86_64 的单文件原型。计划发行 Windows x64、Linux x86_64/aarch64、macOS arm64/x86_64，各平台通过净环境验收后发布。Windows 核对动态依赖、签名和终端执行策略，Linux 核对系统库基线和临时目录位于 `noexec` 挂载点时的行为，macOS 核对发行文件签名和下载后的启动表现。

`mdspdf --version` 显示自身和三个组件的锁定版本。`mdspdf doctor --json` 验证 pdf-inspector 与 qpdf 能否读取内置样本，检查 WASM 校验值、实例化结果和最小转换是否成功。运行诊断报告模块或资源损坏、运行限制及临时数据路径错误。导致程序无法启动的系统依赖由打包检查和净环境测试覆盖。 [qpdf 构建选项](https://qpdf.readthedocs.io/en/stable/installation.html) · [Wasmtime Pulley 解释模式](https://docs.wasmtime.dev/examples-pulley.html)

## 7. 许可证与发行材料

pdf-inspector 按 MIT 及其第三方资源声明处理。qpdf 按 Apache 2.0 保留许可证和适用的 NOTICE。Pandoc WASM 按 GPL-2.0-or-later 处理。同一发行页提供与内嵌 WASM 匹配的完整对应源码、构建脚本和有改动时的补丁。可执行文件嵌入许可全文和第三方清单，涵盖 Wasmtime、原生库依赖和内置字体，提供 `mdspdf licenses` 查看。

发布前按当前的单文件发行方式审查静态链接、进程内 WASM 调用、整件许可兼容性和对应源码的分发安排。沙箱提供运行隔离，整个发行件适用的许可仍需按实际集成方式确认。 [qpdf 许可证](https://github.com/qpdf/qpdf/blob/main/LICENSE.txt) · [Pandoc WASM 许可说明](https://github.com/pandoc/pandoc-wasm#license) · [GNU GPL FAQ](https://www.gnu.org/licenses/gpl-faq.en.html#MereAggregation) · [GPL v2 第 3 节](https://www.gnu.org/licenses/old-licenses/gpl-2.0.en.html)

## 8. 项目结构

```text
mdspdf/
├─ Cargo.toml
├─ crates/
│  ├─ mdspdf-cli/           # 路由、帮助、错误与机器可读报告
│  ├─ mdspdf-core/          # 操作编排、页码、工作数据和产物提交
│  ├─ engine-inspector/     # Rust 提取接口和页码映射
│  ├─ engine-qpdf/          # qpdf 静态链接、C ABI 和 PDF 操作
│  └─ engine-pandoc-wasm/   # WASI 宿主、文档转换、模板和 Lua 过滤器
├─ assets/                  # 模板、过滤器、SKILL.md、许可证
├─ engines.lock
├─ xtask/                   # 获取固定组件、生成资源、验证发行件
└─ tests/                   # PDF 样本、预期产物和端到端任务
```

Rust 负责限制日志和输出大小、超时与清理。pdf-inspector 和 qpdf 处理不可信 PDF 时，M0 验证由同一发行文件以内部工作模式启动进程，验证超时能终止调用且没有未提交产物。内部进程仍通过 Rust 调用同一静态库。密码文件在执行端读取，凭证经库接口在内存中传递，避免将内容放进进程参数和日志。

## 9. 里程碑和验收

| 阶段 | 交付与通过条件 |
| --- | --- |
| M0 单文件原型与样本基线 | Windows 和 Linux 上，从同一个平台发行文件内通过 Rust 调用 qpdf 完成合并和旋转，通过 Wasmtime 离线完成中文 Markdown → DOCX，保留表格和图片并确认模板与 Lua 过滤器生效。检查静态链接、WASM 入口、宿主策略、净环境依赖、冷启动、体积及许可路径。用约 30 份真实样本建立文字、表格、版式与耗时基线 |
| M1 Agent 可用的 CLI | 完成短写法、显式命令、帮助、错误和 JSON。用 `info`、PDF → Markdown、合并和拆分验证路由。接入 `mdspdf qpdf` 的检查选项和 `mdspdf pandoc` 的 WASM 兼容选项 |
| M2 文件与内容操作 | 完成页面编辑、加解密、结构优化、图片提取与导入、文字水印和 PDF → DOCX。验证选页、多栏、中文模板、密码和部分交付 |
| M3 发行 | 通过各平台净环境、并发、失败清理及 Agent 任务集验收。发布单文件和对应源码材料 |

**首版验收**

- **单文件交付**：在没有独立安装 qpdf、Pandoc、Wasmtime 和开发工具的净环境中，只复制发行文件，断网完成 PDF → Markdown、PDF → DOCX、合并、拆分和加解密。验证应用目录只读，路径含空格和中文，多实例并发以及异常退出。临时数据目录可读写但不可执行时，上述用例仍须通过。
- **路由和兼容**：PDF → Markdown、合并、拆分只调用各自所需的引擎。验证短写法和对应显式命令产物一致，覆盖 `--`、格式冲突和未知参数。qpdf 检查命令与同版本上游 CLI 对照标准流和退出状态。Pandoc 高级入口与同一 WASM 模块的独立运行结果比对，覆盖标准流、退出状态、`--defaults` 的相对资源、模板、Lua 和图片，同时验证超限和未授权路径的行为。
- **Agent 免训练**：在新会话提供工具名、输入和任务，测试转换、合并、拆分、选页、查看信息。分开统计无帮助的首条有效命令成功率，以及允许读取一次帮助后的完整交付率。首条命令 90% 是待测目标，产物要验证页数、顺序或内容。
- **状态和质量**：JSON 可独立解析。混排文件全选时默认无产物，显式允许部分交付时得到退出码 7 和准确缺失页。DOCX 在 Word 和 LibreOffice 中验证可打开。按文字完整率、阅读顺序、表格单元格准确率、图文对应和耗时评估真实样本，M0 后确定分类型阈值。
- **覆盖率**：按目标用户的真实请求频率统计完成的任务，单独记录需 OCR、整页渲染、特殊表单、签名、强压缩和高保真还原等未完整交付的需求。首版工期在 M0 确认各平台打包和样本质量后重新估算。

**已有验证**：Windows 上的小样本验证了 pdf-inspector Python 绑定的逐页扫描识别，以及使用原生 Pandoc 3.10 的 PDF → Markdown → DOCX 流程。qpdf 的 Rust 静态链接、嵌入运行 Pandoc WASM 和单文件净环境交付仍待 M0 验证。Agent 首条命令成功率和复杂样本质量也仍待实测。

## 10. 后续路线

1. **扩大 PDF 操作范围**。按任务频率评估表单、书签、附件和签名状态检查。优先验证 qpdf 的库接口和可保留的文档结构，成熟后再提供统一报告。
2. **整页导图与更高保真转换**。评估 pdf-inspector 的可选 PDFium 渲染能力和单文件分发成本。优化图片定位、跨页表格和多栏阅读顺序。
3. **云端 OCR**。保留原草案的后续方向。独立立项时确定识别结果和可搜索 PDF 的交付方式，用户授权后才上传文件。首版以 `needs_ocr` 报告缺失页。
4. **其他发行渠道**。GitHub Releases 为首发渠道。根据文件体积和平台验证结果，再评估 Homebrew、Scoop、pip 或 npm 渠道。
