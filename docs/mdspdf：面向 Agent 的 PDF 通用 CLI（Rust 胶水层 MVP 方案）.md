# mdspdf：面向 Agent 的 PDF 通用 CLI

版本 v0.9 · 2026-12-03（已同步 M3 三平台发行与 `0.9.0` 实施状态）

## 1. 目标与首版范围

`mdspdf` 是面向 Agent 的 Rust PDF CLI。首版为 **Windows x64**、**Linux x86_64** 和 **macOS arm64** 各发行一个可执行文件，内置静态链接的 PDFium、纯 Rust 版面分析引擎 `opendataloader-rs` 和静态链接的 qpdf，可离线完成 PDF 读取、版面分析、默认 Markdown 提取和页面操作。生成 Word、转换 HTML 等操作按需调用系统 Pandoc，缺少依赖时向 Agent 返回安装和重试指引。

- **读内容**。查看 PDF 信息和扫描页提示，提取文字型 PDF 的内容，输出纯文本、Markdown 或可编辑的 Word 文档。
- **处理文件和页面**。校验、合并、拆分、选页、重排、旋转、结构优化、加解密、提取内嵌图片。
- **转换文档**。支持 Markdown、DOCX、HTML 互转，并可应用 Word 样式模板。

首版识别和报告可能需要 OCR 的页面。扫描型 PDF 可合并、拆分、旋转和加密。文字水印、图片转 PDF、OCR、整页渲染为图片、按目标体积压缩、高保真版式还原和 GUI 留待后续评估。按目标用户的任务分布和完整交付率衡量首版覆盖率。

## 2. 组件与职责

| 组件 | 职责 | 集成方式 |
| --- | --- | --- |
| PDFium | 解析 PDF 页面内容流，抽取文字、字形度量、路径线条和图像位置原语，判定疑似需要 OCR 的页面 | 以静态库链接进 `mdspdf`（禁用 V8、XFA 和 PartitionAlloc），经 `ports/opendataloader-rs` 的直接 C FFI 调用 |
| `opendataloader-rs` | 纯 Rust 规则版面分析引擎（移植自 `opendataloader-pdf` 与 `veraPDF-wcag-algs` 核心算法），完成多栏阅读顺序、标题/列表/页眉页脚、有框/无框及跨页续表和中文间距处理，生成 Markdown | 主仓自包含 Rust crate（`ports/opendataloader-rs`，对 `mdspdf-core` 零依赖）编译进 `mdspdf` |
| qpdf | 校验 PDF、读取文件结构、编辑页面、加解密和访问图片流 | 以静态库链接进 `mdspdf`，Rust 经 C ABI 直接调用 |
| Pandoc | 转换文档格式，应用 DOCX 模板 | 按需启动系统 `PATH` 中的 Pandoc 可执行文件 |

`mdspdf` 负责解析参数、选择能力、校验输入、管理临时文件、提交产物、统一报告和错误。按职责设置适配器，页码、密码文件、产物路径都使用 `mdspdf` 自身的约定。

- **PDF → Markdown** 由 PDFium 抽取选中页原语、经 `opendataloader-rs` 完成版面分析并写出（简单表为 GFM 管道表，含合并单元格或多段块的复杂表为精简内联 HTML `<table>`）。
- **合并、拆分和页面编辑** 由 qpdf 处理。
- **PDF → Word** 由 PDFium 与 `opendataloader-rs` 提取结构（合并单元格经 Pandoc AST 桥接保留 `gridSpan` / `vMerge`），`mdspdf` 通过 qpdf 读取内嵌图片，再交给 Pandoc 写出 DOCX。
- **DOCX、Markdown、HTML 互转** 由系统 Pandoc 处理。

### 2.1 qpdf 与 PDFium 的 Rust 调用

