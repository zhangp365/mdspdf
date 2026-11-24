# Stage 0 冻结基线

2026-11-24：45 份 PDF / 61 页；Inspector 1.26.1 与 OpenDataLoader 2.5.24 纯 Java 规则模式，Hybrid 关闭。用户已看过两套引擎的 38–45 八份 Word，人工总体结论为 **OpenDataLoader 的效果远好于 Inspector**。

详细方法、能力边界、下游前提及中文回归场景见 [预研对照报告](../../../docs/pdfium-layout-预研对照.md)。版本与源码 Commit 见 [UPSTREAM.toml](../../../ports/opendataloader-rs/UPSTREAM.toml)。

## 存档内容

- `baselines.zip`：完整原始输出、515 张 Java 导出图、命令/日志、diff、控制组与探针、源页抽检图、两套引擎各 8 份 Word，共 1,162 个成员。Markdown 图片引用随目录一起保留。
- `archive-index.json`：ZIP 与每个成员的字节数、SHA-256；还包含机器可读旁车文件摘要。
- `sample-manifest.json`：冻结的 45 份输入来源及 PDF/参考 MD/参考 DOCX 摘要。
- `run.json`：实际运行环境、原生 EXE/JAR 摘要、纯本地参数、逐份墙钟计时口径及旧版八份 MD 字节一致性。
- `metrics.csv` / `metrics.json`：45 份结构观测。无文字真值的样本完整率为空；字符覆盖不代表段落、顺序或表格正确。
- `review.json` / `reading-order.json`：人工观察与四份阅读顺序锚点；通过/失败均保留。
- `controls.json` / `downstream-probes.json`：规则参数控制、GFM/HTML → DOCX 合并表探针。

归档的 Inspector Word 来自 M2 的页面提取转换路径；Inspector `baseline` 则调用整文档 API。两者 API 对页眉处理存在差别，不能假设 Word 直接由此处 baseline Markdown 生成。Java 八份 Markdown 与既有 Word 试转输入逐字节一致。Word 模板和 Pandoc 版本沿用前次试转。

## 校验和还原

从仓库根目录运行，Python 3.11+：

```powershell
python xtask/freeze_stage0.py --verify
Expand-Archive -LiteralPath tests/pdfium-stage0/2026-11-24/baselines.zip -DestinationPath target/stage0-restored
```

`--verify` 不启动 Java、不下载文件、不依赖 `target` 下的产物。它核验 ZIP 成员集合、逐文件摘要、旁车摘要及 90 份 MD / 16 份 Word 数量。冻结后的数据不覆盖；新版本结果使用新目录。

本目录通过根目录 `.gitattributes` 的 `-text` 规则按原字节入库，避免 Windows/Linux 的换行转换使 CSV/JSON 摘要失效。

原始 PDF 和参考稿未重复存入 ZIP，可运行 `python xtask/fetch_baseline.py` 从固定来源下载并逐份验 SHA。CLI 归档通过以下固定地址获取；采集脚本还会严格核验解压后 JAR 摘要：

```powershell
$stage0ToolDir = 'target/tools/opendataloader-2.5.24'
New-Item -ItemType Directory -Path $stage0ToolDir -Force
Invoke-WebRequest 'https://github.com/opendataloader-project/opendataloader-pdf/releases/download/v2.5.24/opendataloader-pdf-cli-2.5.24.zip' -OutFile "$stage0ToolDir/cli.zip"
Get-FileHash "$stage0ToolDir/cli.zip" -Algorithm SHA256
Expand-Archive -LiteralPath "$stage0ToolDir/cli.zip" -DestinationPath $stage0ToolDir
```

CLI ZIP 应为 `00fdecbd113af7d4e991ec06e6131df180bdfdc3ccf9e585c45fbdca67ca67c3`；JAR 应为 `48563faacf29518a5042dd7de981ba0758273c24556f374144d5cf89b3ce76f3`。效果输出 ZIP 的摘要见 `baselines.zip.sha256`。

复跑两引擎使用报告中的 `xtask/stage0_baseline.py` 命令，要求 Java 11+、Pandoc 与保持 Inspector 的既有 release。未来引擎切换后直接还原本存档作为旧引擎对照，无需依赖旧 CLI 仍可编译。开发机冷启动计时、单平台采集与源页抽检的范围已经注明；Stage 6 的双平台性能与完整发行验收继续单独执行。
