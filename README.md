# mdspdf

面向 Agent 的 PDF CLI，当前交付 **M0 验证原型**。实现范围、实测结果及待验收项见 [M0 验收记录](docs/M0验收.md)，总体方案见 [MVP 方案](docs/mdspdf：面向%20Agent%20的%20PDF%20通用%20CLI（Rust%20胶水层%20MVP%20方案）.md)。

## 构建

开发依赖：Rust（由 `rust-toolchain.toml` 固定）、Python 3.10+、CMake 3.24+、Ninja、C/C++ 编译器。Windows 使用 Visual Studio 2022 的 MSVC x64 和 Windows SDK；Linux 使用 GCC。首次构建需联网下载固定源码及 Cargo 依赖。

```text
python xtask/native.py
cargo build --locked --release -p mdspdf-cli
```

如果 Windows PowerShell 提示找不到 `cargo`，且 Rust 已安装到默认目录，可在当前终端执行以下命令后重试构建。已运行的终端可能尚未加载安装后的用户 PATH，重启终端应用也可刷新环境。

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --locked --release -p mdspdf-cli
```

Windows 的脚本会初始化 Visual Studio 环境，全部原生库使用 `/MT`，Rust 使用静态 CRT。Linux 发行构建须在 glibc 2.28 环境完成，不能用较新宿主构建后声称兼容；容器验证入口为 `xtask/ci-linux.sh`，镜像固定在 CI 配置中。

运行 PDF 操作无需安装 qpdf。Markdown 转 DOCX 需要系统 `PATH` 中的 Pandoc 3.10+；安装地址：[Pandoc 官方安装指南](https://pandoc.org/installing.html)。

## 原型命令

```text
mdspdf merge a.pdf b.pdf -o merged.pdf
mdspdf rotate report.pdf --degrees 90 -o rotated.pdf
mdspdf convert notes.md -o notes.docx
mdspdf convert notes.md -o notes.docx --reference-doc style.docx
mdspdf baseline report.pdf -o baseline.json
```

`rotate` 旋转全部页面，角度为 90、180 或 270。`convert` 仅支持 GFM → DOCX，图片相对 Markdown 所在目录查找。每次任务默认限时 60 秒，可用 `--timeout-seconds N` 调整。输出须为新文件，失败或超时清理临时产物。

原型还没有签名 PDF 保护，合并和旋转可能使已有签名失效，现阶段只用于验证文件。完整路由、统一 JSON 报告、选页、密码和取消处理按后续里程碑实施。

## 验证与基线

```text
cargo test --locked --workspace --features mdspdf-cli/test-hooks
python xtask/acceptance.py --binary target/release/mdspdf.exe
python xtask/check_binary.py target/release/mdspdf.exe
```

Linux 将示例二进制路径改为 `target/release/mdspdf`，容器脚本的路径为 `target/linux/release/mdspdf`。Windows 的依赖检查需在能找到 `dumpbin` 的开发者命令行运行。

故障注入仅在 `test-hooks` 特性下编译。45 份公开 PDF 的来源、采集命令，以及 8 组 Markdown 和 8 组 Word 的参考文件见[测试 README](tests/README.md)。

项目采用 GPL-3.0-or-later，见 [LICENSE](LICENSE)。这是 M0 原型，完整第三方发行材料及净环境发行验收在 M3 完成。
