# Rust与Java版面测试工具

这些工具用于复跑已收集的公开PDF，保留逐份AST、文字、表格、日志和耗时；默认使用新增50份材料，也支持 `--manifest` 指定其他同格式清单。

## 准备

- Python 3.11+；Windows可使用 `py -3.14` 替代以下 `python`。
- Rust工具链及项目PDFium静态依赖，构建方式见项目README。
- Java 11+和固定OpenDataLoader 2.5.24 JAR。获取方式及摘要见 `tests/pdfium-stage0/2026-11-24/README.md`。采集前会按 `UPSTREAM.toml` 校验JAR摘要。
- 清单含参考Markdown时需要Pandoc；可用 `--pandoc` 指定命令路径。

在仓库根目录执行：

```text
python xtask/fetch_baseline.py --manifest tests/pdf-expansion-50.json --output target/pdf-expansion-50/inputs
cargo build --release --locked --manifest-path xtask/layout_probe/Cargo.toml --target-dir target/layout-probe-build
python xtask/expansion_baseline.py --output target/pdf-expansion-50/new-run
python xtask/analyze_expansion_baseline.py target/pdf-expansion-50/new-run --report-dir target/pdf-expansion-50/new-report
```

每次选择新的运行目录和报告目录；工具拒绝覆盖已有目录。源码修改后须重新构建探针。采集脚本还支持 `--inputs`、`--probe`、`--jar`、`--java`、`--timeout-seconds`，详见 `--help`。自定义材料目录时，汇总命令也须传入同一个 `--inputs`。

## 各工具的职责

- `layout-probe`：以单线程运行当前Rust版面分析，保存原语、节点、表格拓扑、文字及单次抽取/布局耗时；再以自动并行运行布局，检查结果一致性。探针复用了此前Stage 4评审的AST导出方式，不修改引擎。
- `xtask/expansion_baseline.py`：校验PDF及参考文件摘要，逐份运行Rust探针和Java。Java固定关闭Hybrid/OCR，使用单线程、XYCut和默认表格方法。输出 `results.json`、`results.csv`、逐份文字diff，以及原始JSON/Markdown/图片、命令和日志。`run.json` 记录Git版本、二进制摘要、配置和运行环境；`source-sha256.json` 仅记录相关源码摘要，不打包已有源码或回归测试。
- `xtask/analyze_expansion_baseline.py`：按本轮清单和结果动态生成指标报告，核验参考文件摘要；统计字符覆盖、序列相似度、表格数量、参考单元格文字匹配和跨页编号行对照。不会写入旧轮次的人工结论。

进程失败、页数不匹配、并行结果不一致、表格拓扑异常或运行期间源码发生变化时，采集命令返回非零。失败日志及已完成样本记录仍留在运行目录。报告中的“完成”指已执行，失败数单独列出。

## 指标边界

Java是对照引擎，不是人工真值。字符多重集合覆盖忽略顺序；字符序列相似度不等于阅读顺序正确率。表格数量不代表单元格正确；单元格文字匹配忽略行列位置与样式。跨页比较只覆盖首列为纯数字序号的数据行。

Rust墙钟包含并行一致性复跑及诊断序列化，Java墙钟包含JVM启动和图片导出，不能直接作为纯算法性能比。本工具不执行Word导出或视觉验收。

运行结果、报告和历史归档属于独立产物，默认留在 `target/`，不随测试工具提交。
