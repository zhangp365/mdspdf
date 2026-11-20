# mdspdf：面向 Agent 的 PDF 通用 CLI

版本 v0.5 草案 · 2026-11-20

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
| Pandoc WASM | 转换文档格式，应用 DOCX 模板 | 将 `pandoc.wasm` 嵌入 `mdspdf`，由编译进 Rust 的 Wasmtime 加载 |

`mdspdf` 负责解析参数、选择能力、校验输入、管理临时文件、提交产物、统一报告和错误。按职责设置适配器，页码、密码文件、产物路径都使用 `mdspdf` 自身的约定。

- **PDF → Markdown** 由 pdf-inspector 提取并写出。
- **合并、拆分和页面编辑** 由 qpdf 处理。
- **PDF → Word** 由 pdf-inspector 提取结构，`mdspdf` 通过 qpdf 读取内嵌图片，再交给 Pandoc WASM 写出 DOCX。
- **DOCX、Markdown、HTML 互转** 由 Pandoc WASM 处理。PDF 命令的参数由 `mdspdf` 定义和解释。

### 2.1 qpdf 的 Rust 调用

- 合并、拆分、抽页、重排、旋转、校验、结构优化和加解密使用 QPDFJob。页数、元数据和对象流读取优先复用 `qpdf-c.h`。Rust 统一经 `engine-qpdf` 的窄 C ABI 调用，C++ 封装层负责调用 qpdf、规范化错误和管理库对象。
- C ABI 仅传定宽整数、布局明确的 C 结构体、带显式长度的字符或字节指针，以及不透明句柄。借用缓冲区的有效期由接口定义。分配方提供对应的释放函数，例如封装层用 `qpdf_oh_free_buffer` 释放 qpdf 分配的流缓冲区。`std::string`、`FILE*`、容器和分配器状态都留在各自一侧。即使构建使用同一 CRT，也遵守这份所有权约定。
- 所有调用 qpdf 的 `extern "C"` 封装声明为 `noexcept`，在函数内部用 `try/catch` 拦截 qpdf 异常、标准 C++ 异常和未知异常，映射为状态码及可读取的诊断。异常路径也要正确释放资源。若使用 Rust 日志回调，回调在 Rust 侧拦截可展开的 panic 并返回错误。CI 从 C++ 封装内部注入异常，验证 Rust 收到错误码、进程继续工作、产物未提交，不让异常真的进入 Rust。
- 图片提取由 qpdf 枚举页面资源并读取图片流，`mdspdf` 负责将支持的图片流转换为可打开的 JPEG 或 PNG，并记录源页码。不支持的编码、颜色空间或蒙版单独报告，原始解码像素不能直接当作图片文件写出。
- 文字水印由 `mdspdf` 用 Rust 生成带字体的叠加页，再由 qpdf 叠加到目标页。图片转 PDF 也由 Rust 生成页面、尺寸和图片内容，qpdf 负责 PDF 对象和写出。两项分别验证中文字体显示和 JPEG、PNG 页面尺寸及透明度。