- 合并、拆分、抽页、重排、旋转、校验、结构优化和加解密使用 QPDFJob。页数、元数据和对象流读取优先复用 `qpdf-c.h`。Rust 统一经 `engine-qpdf` 的窄 C ABI 调用，C++ 封装层负责调用 qpdf、规范化错误和管理库对象。
- C ABI 仅传定宽整数、布局明确的 C 结构体、带显式长度的字符或字节指针，以及不透明句柄。借用缓冲区的有效期由接口定义。分配方提供对应的释放函数，例如封装层用 `qpdf_oh_free_buffer` 释放 qpdf 分配的流缓冲区。`std::string`、`FILE*`、容器和分配器状态都留在各自一侧。即使构建使用同一 CRT，也遵守这份所有权约定。
- 所有调用 qpdf 的 `extern "C"` 封装声明为 `noexcept`，在函数内部用 `try/catch` 拦截 qpdf 异常、标准 C++ 异常和未知异常，映射为状态码及可读取的诊断。异常路径也要正确释放资源。若使用 Rust 日志回调，回调在 Rust 侧拦截可展开的 panic 并返回错误。CI 从 C++ 封装内部注入异常，验证 Rust 收到错误码、进程继续工作、产物未提交，不让异常真的进入 Rust。
- 图片提取由 qpdf 枚举页面资源并读取图片流，`mdspdf` 负责将支持的图片流转换为可打开的 JPEG 或 PNG，并记录源页码。不支持的编码、颜色空间或蒙版单独报告，原始解码像素不能直接当作图片文件写出。
- PDFium 通过 `ports/opendataloader-rs` 直接声明所需 C FFI 并由 RAII 句柄管理资源。工作进程级采用 `Once` 单次 `FPDF_InitLibrary()` 配合 `Mutex<()>` 复用会话；大文件经 `FPDF_LoadCustomDocument` 流式读取；加密输入先经 qpdf 解密到内存后再由 PDFium 内存加载，明文不落盘。双原生库共存时，通过 `libjpeg-turbo` 内部符号前缀与 Linux 下静态 `libc++`/`libc++abi` 符号隔离避免符号冲突。

