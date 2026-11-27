# PDFium Stage 1A 静态联编验收

> 历史存档：本文记录 2026-11-24 Stage 1A 静态联编探针的阶段性验收。后续 Stage 1B–6 已全部完成并彻底移除 `engine-inspector`，最终双平台验收与三方基线对比见 [PDFium 移植验收](PDFium移植验收.md)。

验证日期：2026-11-24。范围是移植方案的 Stage 1A：固定归档、静态链接、双引擎共存、运行时依赖和体积。文字原语、版面算法和 CLI 引擎替换仍在后续阶段。

## 实施内容

- 新增独立 workspace 成员 `ports/opendataloader-rs`。默认启用 `pdfium`；关闭默认 feature 时不查找原生库，也不链接任何 PDFium 符号。该 crate 对 `mdspdf-core` 零依赖。
- PDFium 固定为 **149.0.7809.0**，使用 [kognitos/pdfium-static 的固定发布](https://github.com/kognitos/pdfium-static/releases/tag/chromium/7809)。Windows / Linux 的 URL、SHA-256、构建提交及参数都写入 `engines.lock`。本阶段复用上游完整静态归档，没有在本机重新编译 PDFium 源码。
- `xtask/native.py` 默认安装 PDFium，并校验摘要、平台、版本、静态归档格式、禁用 V8/XFA 的参数及 Windows `/MT` 指令。许可证与 Linux 符号修改记录一并保留。已有其他原生库时可使用 `--only-pdfium`。
- 新增 `native_spike` 示例与 `xtask/pdfium_acceptance.py`。同一源码分别构建 qpdf 基线和 qpdf + PDFium；验证 qpdf 内存输出交给 PDFium、文字/填充色提取、页面渲染，以及 qpdf 在 PDFium 运行后的 JPEG 解码和错误路径。
- `check_binary.py` 禁止 PDFium、qpdf、JPEG、zlib、C++/GCC 的动态运行库，Linux 的最高 glibc 门禁改为 **2.35**。CI 切到固定摘要的 Ubuntu 22.04 镜像，并执行联编验收、保存 JSON。

## 发现的问题与处理

| 问题 | 复现证据 | 实施处理 |
| --- | --- | --- |
| `pdfium-render` 静态绑定引用当前归档没有的导出 | 0.9.6 + `static,pdfium_7763` 链接报缺失 `FPDFPage_TransformAnnots`；归档头文件中有声明，归档没有该定义 | 按原方案备选路径，改用少量直接 C FFI；未引入 `pdfium-render` 依赖 |
| PDFium 与 qpdf 的 JPEG 数据符号冲突 | 双平台联编均报 `jpeg_natural_order` 重复定义；另核对到共享的 `jpeg_nbits_table` | 在本项目 libjpeg 源码构建侧给这两个内部表加 `mdspdf_qpdf_` 前缀，定义和内部引用保持一致；不使用忽略重复定义的链接选项 |
| Linux 两套 C++ 运行库的 ABI 符号冲突 | `std::exception`、`std::logic_error`、`__cxxabiv1` 等重复定义 | 用固定 Rust 工具链的 `llvm-nm` 枚举 PDFium 附带 libc++/libc++abi 的全局定义，再用 `rust-objcopy` 同步修改三个 ELF 归档的定义与引用，统一加 `mdspdf_pdfium_` 前缀；qpdf 保持静态 libstdc++ |
| Ubuntu 22.04 的 GNU ld 无法读取上游 CREL | C 探针出现 `unknown type [0x40000014] section .crel.text` | 使用固定 Rust 1.96.1 自带的 LLD；Rust 默认已选它，无需安装系统新版 glibc 或更改现有 rustflags |
| 本机旧 MSVC 静态 STL 不满足归档要求 | 14.37 的运行库缺少 `__std_min_element_f`、`__std_mismatch_1` 等符号 | 用隔离下载的微软 14.44 静态 CRT/STL 验证通过；workspace 的 PDFium 构建要求 MSVC 14.44+，不通过补造 STL 符号解决 |

Windows 的 COFF 归档保持原样。预研中对整个 COFF/NASM 归档做 `objcopy` 改写会损坏索引、丢失 SIMD 定义，因此最终 JPEG 修复放在本项目可控的源码构建侧。Linux 的符号隔离仅处理 ELF，并保存完整映射。单独使用 PDFium crate 时还显式静态链接 `libgcc_eh.a`，独立依赖审计确保没有由 qpdf 的链接配置掩盖 `libgcc_s`。

## 验收结果

Windows / Ubuntu 22.04 的最小联编、独立 PDFium 运行时审计及 workspace 检查均已通过。

| 项目 | Windows x64 | Linux x86_64 |
| --- | --- | --- |
| qpdf + PDFium 同进程运行 | 通过 | 通过 |
| 文字、填充色、页面渲染、重复加载 | 通过 | 通过 |
| 带透明蒙版 JPEG 的真实解码、Flate 内容流 | 通过；JPEG 原始像素与基线一致 | 通过；JPEG 原始像素与基线一致 |
| 动态依赖检查 | 通过；仅系统 DLL | 通过；libm、libc、加载器；最高 glibc 2.35 |
| PDFium 独立 crate 运行时审计 | 通过 | 通过；无 libgcc_s |
| qpdf 基线探针 | 2,030,080 bytes | 5,663,648 bytes |
| qpdf + PDFium 探针 | 6,519,296 bytes | 10,592,376 bytes |
| 增量 | **4,489,216 bytes（4.28 MiB）** | **4,928,728 bytes（4.70 MiB）** |

该体积差来自同一最小探针的 release 构建，使用项目原有 thin LTO 和链接裁剪；不代表未来完整 CLI 引擎切换后的最终增量。Windows 实测使用本机 `link.exe` 14.37，并显式优先链接隔离的 14.44 静态 CRT/STL；没有修改全局 Visual Studio 安装。

双平台的 `cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks,mdspdf-cli/pdfium-spike -- -D warnings` 与相同 feature 的 workspace 测试均通过（各 40 项测试）。另有两项 Python 负向测试，覆盖动态/调试 CRT、路径穿越、链接/设备文件、动态库混入。

## 复验

正常开发环境先安装 README 指定工具链。原生库安装和 JPEG 内部符号前缀属于同一套构建，升级后须完整执行一次：

```text
python xtask/native.py --with-qpdf-cli
python -m unittest discover -s xtask -p test_native_checks.py
cargo test --locked -p opendataloader-rs --no-default-features
cargo test --locked --workspace --features mdspdf-cli/test-hooks,mdspdf-cli/pdfium-spike
python xtask/pdfium_acceptance.py --output target/pdfium-stage1a/local
```

Linux 应在 Ubuntu 22.04 / glibc 2.35 环境中构建。`CARGO_TARGET_DIR` 指向另一个构建目录时，验收脚本自动使用该目录中的二进制。

本次在 Windows 与 WSL Ubuntu 22.04 上实际执行；CI 工作流已更新，未触发远程 GitHub Actions。Ubuntu 容器安装列表补充 `python-is-python3`，满足已有终端信号测试对 `python` 命令的要求。

机器结果位于 `tests/pdfium-stage1a/2026-11-24/`；完整日志、探针二进制与自动生成的 JPEG PDF 放在 Git 忽略的 `target/pdfium-spike/` 和 `target/pdfium-stage1a/`。

## 边界

本阶段通过“内存加载 + 文字/颜色 + 小尺寸渲染 + JPEG/Flate 共存”验证静态链接可用，尚未验证全部 PDFium API 和真实文档的版面提取质量。保持现有 `engine-inspector`，后续按 Stage 1B–5 实现与切换。当前无需启用动态库降级预案。