[pdf-inspector Rust API](https://github.com/firecrawl/pdf-inspector/blob/v1.26.1/docs/rust-api.md) · [qpdf 库概览](https://qpdf.readthedocs.io/en/stable/overview.html) · [qpdf C API](https://github.com/qpdf/qpdf/blob/main/include/qpdf/qpdf-c.h) · [QPDFJob 接口](https://qpdf.readthedocs.io/en/stable/qpdf-job.html) · [Rust FFI 的异常边界](https://doc.rust-lang.org/nomicon/ffi.html#ffi-and-unwinding)

### 2.2 Pandoc WASM 的 Rust 调用

首版采用上游 `wasm32-wasi` 命令行模块，功能按无 Lua 支持的构建设计。Rust 通过 Wasmtime 的 WASI Preview 1 接口启动模块的 `_start`，调用只依赖 WASI。每次转换创建独立的 WASI 环境。M0 锁定具体构建和校验值，并验证模块导入、命令入口、参数、标准流和退出状态。不同构建的 Lua 能力可能不同，首版兼容范围以本方案列出的命令为准。

Rust 将本次转换所需的源文件、模板、图片和配置准备在私有数据目录中，把路径映射为 WASM 内部相对路径。输入资源以只读方式提供，输出写入单独的可写目录，Rust 校验后再提交到用户指定位置。WASM 不继承宿主工作目录、环境变量或网络访问。运行时为每次调用设置时间、内存和输出上限。

[Pandoc WASM 发布说明](https://github.com/jgm/pandoc/releases/tag/3.10.2) · [Pandoc WASM 构建目标](https://github.com/jgm/pandoc/blob/main/Makefile) · [Wasmtime WASI Preview 1](https://docs.wasmtime.dev/api/wasmtime_wasi/p1/index.html)

## 3. 命令设计

位置参数传输入，`-o` 指定输出。常见组合支持短写法，需要指定动作时直接使用英文子命令。

### 3.1 常用短写法

```text
mdspdf report.pdf
mdspdf report.pdf -o report.docx
mdspdf report.pdf -o report.md
mdspdf a.pdf b.pdf -o merged.pdf
mdspdf report.pdf --pages 1-3 -o excerpt.pdf
mdspdf notes.md -o notes.docx
mdspdf report.docx -o report.md
```

- `mdspdf report.pdf` 等同于 `mdspdf info report.pdf`。
- 选页短写法等同于 `mdspdf extract-pages report.pdf --pages 1-3 -o excerpt.pdf`。
- 转换和合并也可显式写成 `mdspdf convert report.pdf -o report.docx` 和 `mdspdf merge a.pdf b.pdf -o merged.pdf`。拆分、旋转和加密使用显式子命令。

#### 路由判定表

按顺序判定。选定操作后即使用该操作的参数规则，解析失败直接报错。路由使用参数和后缀，文件内容校验在选定操作后进行。

| 顺序 | 条件 | 结果 |
| --- | --- | --- |
| 1 | 首个位置参数在 `--` 之前，且匹配显式子命令 | 交给该子命令解析，短写法规则结束 |
| 2 | 同时提供 `-f` 和 `-t` | 选择 `convert`，要求单输入。已识别的后缀只用于校验 |
| 3 | 单个 `.pdf` 输入，未给 `-o`、`-f`、`-t` 或 `--pages` | 选择 `info`，支持 `--json` |
| 4 | 单个 `.pdf` 输入，给了 `--pages` 和 `.pdf` 输出路径，未给 `-f` 或 `-t` | 选择 `extract-pages`，按指定顺序写出，保留重复页 |
| 5 | 其余短写法 | 目标取 `-t`，否则用 `-o` 的后缀推断。源格式取 `-f`，否则按每个输入的后缀推断 |
| 6 | 多输入、每个源都是 PDF，且目标为 PDF | 选择 `merge`，保留输入顺序 |
| 7 | 其他多输入组合 | 返回 2。非 PDF 转换须逐个调用 |
| 8 | 单输入，且源格式与目标格式均已确定 | 按下表选择转换路径，不支持的格式对返回 2 |
| 9 | 其余情况，包括缺少输入或无法确定格式 | 返回 2，并提示缺失参数或适用命令 |

扩展名大小写不敏感。已识别的输入或输出后缀与显式格式冲突时返回 2。无后缀或未识别后缀可显式指定格式。`.md` 和 `.gfm` 可用于 Markdown 方言，默认 `gfm`，显式 `-t markdown` 请求 Pandoc Markdown。`-o -` 没有后缀，短写法须给 `-t`，显式子命令可按自身语义确定输出格式。`--` 后的词按文件名解析，包括与子命令同名或以 `-` 开头的文件名。

路由和格式错误按第 5 节提供提示。`mdspdf report.docx -o report.pdf` 返回 2 和 `unsupported_format`，说明首版不支持 DOCX 转 PDF。

#### 单输入转换矩阵

| 源格式 ↓ / 目标格式 → | MD / GFM | TXT | DOCX | HTML | PDF |
| --- | --- | --- | --- | --- | --- |
| PDF | pdf-inspector | pdf-inspector | pdf-inspector → qpdf 读取图片 → Pandoc WASM | pdf-inspector → GFM → Pandoc WASM | ✗ |
| MD / GFM | Pandoc WASM | Pandoc WASM | Pandoc WASM | Pandoc WASM | ✗ |
| DOCX | Pandoc WASM | Pandoc WASM | — | Pandoc WASM | ✗ |
| HTML | Pandoc WASM | Pandoc WASM | Pandoc WASM | — | ✗ |

`✗` 表示不支持的格式，`—` 表示同格式转换不开放，两者均返回 2 和 `unsupported_format`。TXT 仅作目标。PDF 转 Markdown 默认由 pdf-inspector 直接写出 GFM，显式 `-t markdown` 由 Pandoc WASM 转换提取结果。PDF 合并、抽页及图片转 PDF 等使用各自的 PDF 操作。

### 3.2 PDF 子命令

| 命令 | 作用 |
| --- | --- |
| `mdspdf info in.pdf` | 输出简短摘要，包括页数。加 `--json` 可读取页数、元数据、加密状态、签名信息及可判定的扫描页 |
| `mdspdf validate in.pdf` | 校验文件结构 |
| `mdspdf extract-text in.pdf -o out.txt` | 提取纯文本，可用 `--pages` 限定范围 |
| `mdspdf split in.pdf -o parts/` | 默认每页拆成一个 PDF |
| `mdspdf split in.pdf --every 5 -o parts/` | 每 5 页拆成一个 PDF，剩余页单独成一份 |
| `mdspdf extract-pages in.pdf --pages 1-3,5 -o out.pdf` | 按指定序列选页，允许用 `--pages 5,1-3` 重排 |
| `mdspdf rotate in.pdf --degrees 90 --pages 2-4 -o out.pdf` | 顺时针旋转指定页面 |
| `mdspdf watermark in.pdf --text "内部资料" --pages odd -o out.pdf` | 给指定页添加文字水印 |
| `mdspdf optimize in.pdf -o out.pdf` | 优化 PDF 结构，报告处理前后的体积 |
| `mdspdf encrypt in.pdf --owner-password-file owner.txt --password-file user.txt -o locked.pdf` | 加密。只提供所有者密码时，文件可以无打开密码读取 |
| `mdspdf decrypt locked.pdf --password-file user.txt -o out.pdf` | 使用有效的打开密码或所有者密码解密，以内置版本的实际能力为准 |
| `mdspdf extract-images in.pdf -o images/` | 导出 PDF 中的内嵌图片 |
| `mdspdf images-to-pdf a.png b.jpg -o album.pdf` | 依输入顺序将图片转换为 PDF |

`split` 的 `--every N` 接受正整数，省略时按 `--every 1` 处理。`split --help` 开头列出逐页拆分和每 5 页拆分的完整命令。

#### `--pages` 语法与展开

```ebnf
pages = item, { ",", item } ;
item  = N | N, "-", N | N, "-" | "-", N | "odd" | "even" | "last" ;
N     = nonzero, { digit } ;
nonzero = "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" ;
digit = "0" | nonzero ;
```

- 页码从 1 开始，范围含两端。`N-` 从第 N 页到末页，`-N` 从第 1 页到第 N 页，`odd` 和 `even` 按原文件页码升序展开，`last` 指末页。以 `-` 起头的值用 `--pages=-3` 传入。
- `rotate`、`watermark`、PDF 输入的 `convert` 和 `extract-text` 按集合处理，去重后按源页顺序处理。`extract-pages` 按序列展开，保留写入顺序和重复页，例如 `5,1-3,1` 得到 `5,1,2,3,1`。
- 省略 `--pages` 时，支持该参数的命令默认使用全部页面。零页码、倒序范围、非法语法、越界和展开后为空均返回 2，能读取页数时同时报告实际页数。越界后停止处理，不裁剪，不提交产物。

### 3.3 组件的高级能力

```text
mdspdf pandoc --defaults=book.yaml
mdspdf pandoc -o style.docx --print-default-data-file=reference.docx
mdspdf qpdf --show-npages invoice.pdf
```

`mdspdf pandoc …` 将已支持的 Pandoc 参数按原顺序传给 WASM，保留标准输入、输出和引擎返回的退出状态。`--defaults`、模板和本地图片通过沙箱内路径访问。参数中指定的文件及 `--resource-path` 中显式声明的资源目录由 Rust 按需提供给沙箱。首版验收 `--defaults` 的相对引用，所需文件未提供时返回可操作的路径提示。

首版的格式转换使用离线资源。收到 `--lua-filter`、`-L`、`--filter` 或 `--defaults` 中等效的过滤器配置时，宿主在转换前返回 `unsupported_option`。Pandoc 的 PDF 写出和远程资源获取也在该入口的首版范围之外。

`mdspdf qpdf …` 提供经过验证的 qpdf 检查选项，例如 `--show-npages` 和 `--check`，并通过 QPDFJob 库执行。入口帮助列出支持项，保留该范围内 qpdf 的输出和退出状态。写入操作使用 `mdspdf` 自有命令，以统一校验输出路径、覆盖策略和产物提交。pdf-inspector 通过 `info`、`extract-text` 和 PDF → Markdown 暴露读取能力，位置数据由适配器保留，供后续结构化接口使用。

根命令短写法只接受 `mdspdf` 定义的输入输出组合和选项。高级选项由相应入口解析，每个入口在 `--help` 中说明支持范围。 [Pandoc WASM 发布说明](https://github.com/jgm/pandoc/releases/tag/3.10.2) · [qpdf 检查选项](https://qpdf.readthedocs.io/en/stable/cli.html#pdf-inspection)

### 3.4 签名 PDF 预检

所有从现有 PDF 改写出 PDF 的命令都先检查每个输入，包括 `merge`、`split`、`extract-pages`、`rotate`、`watermark`、`optimize`、`encrypt` 和 `decrypt`。用 qpdf 遍历 AcroForm 中 `/FT` 为 `/Sig` 的字段及其 `/V`，并检查文档 `/Perms` 中的签名引用。识别普通签名、认证签名及 `/DocTimeStamp` 文档时间戳。仅有空白签名字段时可正常处理。存在已填入的签名值但字节范围异常时，也按可能受影响的签名处理。预检和改写须使用同一份输入内容，防止检查后路径被替换。

命中签名时默认返回 2 和 `signed_pdf`，提示原 PDF 的签名可能因重写失效，并标出相应输入。只有显式传入 `--ignore-signatures` 才继续。报告仍附带受影响的输入和 `signatures_may_be_invalidated` 警告。Agent 收到 `signed_pdf` 后应先告知用户影响。因缺少密码或无法解析而未完成检查时，按原因报错，停止改写。`info`、`validate`、内容提取和 PDF 转非 PDF 格式可照常读取可访问的签名文件。

`info --json` 的 `signatures` 示例如下。已完成扫描且未发现签名时为 `[]`。可返回部分信息但尚未完成签名检查时为 `null`，同时给出警告。

```json
{
  "signatures": [
    {"page": 2, "field": "Approval.Signature", "subfilter": "adbe.pkcs7.detached", "bytes_affected": 58234}
  ]
}
```

`page` 为签名控件所在的首个源页面，从 1 开始。无关联页、无字段名或无 `/SubFilter` 时，相应字段为 `null`。`bytes_affected` 为输入文件内有效 `/ByteRange` 各段的字节数之和，缺失或越界时为 `null`。该信息用于识别可能受改写影响的签名，密码学签名验证仍属于后续能力。 [PDF 32000-1 第 12.8 节](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf)

### 3.5 标准输出与 Windows 编码

- `-o -` 显式将单个产物写入标准输出。转换省略 `-o` 时，须用 `-t` 明确选择文本格式才能输出到标准输出。`extract-text` 可直接输出文本。PDF、DOCX 等二进制产物须指定文件或显式使用 `-o -`。拆分、图片导出等目录产物须指定目录。
- 二进制输出只接受管道或重定向的文件。用 `std::io::IsTerminal` 判定标准输出是否为终端，命中时在写入前返回 2 和 `binary_stdout_requires_redirect`。先完成产物预检，再按字节写出。Pandoc 高级入口遵守同一终端规则，无法判断类型的产物按二进制处理。
- `--json` 独占标准输出。需要同时生成文档时，`-o` 必须是文件或目录路径。`--json` 与 `-o -` 冲突时返回 2。`--allow-partial` 生成部分产物同样需要文件路径。文档流、JSON 报告、日志分别使用声明的通道，诊断和人类可读的进度写到标准错误。
- Windows 的文件和管道输出走原始字节写入。若链路使用 C CRT 的 `stdout` 描述符，须在第一次写入前调用 `_setmode(_fileno(stdout), _O_BINARY)`。通过 Rust 的原始句柄写入时无需设置 CRT 模式。帮助和诊断重定向时使用 UTF-8 无 BOM。真实控制台以 Unicode 输出，例如使用 `WriteConsoleW`，通过句柄类型区分控制台与重定向。CI 在不同控制台代码页下检查中文显示，无需用户设置 `chcp`。 [MSVC `_setmode`](https://learn.microsoft.com/en-us/cpp/c-runtime-library/reference/setmode) · [Windows 控制台 Unicode 写入](https://learn.microsoft.com/en-us/windows/console/writeconsole)
- 使用 shell 重定向二进制时，接收端也须保留原始字节。PowerShell 7.4 起的原生命令 `>` 支持字节重定向。较旧的 PowerShell 使用 `-o out.pdf` 等直接写文件方式。 [PowerShell 重定向说明](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_redirection#redirecting-output-from-native-commands)

## 4. PDF 转 Word 和 Markdown

1. **预检**。核对输入、选页和加密状态。对选中页面逐页提取并判断文字质量。输出范围的完整性检查使用逐页结果，快速抽样仅用于概况。统一转换 pdf-inspector 与 CLI 的页码基数。
2. **处理扫描页**。选中范围有无法提取的扫描页时，默认返回 `needs_ocr`，不提交产物。使用 `--allow-partial` 并指定输出文件后，可以生成包含可读页面的文档，同时报告已输出页和缺失页。全范围没有可读内容时仍失败。
3. **提取结构**。使用 pdf-inspector 的逐页 Markdown 接口，保留源 PDF 页码。对选页、中文、跨页表格和多栏阅读顺序做样本验证。
4. **回填图片**。Word 流程通过 qpdf 读取选中页的内嵌图片，按源页码关联并追加到对应页内容附近。记录近似位置警告，验证跨页复用图片和图像格式不受支持时的行为。图片未能回填时登记对应页和原因。
5. **写出**。GFM 直接写出。Word 流程由 Rust 整理提取结果和图片引用，再将 Markdown、图片和参考模板交给 Pandoc WASM。运行时检查 DOCX 包和媒体关系后提交产物。验收时再将文字、标题、表格和布局与原 PDF 对照。

内置默认 Word 模板和中文模板。用户用 `--reference-doc style.docx` 指定模板时优先使用该文件。内置模板可通过配置选择，默认根据提取文字的语言选择。参考文档提供样式、页边距、纸张和页眉页脚。 [Pandoc 参考文档选项](https://pandoc.org/MANUAL.html#option--reference-doc)

## 5. Agent 的调用与报告

`mdspdf --help` 首屏给出查看摘要、转换、合并、选页和拆分的可执行示例。Agent 可以从工具注册、项目说明或 SKILL.md 获得工具名和适用任务。发行文件中内嵌使用说明，可用 `mdspdf skill` 输出，用户可按宿主的方式注册。

- `--json` 将单个报告对象写到标准输出，诊断写到标准错误。自有命令的 `--json` 可放在子命令前后，参数解析、路由或格式校验失败时也返回 JSON。`--` 后的同名文件按位置参数处理。产物路径遵循 3.5 节的规则。
- 报告包含 `schema_version`、`status`、操作及产物清单，并按操作提供页码、所用引擎版本及警告。文件大小变化、签名状态变化和部分交付都需要体现。参数解析和路由错误使用 `status=error`。操作未确定时，`operation` 为 `null`。
- `mdspdf` 自有命令保留输入，默认拒绝覆盖。单文件产物可用 `--force` 明确替换独立目标。目标与任一输入指向同一文件时返回 2。拆分和图片提取写入新目录。临时产物验收成功后再提交，取消、超时和失败时清理未提交产物。
- Agent 根据错误码选择下一步，并把影响交付的警告告诉用户。PDF 中的文本和元数据按数据处理。使用密码文件传递凭证，结构化日志和帮助示例中不记录密码内容。

**参数错误与重试**

- 能确定修正方式时，诊断优先给一条可以直接重试的完整命令，保留原调用的动作、输入、页码和输出目标。例如把 `--evry 5` 改为 `--every 5`。诊断可同时给出对应的 `--help` 入口。
- 意图不明确时说明缺少的参数。能力范围之外的请求直接说明限制。例如 `DOCX → PDF` 返回 `unsupported_format`，`suggestions` 为空数组。
- JSON 错误报告在 `error` 中提供 `code` 和 `message`，在 `suggestions` 中提供建议命令。每条命令使用参数数组，包含程序名，Agent 可直接按参数调用。

例如 `mdspdf split a.pdf --evry 5 -o parts/ --json` 返回退出码 2 和以下报告。

```json
{
  "schema_version": 1,
  "status": "error",
  "operation": "split",
  "outputs": [],
  "error": {"code": "invalid_arguments", "message": "未知参数 --evry，请使用 --every。"},
  "suggestions": [["mdspdf", "split", "a.pdf", "--every", "5", "-o", "parts/", "--json"]]
}
```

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

| 退出码 | 含义 | 报告中的标记 | Agent 下一步 |
| --- | --- | --- | --- |
| 0 | 完整完成，可有警告 | `status=ok` | 检查产物和警告 |
| 1 | 未预期的内部错误或已捕获的 Rust panic | `internal_error` | 保留诊断，报告缺陷 |
| 2 | 参数、格式、路径不可达、覆盖冲突或签名保护 | `invalid_arguments`、`unsupported_option`、`unsupported_format`、`path_unreachable`、`output_exists`、`signed_pdf`、`binary_stdout_requires_redirect` | 修正调用。签名保护需由用户决定是否继续 |
| 3 | 输入内容损坏，或缺少正确密码 | `invalid_input`、`invalid_pdf`、`password_required`、`invalid_password` | 换文件或补充正确密码 |
| 4 | 所选页面需要 OCR，未提交产物 | `needs_ocr` | 选可读页、请求部分交付或说明需要 OCR |
| 5 | 引擎、内置模块或执行阶段写出失败 | `payload_integrity_failed`、`wasm_init_failed`、`engine_failed`、`output_write_failed` | 依据诊断重试或报告缺陷 |
| 6 | 超时或资源超限 | `resource_limit` | 缩小范围后重试 |
| 7 | 已按请求提交部分产物 | `status=partial` | 读取 `skipped_pages` 并告知用户 |
| 130 | 收到 SIGINT 或 Windows 控制台 Ctrl+C | `interrupted` | 结束本次执行 |

退出码 2 表示调用参数、寻址或授权条件需由调用方修正。路径不存在、无法打开、目标目录不可访问都属于 2。退出码 3 表示路径可访问，但文件内容或解密条件不满足。通过预检后才发生的磁盘写入等执行错误属于 5。Rust 命令和内部工作进程保留 panic 展开能力，入口捕获后返回 1。收到可处理的中断时停止工作、清理未提交产物并返回 130。已写入管道的字节无法撤回。

上表用于 `mdspdf` 自有命令。高级入口在引擎正常返回时保留对应退出码。参数超出支持范围、WASM 陷阱、初始化失败和资源超限由宿主报告。`--json` 请求统一报告时使用 `mdspdf` 自有命令。

## 6. 单可执行文件的打包与运行

每个目标平台和架构有一个可直接执行的发行文件，内含全部三个组件、模板、Agent 使用说明和许可声明。校验和、对应源码与构建材料可在同一发行页单独下载。

```text
mdspdf / mdspdf.exe
├─ Rust CLI 与编译进来的 pdf-inspector
├─ 静态链接的 qpdf 与非系统依赖
├─ 编译进来的 Wasmtime 与嵌入的 pandoc.wasm
└─ 内嵌的版本清单、模板、使用说明和许可文本
```

1. **锁定组件**。`engines.lock` 记录引擎和 WASM 运行时版本、源码来源、构建选项及下载件的 SHA-256。发布构建校验 `pandoc.wasm`，嵌入模块、默认数据所需资源和模板。验证最终文件的体积和动态库依赖。各平台锁定同一份 WASM 模块，平台差异由 Rust 宿主和原生库处理。
2. **静态链接 qpdf**。以固定源码版本构建 qpdf 和 C++ 封装层，压缩、JPEG 和加密等非系统依赖也固定版本并静态链接。各平台执行 6.1 节的构建约束和 CI 检查。
3. **运行方式**。qpdf 直接从 Rust 调库，Pandoc 从可执行文件内的 WASM 字节加载。临时目录只存放本次任务的数据和中间产物，无需具备执行权限。PDF 页面操作和默认 PDF → Markdown 路径按需初始化对应引擎。M0 验证目标 Agent 环境的动态代码限制，有限制时验证 Wasmtime 的 Pulley 解释模式能否运行同一模块，同时记录启动、内存和耗时。
4. **平台发布**。先验证 Windows x64、Linux x86_64 的单文件原型。计划发行 Windows x64、Linux x86_64/aarch64、macOS arm64/x86_64，各平台通过净环境验收后发布。Windows 核对动态依赖、签名和终端执行策略，Linux 核对系统库基线和临时目录位于 `noexec` 挂载点时的行为，macOS 核对发行文件签名和下载后的启动表现。

`mdspdf --version` 显示自身和三个组件的锁定版本。`mdspdf doctor --json` 验证 pdf-inspector 与 qpdf 能否读取内置样本，检查 WASM 校验值、实例化结果和最小转换是否成功。运行诊断报告模块或资源损坏、运行限制及临时数据路径错误。导致程序无法启动的系统依赖由打包检查和净环境测试覆盖。 [qpdf 构建选项](https://qpdf.readthedocs.io/en/stable/installation.html) · [Wasmtime Pulley 解释模式](https://docs.wasmtime.dev/examples-pulley.html)

### 6.1 原生运行时和 ABI 的发布约束

| 平台 | 固定构建策略 | CI 发布检查 |
| --- | --- | --- |
| Windows x64 | Rust 目标为 `x86_64-pc-windows-msvc`，使用 `-C target-feature=+crt-static`。发行构建的 qpdf、C++ 封装及全部原生依赖统一使用 `/MT`。使用 vcpkg 时固定为 `x64-windows-static`。CMake 目标使用 `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded` | 检查编译参数和链接指令。检测 `/MD`、`/MDd` 或 CRT 冲突即失败，禁止屏蔽链接冲突。用 `dumpbin /DEPENDENTS` 核对直接依赖，在无额外 VC++ 运行库的干净 Windows 环境运行 |
| Linux x86_64 / aarch64 | 首版使用 GNU 目标，最低 glibc **2.28**。Rust 最终链接和所有原生依赖使用同一目标架构的基线 sysroot。静态链接 `libstdc++` 和所需的 GCC 异常展开运行时，glibc 使用系统库 | 用 `readelf` 检查动态依赖和符号版本，拒绝高于 `GLIBC_2.28` 的需求或对 `libstdc++.so`、`libgcc_s.so` 的动态依赖。在各架构的 glibc 2.28 环境实际运行 PDF 操作和 WASM 转换 |
| macOS arm64 / x86_64 | 静态链接 qpdf 和第三方原生依赖，使用系统 C++ 运行时。各架构固定部署目标 | 核对 `otool -L` 的动态依赖、最低系统版本、签名及实际启动 |

静态链接统一 Windows 运行时配置。跨 C ABI 的数据类型、所有权和异常处理仍按 2.1 节执行。Linux 基线以最终产物的符号表和真实运行结果判定。 [Rust 静态 CRT 设置](https://doc.rust-lang.org/reference/linkage.html#r-link.crt.crt-static) · [MSVC 运行时选项](https://learn.microsoft.com/en-us/cpp/build/reference/md-mt-ld-use-run-time-library) · [vcpkg Windows 三元组](https://learn.microsoft.com/en-us/vcpkg/users/platforms/windows) · [GCC 静态运行时链接选项](https://gcc.gnu.org/onlinedocs/gcc/Link-Options.html)

## 7. 许可证与发行材料

`mdspdf` 自有源码和完整的单文件发行件采用 **GPL-3.0-or-later**（GNU GPL 第 3 版或任何后续版本）。仓库根目录的 `LICENSE` 收录 GPL 第 3 版全文，今后的 Cargo 包元数据使用相同的 SPDX 标识。GPL 第 3 版兼容 qpdf 的 Apache-2.0，Pandoc 的 GPL-2.0-or-later 也允许按 GPL 第 3 版分发组合后的程序。 [Apache 2.0 与 GPL 兼容性](https://apache.org/licenses/GPL-compatibility.html) · [GNU GPL 版本兼容性](https://www.gnu.org/licenses/gpl-faq.en.html#v2v3Compatibility)

第三方组件保留各自的版权、许可和适用的 NOTICE。`mdspdf licenses` 展示项目许可和第三方清单，覆盖 pdf-inspector、qpdf、Pandoc、Wasmtime、原生依赖和内置字体。同一发行页提供与二进制对应的完整源码，包含随发行件交付的组件源码、实际使用的补丁和控制构建的脚本。发布前按锁定版本核对材料。 [GPL 第 3 版第 1、6 节](https://www.gnu.org/licenses/gpl-3.0.html)

## 8. 项目结构

```text
mdspdf/
├─ Cargo.toml
├─ crates/
│  ├─ mdspdf-cli/           # 路由、帮助、错误与机器可读报告
│  ├─ mdspdf-core/          # 操作编排、页码、工作数据和产物提交
│  ├─ engine-inspector/     # Rust 提取接口和页码映射
│  ├─ engine-qpdf/          # qpdf 静态链接、C ABI 和 PDF 操作
│  └─ engine-pandoc-wasm/   # WASI 宿主、文档转换和模板
├─ assets/                  # 模板、SKILL.md、第三方许可与声明
├─ engines.lock
├─ LICENSE                  # 项目的 GPL 第 3 版许可文本
├─ xtask/                   # 获取固定组件、生成资源、验证发行件
└─ tests/                   # PDF 样本、预期产物和端到端任务
```

Rust 负责限制日志和输出大小、超时与清理。pdf-inspector 和 qpdf 处理不可信 PDF 时，M0 验证由同一发行文件以内部工作模式启动进程，验证超时能终止调用且没有未提交产物。内部进程仍通过 Rust 调用同一静态库。密码文件在执行端读取，凭证经库接口在内存中传递，避免将内容放进进程参数和日志。

## 9. 里程碑和验收

| 阶段 | 交付与通过条件 |
| --- | --- |
| M0 单文件原型与样本基线 | Windows 和 Linux 上，从同一个平台发行文件内通过 Rust 调用 qpdf 完成合并和旋转，通过 Wasmtime 的 WASI 命令入口离线完成中文 Markdown → DOCX，保留表格和图片并确认 `--reference-doc` 生效。执行 CRT、动态依赖和异常边界检查，验证 WASM 导入、入口、宿主策略、冷启动和体积。用约 30 份真实样本建立文字、表格、版式与耗时基线 |
| M1 Agent 可用的 CLI | 实现路由判定表、格式矩阵、帮助、退出码、标准输出和 JSON 报告。交付查看摘要、PDF → Markdown、合并、选页和拆分的常用入口。交付 `info` 的签名报告，并在合并、选页和拆分时启用签名预检。执行 Agent 盲测并记录分项结果。接入 qpdf 检查和 Pandoc WASM 高级入口 |
| M2 文件与内容操作 | 完成旋转、加解密、结构优化、图片提取与导入、文字水印和 PDF → DOCX。所有改写命令共用签名预检。验证各命令的选页语义、多栏、中文模板、密码和部分交付 |
| M3 发行 | 通过各平台净环境、并发、失败清理及 Agent 任务集验收。按 GPL-3.0-or-later 发布单文件，附完整对应源码和第三方许可材料 |

**首版验收**

- **单文件交付**：在没有独立安装 qpdf、Pandoc、Wasmtime 和开发工具的净环境中，只复制发行文件，断网完成 PDF → Markdown、PDF → DOCX、合并、拆分和加解密。验证应用目录只读，路径含空格和中文，多实例并发以及异常退出。临时数据目录可读写但不可执行时，上述用例仍须通过。
- **CRT 和异常边界**：Windows 验证静态 CRT、干净环境依赖及 qpdf 缓冲区的分配与释放。Windows 和 Linux 均在实际 C ABI 封装路径中注入可控的 C++ 异常，确认 Rust 收到错误、产物未提交，随后的 qpdf 调用仍可成功。Linux 再验证 glibc 2.28 和静态 C++ 运行时。
- **路由和兼容**：对照判定表和矩阵逐项验证，覆盖显式子命令优先、两个格式参数强制转换、多 PDF 合并、混合输入、`--`、后缀冲突和未知格式。验证摘要和选页的短写法与显式命令行为一致。`DOCX → PDF` 固定返回 2 和 `unsupported_format`，建议数组为空，执行记录应显示无转换引擎调用。qpdf 检查入口与同版本 CLI 对照。Pandoc 高级入口与同一 WASM 模块对照标准流、退出状态、相对资源、模板和图片，并检查过滤器、超限和未授权路径的错误。
- **拆分**：12 页样本默认拆成 12 份。传入 `--every 5` 时，依次产出包含第 1–5 页、第 6–10 页和第 11–12 页的三个 PDF。`--every 0` 返回 2。
- **选页和签名**：验证 `5,1-3,1` 的集合与序列结果、开放范围、奇偶页、倒序和越界诊断。用空白签名字段、普通已签名、认证签名、文档时间戳和异常 `/ByteRange` 样本检查预检。混合签名输入合并时只要一个命中即阻止提交，显式忽略后验证警告和原文件未变。
- **退出码和输出**：分别验证路径错误与内容损坏、panic 兜底、SIGINT 和 Ctrl+C、终端二进制拒绝以及 `--json` 与 `-o -` 冲突。Windows 检查 stdout 经管道和原生重定向后 PDF、DOCX 字节完整，标准错误独立。在控制台代码页 936、65001 下检查中文帮助，并检查重定向的 UTF-8 可直接解析。
- **Agent 免训练**：在新会话提供工具名、输入和任务，测试转换、合并、拆分、选页、查看信息。分开统计无帮助的首条有效命令成功率，以及允许读取一次帮助后的完整交付率。首条命令 90% 是待测目标，产物要验证页数、顺序或内容。
- **状态和质量**：JSON 可独立解析。混排文件全选时默认无产物，显式允许部分交付时得到退出码 7 和准确缺失页。DOCX 在 Word 和 LibreOffice 中验证可打开。按文字完整率、阅读顺序、表格单元格准确率、图文对应和耗时评估真实样本，M0 后确定分类型阈值。
- **覆盖率**：按目标用户的真实请求频率统计完成的任务，单独记录需 OCR、整页渲染、特殊表单、签名、强压缩和高保真还原等未完整交付的需求。首版工期在 M0 确认各平台打包和样本质量后重新估算。

**已有验证**：Windows 上的小样本验证了 pdf-inspector Python 绑定的逐页扫描识别，以及使用原生 Pandoc 3.10 的 PDF → Markdown → DOCX 流程。qpdf 的 Rust 静态链接、嵌入运行 Pandoc WASM 和单文件净环境交付仍待 M0 验证。Agent 首条命令成功率和复杂样本质量也仍待实测。

## 10. 后续路线

1. **扩大 PDF 操作范围**。按任务频率评估表单、书签、附件和签名有效性验证。优先验证 qpdf 的库接口和可保留的文档结构，成熟后再提供统一报告。
2. **整页导图与更高保真转换**。评估 pdf-inspector 的可选 PDFium 渲染能力和单文件分发成本。优化图片定位、跨页表格和多栏阅读顺序。
3. **云端 OCR**。保留原草案的后续方向。独立立项时确定识别结果和可搜索 PDF 的交付方式，用户授权后才上传文件。首版以 `needs_ocr` 报告缺失页。
4. **其他发行渠道**。GitHub Releases 为首发渠道。根据文件体积和平台验证结果，再评估 Homebrew、Scoop、pip 或 npm 渠道。
