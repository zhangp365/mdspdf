# mdspdf 模糊测试（cargo-fuzz）

本目录为独立的 `cargo-fuzz` workspace（不污染主仓库 `Cargo.lock` 与发行依赖清单），覆盖 `mdspdf` 的全部三层自研解析与桥接代码。

## Fuzz 目标清单

| 目标 | 覆盖范围 | 风险重点 |
| --- | --- | --- |
| `qpdf_inspect` | `crates/engine-qpdf` C++ 桥接（`inspect`、严格签名树遍历、`page_count`、`decrypt_to_memory`） | C++ 异常跨越 FFI、畸形对象引用循环、越界与内存安全 |
| `qpdf_extract_images` | `crates/engine-qpdf/native/images.hh` 图像流解码与写出 | 畸形色空间/滤镜、超大尺寸整数溢出、缓冲区越界 |
| `pdfium_extract` | `ports/opendataloader-rs` PDFium `unsafe` FFI 封装 + 版面分析 + Markdown 渲染 | 悬垂句柄、畸形字形/注释/链接、跨页分析异常 |
| `pdfium_render` | `crates/engine-pdfium/src/render.rs` 光栅化渲染与 PNG 编码 | Bitmap stride 计算、超大画布尺寸、像素格式转换 |
| `layout_markdown` | `ports/opendataloader-rs` 纯 Rust 版面分析、表格检测与 Markdown 渲染 | NaN/Inf 极端坐标、panic、整数溢出与算法复杂度 DoS |

## 运行前准备（推荐 Linux x86_64）

```bash
rustup toolchain install nightly --profile minimal
cargo +nightly install cargo-fuzz --locked
python3 xtask/native.py
```

## 本地执行

仅从现有测试集提取去重 PDF 种子到 `fuzz/corpus/`：

```bash
python3 xtask/fuzz.py --seed-only
```

运行单个目标（例如纯 Rust 结构化 fuzz，无需原生库也能极速执行）：

```bash
python3 xtask/fuzz.py --target layout_markdown --seconds 120
```

依次运行全部 5 个目标：

```bash
python3 xtask/fuzz.py --all --seconds 120
```

## 复现崩溃样本

```bash
cargo +nightly fuzz run --fuzz-dir fuzz <target_name> fuzz/artifacts/<target_name>/crash-<hash>
```

## CI 集成

仓库已在 `.github/workflows/fuzz.yml` 配置了每周自动定时模糊测试及手动 `workflow_dispatch` 入口，发生崩溃时会自动上传 `fuzz/artifacts/` 以便复现定位。