[PDFium](https://pdfium.googlesource.com/pdfium/) · [PDFium 与版面引擎移植方案](PDFium与版面引擎移植方案.md) · [qpdf 库概览](https://qpdf.readthedocs.io/en/stable/overview.html) · [qpdf C API](https://github.com/qpdf/qpdf/blob/main/include/qpdf/qpdf-c.h) · [QPDFJob 接口](https://qpdf.readthedocs.io/en/stable/qpdf-job.html) · [Rust FFI 的异常边界](https://doc.rust-lang.org/nomicon/ffi.html#ffi-and-unwinding)

### 2.2 调用系统 Pandoc

先由命令路由确定是否需要 Pandoc。需要时从 `PATH` 查找 `pandoc.exe` 或 `pandoc`，用解析到的绝对路径执行 `--version`，并用同一路径启动转换。M0 在两个目标上确认最低兼容版本并记录实测版本。依赖诊断见 5.2 节。

Rust 使用参数数组直接启动 Pandoc。PDF 转换生成的 Markdown、图片和内置模板放在本次任务的临时目录，图片引用指向提取出的本地文件。直接转换文档时，按本地路径传入输入文件和用户指定的资源目录。文件产物先写入临时文件，校验成功后再提交。超时和取消按 8.1 节处理。

Pandoc 以当前账号权限运行，沿用运行环境的文件和网络权限。Agent 应传入可信的文档、模板和配置。 [Pandoc 安全说明](https://pandoc.org/MANUAL.html#a-note-on-security)

## 3. 命令设计

位置参数传输入，`-o` 指定输出。常见组合支持短写法，需要指定动作时直接使用英文子命令。

完整命令、参数及当前交付状态集中维护在[命令参考](命令参考.md)。M1 盲测后的兼容增补包括 `select`、`-i/--input`、`-p`、`--size`、`help [COMMAND]` 及受约束的末尾输出路径；先按命令参考中的规则规范化输入输出，再应用下述路由表。`info` 默认文本已补齐标题、作者、OCR 页和签名摘要。此处保留原始设计和里程碑范围。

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
| PDF | PDFium + `opendataloader-rs` | PDFium + `opendataloader-rs` | PDFium + `opendataloader-rs` + qpdf → Pandoc（见第 4 节） | PDFium + `opendataloader-rs` → GFM/HTML → Pandoc | ✗ |
| MD / GFM | Pandoc | Pandoc | Pandoc | Pandoc | ✗ |
| DOCX | Pandoc | Pandoc | — | Pandoc | ✗ |
| HTML | Pandoc | Pandoc | Pandoc | — | ✗ |

`✗` 表示不支持的格式，`—` 表示同格式转换不开放，两者均返回 2 和 `unsupported_format`。TXT 仅作目标。PDF 转 Markdown 默认由内置 PDFium + `opendataloader-rs` 直接写出 GFM（复杂合并表保留精简内联 HTML `<table>`），显式 `-t markdown` 时调用 Pandoc 转换提取结果。PDF 合并和抽页使用各自的操作。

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
| `mdspdf optimize in.pdf -o out.pdf` | 优化 PDF 结构，报告处理前后的体积 |
| `mdspdf encrypt in.pdf --owner-password-file owner.txt --password-file user.txt -o locked.pdf` | 加密。只提供所有者密码时，文件可以无打开密码读取 |
| `mdspdf decrypt locked.pdf --password-file user.txt -o out.pdf` | 使用有效的打开密码或所有者密码解密，以内置版本的实际能力为准 |
| `mdspdf extract-images in.pdf -o images/` | 导出 PDF 中的内嵌图片 |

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
- `rotate`、PDF 输入的 `convert` 和 `extract-text` 按集合处理，去重后按源页顺序处理。`extract-pages` 按序列展开，保留写入顺序和重复页，例如 `5,1-3,1` 得到 `5,1,2,3,1`。
- 省略 `--pages` 时，支持该参数的命令默认使用全部页面。零页码、倒序范围、非法语法、越界和展开后为空均返回 2，能读取页数时同时报告实际页数。越界后停止处理，不裁剪，不提交产物。

### 3.3 组件的高级能力

```text
mdspdf pandoc --defaults=book.yaml
mdspdf pandoc -o style.docx --print-default-data-file=reference.docx
mdspdf qpdf --show-npages invoice.pdf
```

`mdspdf pandoc …` 调用系统 Pandoc，支持本地文档转换、标准输入、模板和默认参考文档导出。该入口保留 Pandoc 的标准流和正常退出码。`--resource-path` 可指定图片目录。`--defaults` 接受一份本地配置，其中的 `${.}` 指向该配置文件所在的目录。

`mdspdf pandoc --help` 列出支持的参数及配置键，包括本地输入输出、格式、模板和资源路径。Lua 或外部过滤器、自定义读写器、嵌套配置和 PDF 输出返回 `unsupported_option`。 [Pandoc 配置文件](https://pandoc.org/MANUAL.html#defaults-files)

`mdspdf qpdf …` 通过 QPDFJob 执行 `--show-npages`、`--check` 等检查选项，并保留 qpdf 的输出和退出状态。入口帮助列出支持项。写入 PDF 使用 `mdspdf` 自有命令，统一校验输出路径、覆盖策略和产物提交。 [qpdf 检查选项](https://qpdf.readthedocs.io/en/stable/cli.html#pdf-inspection)

PDFium 与 `opendataloader-rs` 的读取和版面分析能力通过 `info`、`extract-text` 和 PDF → Markdown / DOCX / HTML 提供。`ports/opendataloader-rs` 保留页面原语与版面 AST，供后续结构化接口使用。

### 3.4 签名 PDF 预检

所有从现有 PDF 改写出 PDF 的命令都先检查每个输入，包括 `merge`、`split`、`extract-pages`、`rotate`、`optimize`、`encrypt` 和 `decrypt`。用 qpdf 遍历 AcroForm 中 `/FT` 为 `/Sig` 的字段及其 `/V`，并检查文档 `/Perms` 中的签名引用。识别普通签名、认证签名及 `/DocTimeStamp` 文档时间戳。仅有空白签名字段时可正常处理。存在已填入的签名值但字节范围异常时，也按可能受影响的签名处理。预检和改写须使用同一份输入内容，防止检查后路径被替换。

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

1. **预检**。核对输入、选页和加密状态。需要 Pandoc 的路径先检查依赖，再提取页面。加密输入先经 qpdf 解密到内存后交由 PDFium 内存加载，明文不落盘。通过 `engine-pdfium` 统一转换 0-based 内部页索引（`PageIndex`）与 CLI 1-based 页码，仅加载和抽取选中页面，并逐页判断文字质量与扫描页信号。
2. **处理扫描页**。选中范围有无法提取的扫描页时，默认返回 `needs_ocr`，不提交产物。使用 `--allow-partial` 并指定输出文件后，可以生成包含可读页面的文档，同时报告已输出页和缺失页。全范围没有可读内容时仍失败。
3. **提取结构**。由 PDFium 抽取选中页的文字、字形、线条和图像原语，经 `opendataloader-rs` 完成多栏阅读顺序、标题/列表识别、有框/无框及跨页续表识别与中文间距处理，保留源 PDF 页码。简单表输出 GFM 管道表，含合并单元格或多段块的复杂表输出精简内联 HTML `<table>`。
4. **回填图片**。Word 流程通过 qpdf 读取选中页的内嵌图片，按源页码关联并追加到对应页内容附近。记录近似位置警告，验证跨页复用图片和图像格式不受支持时的行为。图片未能回填时登记对应页和原因。
5. **写出**。GFM 直接写出。Word 流程由 Rust 整理提取结果、通过 Pandoc AST 桥接保留内联 HTML 表的合并跨度（`gridSpan` / `vMerge`）并附加图片引用，再调用系统 Pandoc 生成 DOCX。检查 DOCX 包和媒体关系后提交产物。验收时将文字、标题、表格和布局与原 PDF 对照。

内置默认 Word 模板和中文模板。用户用 `--reference-doc style.docx` 指定模板时优先使用该文件。内置模板可通过配置选择，默认根据提取文字的语言选择。参考文档提供样式、页边距、纸张和页眉页脚。 [Pandoc 参考文档选项](https://pandoc.org/MANUAL.html#option--reference-doc)

## 5. Agent 的调用与报告

`mdspdf --help` 首屏给出查看摘要、转换、合并、选页、拆分、旋转、加密和图片提取的可执行示例，以及全部命令与关键参数；具体命令细则通过 `mdspdf help COMMAND` 或 `mdspdf COMMAND --help` 获取。不再保留易混淆的独立 `skill` 子命令。

### 5.1 报告与重试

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
  "engines": {"pdfium": "x.y.z", "opendataloader-rs": "x.y.z", "qpdf": "x.y.z", "pandoc": "x.y.z"},
  "warnings": [{"code": "needs_ocr", "pages": [3]}]
}
```

### 5.2 Pandoc 缺失或版本不兼容

需要 Pandoc 的命令在依赖检查失败时返回退出码 8。`PATH` 找不到可执行文件时报 `dependency_missing`。`--version` 无法确认兼容版本或检测到版本过旧时报 `dependency_incompatible`。JSON 报告的 `dependency` 包含 `name`、`minimum_version`、`found_version` 和 `install_url`。`found_version` 记录检测到的版本，无法取得时为 `null`。`suggestions` 保留安装后可重试的原命令，产物清单为空。

`--help` 和依赖诊断都提供安装或升级指引。Agent 按宿主权限执行安装或提示用户。

- Windows 可用 `winget install --source winget --exact --id JohnMacFarlane.Pandoc`，也可使用官方安装包。
- macOS 可用 `brew install pandoc`，或安装官方 `pandoc-3.10-arm64-macOS.pkg`；在 GUI 宿主中运行 Agent 时，需确保 `PATH` 包含 `/opt/homebrew/bin`。
- Linux 可通过发行版包管理器安装兼容版本。仓库版本过旧时，使用 Pandoc 官方提供的 Linux 软件包或压缩包。

安装后，Agent 在执行转换的环境中运行 `pandoc --version`，确认 `PATH` 可发现兼容版本，再重试原命令。 [Pandoc 官方安装指南](https://pandoc.org/installing.html)

### 5.3 退出码

| 退出码 | 含义 | 报告中的标记 | Agent 下一步 |
| --- | --- | --- | --- |
| 0 | 完整完成，可有警告 | `status=ok` | 检查产物和警告 |
| 1 | 未预期的内部错误或已捕获的 Rust panic | `internal_error` | 保留诊断，报告缺陷 |
| 2 | 参数、格式、路径不可达、覆盖冲突或签名保护 | `invalid_arguments`、`unsupported_option`、`unsupported_format`、`path_unreachable`、`output_exists`、`signed_pdf`、`binary_stdout_requires_redirect` | 修正调用。签名保护需由用户决定是否继续 |
| 3 | 输入内容损坏，或缺少正确密码 | `invalid_input`、`invalid_pdf`、`password_required`、`invalid_password` | 换文件或补充正确密码 |
| 4 | 所选页面需要 OCR，未提交产物 | `needs_ocr` | 选可读页、请求部分交付或说明需要 OCR |
| 5 | 引擎启动、执行或写出失败 | `engine_failed`、`output_write_failed` | 依据诊断重试或报告缺陷 |
| 6 | 超时或资源超限 | `resource_limit` | 缩小范围后重试 |
| 7 | 已按请求提交部分产物 | `status=partial` | 读取 `skipped_pages` 并告知用户 |
| 8 | 缺少 Pandoc 或无法确认版本兼容 | `dependency_missing`、`dependency_incompatible` | 按提示安装或升级，确认版本后重试 |
| 130 | 收到 SIGINT 或 Windows 控制台 Ctrl+C | `interrupted` | 结束本次执行 |

退出码 2 表示调用参数、寻址或授权条件需由调用方修正。路径不存在、无法打开、目标目录不可访问都属于 2。退出码 3 表示路径可访问，但文件内容或解密条件不满足。通过预检后才发生的磁盘写入等执行错误属于 5。Rust 命令和内部工作进程保留 panic 展开能力，入口捕获后返回 1。收到可处理的中断时停止工作、清理未提交产物并返回 130。已写入管道的字节无法撤回。

上表用于 `mdspdf` 自有命令。高级入口在引擎正常返回时保留对应退出码。参数错误、依赖检查失败、启动失败和超时由 `mdspdf` 报告。统一 JSON 报告通过 `mdspdf` 自有命令获取。

## 6. 单可执行文件的打包与运行

首版发行 `mdspdf.exe`（Windows x64）、`mdspdf`（Linux x86_64）和 `mdspdf`（macOS arm64）。每个文件包含内置 PDF 引擎、模板和完整许可声明。Pandoc 由需要文档转换的环境单独安装。校验和（`SHA256SUMS`）、对应源码、PDFium 源码包与构建元数据可在同一发行页下载。

```text
mdspdf / mdspdf.exe
├─ Rust CLI 与纯 Rust 版面分析引擎 opendataloader-rs
├─ 静态链接的 PDFium、qpdf 与非系统依赖（zlib、libjpeg-turbo 等）
└─ 内嵌的版本清单、模板和完整许可与 NOTICE 文本
```

1. **锁定组件**。`engines.lock` 记录内置引擎和原生依赖的版本、源码来源、构建选项、macOS `minos` 基线及下载件的 SHA-256。另记录 Pandoc 的最低兼容版本及三个平台验收使用的版本。发布构建检查最终文件的体积和动态库依赖。
2. **静态链接原生引擎**。以固定源码版本构建 qpdf、C++ 封装层与非系统依赖（压缩、JPEG 和原生加密），并静态链接固定归档版本的 PDFium（禁用 V8、XFA 与 PartitionAlloc）。通过 `libjpeg-turbo` 内部符号前缀、Linux 下静态 `libc++`/`libc++abi` 符号隔离以及 macOS 下共用系统 `/usr/lib/libc++.1.dylib` 避免链接冲突。各平台执行 6.1 节的构建约束和 CI 检查。
3. **运行方式**。内置工作进程从 `mdspdf` 自身启动，系统 Pandoc 从其安装位置启动。临时目录只存放任务数据和中间产物，可放在 Linux 的 `noexec` 挂载点。
4. **平台发布**。三个目标按第 9 节验收后发行。Windows 核对动态依赖、校验和及带 MOTW 的终端执行；Linux 核对 glibc 2.35 基线与 `noexec` 临时目录；macOS 核对动态依赖白名单、`minos 12.0`、ad-hoc 签名与 Gatekeeper / 隔离属性处理说明。

`mdspdf --version` 显示程序版本、目标三元组、构建提交与内置引擎版本（`qpdf`、`PDFium`、`opendataloader-rs` 及 Pandoc 最低兼容版本）。`mdspdf doctor --json` 验证 PDFium、`opendataloader-rs` 与 qpdf 能否读取内置样本，并报告 Pandoc 的路径、版本和可用状态。检测到兼容版本时，再执行一次最小转换。报告分别列出 PDF 操作与文档转换的可用状态。 [qpdf 构建选项](https://qpdf.readthedocs.io/en/stable/installation.html)

### 6.1 原生运行时和 ABI 的发布约束

| 平台 | 固定构建策略 | CI 发布检查 |
| --- | --- | --- |
| Windows x64 | Rust 目标为 `x86_64-pc-windows-msvc`，使用 `-C target-feature=+crt-static`。发行构建的 qpdf、C++ 封装、PDFium 静态归档及全部原生依赖统一使用 `/MT`（`MT_StaticRelease`），工具链要求 MSVC **14.44+**（Visual Studio 2022 17.14+）。CMake 目标使用 `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded` | 检查编译参数、MSVC 版本和链接指令。检测 `/MD`、`/MDd` 或 CRT 冲突即失败，禁止屏蔽链接冲突。用 `dumpbin /DEPENDENTS` 核对直接依赖，拒绝 PDFium/qpdf/VC++ 动态库，在无额外 VC++ 运行库的干净 Windows 环境运行 |
| Linux x86_64 | 使用 GNU 目标，基线为 Ubuntu 22.04（最高 glibc **2.35**）。qpdf 静态链接 `libstdc++`，PDFium 随附的静态 `libc++`/`libc++abi` 经符号隔离后静态链接，并显式静态链接 `libgcc_eh`，使用固定 Rust 工具链自带的 LLD 链接；glibc 使用系统库 | 用 `readelf` 检查动态依赖和符号版本，拒绝高于 `GLIBC_2.35` 的需求或对 `libstdc++.so`、`libc++.so`、`libgcc_s.so`、`libpdfium.so` 的动态依赖。在 glibc 2.35 环境实际运行 PDF 操作，并验证该环境可安装的兼容 Pandoc |
| macOS arm64 | Rust 目标为 `aarch64-apple-darwin`，设置 `MACOSX_DEPLOYMENT_TARGET=12.0`（与实测 PDFium 归档 `minos` 一致）与 `CMAKE_OSX_ARCHITECTURES=arm64`。qpdf 与 PDFium 静态归档（`use_custom_libcxx=false`）共用系统 `/usr/lib/libc++.1.dylib`，链接 `CoreFoundation` 与 `CoreGraphics`，忽略 `/opt/homebrew` 和 `/usr/local` | 用 `lipo -archs` 验证仅含 `arm64`；用 `otool -L` 校验动态依赖白名单（仅 `/usr/lib/libSystem.B.dylib`、`/usr/lib/libc++.1.dylib`、`/usr/lib/libiconv.2.dylib` 与 `/System/Library/Frameworks/*`），拒绝 Homebrew/第三方动态库；用 `otool -l` 验证 `LC_BUILD_VERSION` `minos <= 12.0`；用 `codesign --verify --strict` 验证签名有效 |

静态链接统一 Windows 运行时配置。跨 C ABI 的数据类型、所有权和异常处理仍按 2.1 节执行。Linux 基线以最终产物的符号表和真实运行结果判定。 [Rust 静态 CRT 设置](https://doc.rust-lang.org/reference/linkage.html#r-link.crt.crt-static) · [MSVC 运行时选项](https://learn.microsoft.com/en-us/cpp/build/reference/md-mt-ld-use-run-time-library) · [vcpkg Windows 三元组](https://learn.microsoft.com/en-us/vcpkg/users/platforms/windows) · [GCC 静态运行时链接选项](https://gcc.gnu.org/onlinedocs/gcc/Link-Options.html)

## 7. 许可证与发行材料

`mdspdf` 主项目自有源码采用 **Apache License 2.0（`Apache-2.0`）**，`ports/opendataloader-rs` 中源自 `veraPDF-wcag-algs` 的若干文件采用文件级弱 Copyleft 许可 **Mozilla Public License 2.0（`MPL-2.0`）**，单文件发行件综合 SPDX 为 **`Apache-2.0 AND MPL-2.0`**（`0.9.0`–`0.9.7` 历史版本曾采用 `GPL-3.0-or-later`，自 `0.9.8` 起切换为当前许可）。仓库根目录的 `LICENSE` 收录 Apache-2.0 全文，`LICENSE-MPL-2.0` 收录 MPL-2.0 全文，Cargo 包元数据使用对应 SPDX 标识，兼容 qpdf（Apache-2.0）、PDFium（BSD-3-Clause AND Apache-2.0 及随附兼容许可依赖）、`opendataloader-pdf` 移植来源（Apache-2.0）以及 `veraPDF-wcag-algs` 移植来源（选用其 `MPL-2.0` 许可分支）。

随发行件交付的第三方组件与洁净室 DOCX 参考模板（不含嵌入字体，随本项目采用 `Apache-2.0`）保留各自的版权、许可和适用的 NOTICE，统一归集在 `assets/licenses/`（汇总见 [第三方许可声明](../assets/licenses/THIRD_PARTY_NOTICES.md)，并由 `xtask/sync_licenses.py` 校验防漂移），已内嵌进二进制并由 `mdspdf licenses`（别名 `license`，支持 `--summary` 与 `--json`）直接列出。同一发行页提供完整发行源码归档，包含随发行件交付的组件源码、实际使用的补丁和控制构建的脚本。发布前按锁定版本核对材料。

## 8. 项目结构

```text
mdspdf/
├─ Cargo.toml
├─ crates/
│  ├─ mdspdf-cli/           # 路由、进程监管、帮助、Pandoc AST 桥接和机器可读报告
│  ├─ mdspdf-core/          # 操作编排、页码、工作数据和产物提交
│  ├─ engine-pdfium/        # PDFium + opendataloader-rs 适配层和页码映射
│  ├─ engine-qpdf/          # qpdf 静态链接、C ABI 和 PDF 操作
│  └─ engine-pandoc/        # 检测系统 Pandoc、准备参数和转换资源
├─ ports/
│  └─ opendataloader-rs/    # 自包含纯 Rust 版面分析引擎与 PDFium C FFI（对 mdspdf-core 零依赖）
├─ assets/                  # 模板、探测样本、第三方许可与声明（assets/licenses/）
├─ engines.lock
├─ LICENSE                  # 主项目的 Apache-2.0 许可文本
├─ LICENSE-MPL-2.0          # opendataloader-rs 中 veraPDF 衍生文件的文件级 MPL-2.0 许可文本
├─ xtask/                   # 获取固定组件、生成资源、校验许可与验证发行件
└─ tests/                   # PDF 样本、预期产物和端到端任务
```

用 Newtype 表达页码等有约束的值，用 Trait 表达引擎操作。任务目录和产物由主进程持有。需要协调标准流读取线程时，通过 Channel 传递事件，循环中复用读写缓冲区。

### 8.1 工作进程与超时

主进程负责路由、超时、取消和产物提交。需要 PDFium/`opendataloader-rs` 或 qpdf 时，主进程用同一可执行文件启动内置工作模式，由工作进程调用内置引擎。工作进程读取密码文件并在内存中将凭证交给库，进程参数只传密码文件路径。需要 Pandoc 时，主进程启动系统 Pandoc 子进程。依赖探测、提取和转换共用一次任务时限。

- Windows 为每次任务建立独立的 Job Object（`KILL_ON_JOB_CLOSE`），在子进程开始执行前完成关联。Linux 为每个直接启动的子进程建立独立进程组并设置 `PR_SET_PDEATHSIG(SIGKILL)`。macOS 为直接子进程建立独立进程组，并通过 `kqueue`（`EVFILT_PROC` + `NOTE_EXIT`）监听父进程退出：内置工作进程自行退出，Pandoc 经 `mdspdf __guard --parent <pid> -- pandoc …` 同组守护并在父进程意外终止时清理整个进程组。超时或取消时终止对应的进程及组内子进程，等待退出并清理临时产物。 [Windows Job Objects](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) · [Linux 进程组](https://man7.org/linux/man-pages/man2/setpgid.2.html)
- 主进程限制子进程的日志和产物大小。超时或超限返回 6，用户中断返回 130。工作进程通过结构化结果交回执行状态和临时产物，最终校验与提交由主进程完成。

## 9. 里程碑和验收

| 阶段 | 交付与通过条件 |
| --- | --- |
| M0 打包与转换原型 | 在 Windows x64 和 Linux x86_64 上通过 Rust 调用静态链接的 qpdf 完成合并和旋转，验证 CRT、glibc 基线、动态依赖及异常边界。调用系统 Pandoc 离线完成中文 Markdown → DOCX，检查表格、图片和 `--reference-doc`，确定最低兼容版本。验证内置工作进程与 Pandoc 子进程均能超时终止。用约 30 份真实样本建立文字、表格、版式与耗时基线 |
| M1 Agent 可用的 CLI | 实现路由、帮助、退出码、标准流和 JSON 报告。交付摘要、默认 PDF → Markdown、合并、选页和拆分，以及 qpdf 检查与 Pandoc 高级入口。完成 `info` 签名报告、改写命令的签名预检和 Pandoc 安装指引。执行 Agent 盲测并记录分项结果 |
| M2 文件与内容操作 | 完成旋转、加解密、结构优化、内嵌图片提取、PDF → DOCX 和其余转换矩阵。所有改写命令共用签名预检。将进程监管接入内置引擎和 Pandoc 的执行路径，验证取消、选页语义、多栏、中文模板、密码和部分交付 |
| M3 发行 | 将 macOS arm64 纳入首版三平台范围；完成 Windows x64、Linux x86_64 与 macOS arm64 的构建检查、净环境、并发强杀与失败清理、跨平台一致性、质量门槛及 Agent 任务集验收。按 GPL-3.0-or-later 发布三个目标的单文件（`0.9.0`），附 `SHA256SUMS`、构建元数据、完整对应源码包、PDFium 源码包和第三方许可材料 |

**首版验收**

- **单文件交付**。在三个目标的净环境中，只复制 `mdspdf`，断网完成默认 PDF → Markdown、合并、拆分、加解密和内嵌图片提取。环境中无需独立安装 qpdf、Pandoc 和开发工具。验证应用目录只读、路径含空格和中文、多实例并发，以及 Windows MOTW、Linux `noexec` 临时目录、macOS NFD 与隔离属性场景。
- **Pandoc 依赖与转换**。在同一净环境中，缺少 Pandoc 时请求 PDF → DOCX，检查退出码 8、`dependency_missing`、安装指引和空产物清单。用旧版本验证 `dependency_incompatible`。按指引离线安装兼容版本后，确认新会话可发现 Pandoc，断网用本地图片和模板重试成功，再验证 Markdown、DOCX、HTML 间的受支持转换和 `doctor` 状态。
- **CRT 和异常边界**。Windows 验证静态 CRT、净环境依赖及 qpdf 缓冲区的分配与释放。三个目标均在实际 C ABI 封装路径中注入可控的 C++ 异常，确认 Rust 收到错误、产物未提交，随后的 qpdf 调用仍可成功。Linux 验证 glibc 2.35 和静态 C++ 运行时；macOS 验证 `arm64`、动态依赖白名单、`minos 12.0` 与有效签名。
- **进程超时与清理**。在三个目标上分别让内置工作进程和 Pandoc 超时，验证任务进程及测试子进程被终止，返回 6，临时产物被清理，已有目标文件内容保持完整。用 SIGINT 和 Ctrl+C 验证取消返回 130，其他并发任务可继续完成；强杀主进程后 2 秒内无残留工作进程或 Pandoc。
- **路由和兼容**。逐项核对判定表和转换矩阵，覆盖显式子命令优先、两个格式参数强制转换、多 PDF 合并、混合输入、`--`、后缀冲突和未知格式。验证摘要和选页短写法。`DOCX → PDF` 返回 2 和 `unsupported_format`，建议数组为空，且无需探测 Pandoc。qpdf 检查入口与同版本 CLI 对照。Pandoc 高级入口与系统 Pandoc 对照标准流、退出码、相对资源、模板和图片，并验证缺失文件、过滤器及 PDF 输出参数的诊断。
- **拆分**。12 页样本默认拆成 12 份。传入 `--every 5` 时，依次产出包含第 1–5 页、第 6–10 页和第 11–12 页的三个 PDF。`--every 0` 返回 2。
- **选页和签名**。验证 `5,1-3,1` 的集合与序列结果、开放范围、奇偶页、倒序和越界诊断。用空白签名字段、普通已签名、认证签名、文档时间戳和异常 `/ByteRange` 样本检查预检。混合签名输入合并时只要一个命中即阻止提交，显式忽略后验证警告和原文件未变。
- **退出码和输出**。分别验证路径错误与内容损坏、panic 兜底、终端二进制拒绝以及 `--json` 与 `-o -` 冲突。Windows 检查 stdout 经管道和原生重定向后 PDF、DOCX 字节完整，标准错误独立。在控制台代码页 936、65001 下检查中文帮助，并检查重定向的 UTF-8 可直接解析。
- **Agent 首次使用**。在新会话提供工具名、输入和任务，测试全命令清单。分开统计无帮助的首条有效命令成功率，以及允许读取一次帮助后的完整交付率（M3 硬门槛为最多一次帮助内交付 ≥ 95%，首条成功率跟踪记录），产物要验证页数、顺序或内容。另记录 Agent 能否在缺少 Pandoc 时按指引完成安装或提示用户，并在依赖就绪后正确重试。
- **状态和质量**。JSON 可独立解析。混排文件全选时默认无产物，显式允许部分交付时得到退出码 7 和准确缺失页。DOCX 在 Word 和 LibreOffice 中验证可打开。M3 将正文字符召回率（≥ 99%）、图片可解码与尺寸（100%）、中文模板（100%）与 Stage 6 回归设为发布硬门槛，多栏（≥ 90%）与表格（≥ 95%）持续跟踪，并记录三平台 95 样本一致性及差异原因。
- **覆盖率**。按目标用户的真实请求频率统计完成的任务，记录需 OCR、文字水印、图片转 PDF、整页渲染、特殊表单、签名、强压缩和高保真还原等未完整交付的需求。

**已有验证**。M3 `0.9.0` 实施与验收详情见 [M3 验收记录](M3验收.md)（历史阶段见 [PDFium 移植验收](PDFium移植验收.md)、[M2 验收记录](M2验收.md)、[M1 验收记录](M1验收.md) 与 [M0 验收记录](M0验收.md)）。Windows x64 与 Linux x86_64（Ubuntu 22.04 / glibc 2.35）已完成全部自动回归、并发压力与强杀清理、3.6 质量硬门槛、95 样本跨平台一致性比对、宿主隔离净环境 6 类场景、Windows 代码页 936/65001 控制台验证、发行打包及 Linux 对应源码断网重建；macOS arm64 原生构建、运行时适配、Mach-O 检查与 CI 流程已落地，待远端 `macos-15` 工件回传，Microsoft Word 人工打开与 macOS 独立盲测等未执行项在验收记录中如实单列。

## 10. 后续路线

1. **扩展发行目标与官方签名**。在 Windows x64、Linux x86_64 和 macOS arm64 的基础上，按需增加 Linux aarch64、macOS x86_64 和 Windows arm64；并按证书条件接入 Apple Developer ID 公证与 Windows Authenticode 签名。
2. **扩大 PDF 操作范围**。按任务频率评估文字水印、图片转 PDF、表单、书签、附件和签名有效性验证。优先验证 qpdf 的库接口和可保留的文档结构。
3. **整页导图与更高保真转换**。基于已静态集成的 PDFium 评估整页渲染导图能力；持续优化复杂公式、跨栏脚注隔离与图片精确定位。
4. **云端 OCR**。独立立项时确定识别结果和可搜索 PDF 的交付方式，用户授权后才上传文件。首版以 `needs_ocr` 报告缺失页。
5. **其他发行渠道**。GitHub Releases 为首发渠道。根据文件体积和平台验证结果，再评估 Homebrew、Scoop、pip 或 npm 渠道。
