# Stage 0 版面引擎效果基线对照

2026-11-24 完成。**用户已查看编号 38–45 的八份 Word，人工总体结论是：OpenDataLoader 的效果远好于 Inspector。** 此结论作为继续移植 OpenDataLoader 规则版面算法的效果依据。本文补齐全量采集、可复现存档、结构观测、能力边界及后续回归场景。

## 1. 样本与固定版本

当前 [样本清单](../tests/pdf-baseline.json) 为 **45 份、61 页**，包括原始 30 份公开样本、后补的 7 份带参考 Markdown 的样本，以及 38–45 的 8 份 Word 痛点样本。全部 PDF、8 份参考 Markdown 和 8 份参考 DOCX 已逐一校验清单中的 SHA-256；未额外加入尚未提供的知网或其他私有 PDF。

| 项目 | 本次固定值 |
|---|---|
| Inspector | `pdf-inspector 1.26.1`，由现有 `mdspdf baseline` 调用，默认 feature 关闭 |
| Inspector EXE | 既有 M2 Windows release，SHA-256 `4676af21255be7fbf4e1cf8dc3dd31d462e96d6af535d494bd029ab055329262` |
| OpenDataLoader | 官方 `v2.5.24`，Commit `3f3e6144cebb563732a5aee4432e98563390ef8d` |
| veraPDF 算法依赖 | CLI 内实际携带 `wcag-algorithms 1.31.49`；源码标签 `v1.31.49` 指向 `70903a420135c9cb86c0cd56dfa20825c7835fbc` |
| Java 参数 | `--hybrid off --threads 1 --reading-order xycut --table-method default --image-output external`；输出 `markdown,json` |
| 工具环境 | Windows x64；Microsoft OpenJDK 11.0.16.1；Python 3.12.14；Pandoc 3.14 |
| 版本锁 | [UPSTREAM.toml](../ports/opendataloader-rs/UPSTREAM.toml)，含 CLI ZIP/JAR 的 SHA-256 |

OpenDataLoader 的标签 SHA 来自官方 Git ref；veraPDF 版本来自固定 JAR 内的 Maven 元数据，并核对其源码标签。采集使用官方发布 JAR，没有在本机重建 Java 源码。八份 Word 使用此前相同的 GFM → Pandoc 和项目内置语言模板；本次重新生成的八份 Java Markdown 与已评审版本 **8/8 逐字节一致**。

## 2. 存档与复现

完整冻结数据在 [tests/pdfium-stage0/2026-11-24](../tests/pdfium-stage0/2026-11-24/README.md)，不依赖 `target` 目录长期保留。

| 产物 | 内容 |
|---|---|
| `baselines.zip` | **1,162 个成员**：两套引擎各 45 份原始 Markdown、JSON、逐份命令和日志；Java 提取的 515 张原始图片；45 份 diff；参数控制组、下游探针、抽检页面；两套引擎各 8 份既有 Word |
| `archive-index.json` / `.sha256` | ZIP 与每个成员的 SHA-256、大小和成员数；同时校验 CSV/JSON 旁车文件 |
| `run.json` / `sample-manifest.json` | 版本、输入来源与摘要、运行环境、耗时口径、8 份旧稿一致性证据 |
| `metrics.csv` / `metrics.json` | 全部 45 份的内容、表格、标题、代码、中文空格候选与耗时观测 |
| `review.json` / `reading-order.json` | 用户总体评审、8 份补充源页抽检、4 份人工确定的阅读顺序锚点及机器核对结果 |
| `controls.json` / `downstream-probes.json` | 规则参数控制组及真实 Pandoc 合并表格链路探针 |

ZIP 大小 **35,174,226 bytes**，SHA-256：`47cb06fff5c928223e38b5d91a7f6f5004756db4fb42c6013f1f4d9bdbe19c8a`。原始输入 PDF、参考 MD/DOCX 可用固定清单重新下载；可执行文件和 JAR 由版本与摘要标识，未重复塞入效果输出包。

本机工作目录仍保留方案要求的 `target/pdf-baseline/inspector-1.26.1/`、`odl-java-ref/` 与 `stage0-comparison/`。采集工具遇到已有基线目录会拒绝覆盖。

```powershell
python xtask/fetch_baseline.py
python xtask/stage0_baseline.py --binary target/release/mdspdf.exe --jar target/tools/opendataloader-2.5.24/opendataloader-pdf-cli-2.5.24.jar --output target/pdf-baseline/stage0-rerun
python xtask/compare_markdown.py target/pdf-baseline/stage0-rerun/inspector-1.26.1 --candidate target/pdf-baseline/stage0-rerun/odl-java-ref --output target/pdf-baseline/stage0-rerun/comparison
python xtask/freeze_stage0.py --verify
```

下载固定 CLI、还原存档、核对摘要的完整步骤见存档 README。旧版 `compare_markdown.py` 的单引擎参考稿接口仍保留，并已分别完成两引擎的 **8/8** 参考 Markdown 比对。

## 3. 五个维度的实测结果

### 3.1 文字完整性

两套引擎均 **45/45 成功输出且页数匹配**。有文字参考的 16 份样本才计算参考字符覆盖；其余 29 份不编造完整率。

“参考字符覆盖”定义为：解析 Markdown 的可见文字后，按 NFC 归一化、去空白，以字符多重集合计算参考覆盖。HTML 参考表格中的文字也纳入统计。**该指标忽略顺序、段落、样式和行列归属，不能作为可用率或验收分数。** 例如 45 两边均为 100%，但 Inspector 的月份次序错误；31 两边均约 99.50%，但阅读顺序显著不同。

扫描样本 **25–29** 两者均无可编辑文字，Java 仅导出页面图像，没有调用 OCR。样本 **30** 有现存 OCR 文字层：Inspector 本次为空，Java 规则路径提取出 1,367 个可见字符；这不是本次执行了 OCR。样本 32 两边约 62.61% 的参考覆盖受全角字与字体映射 PUA 小数点影响，不能直接解释为“丢了 37% 正文”。

### 3.2 多栏顺序与段落

补充对照了 07、10、13、15、31、32、33、37 的原始第一页；33 对实际内容区域放大检查。以下锚点顺序由源页人工确定后再自动查找，证据含位置和缺失标记：

| 样本 | Inspector | OpenDataLoader Java | 判断 |
|---|---|---|---|
| 07 中文双栏 | 主顺序通过，部分小节并成长段 | 主顺序通过，小节分段更清楚 | Java 段落结构改善 |
| 10 英文课程目录 | 左栏课程完成后进入右栏 | 右栏 KIN 898/899 提前插入左栏 | 保留为 Java 规则版失败用例 |
| 31 中文跨页展开 | 右页上半段被放到全文开头 | 左页 → 右页续段 → 第二节 | Java 恢复正确主顺序 |
| 43 双栏预算报告 | 脚注插入跨栏续段 | 仍有该问题 | 两边均未通过“正文连续后再输出脚注”的要求 |

31 与参考 Markdown 的相似度从 **0.743410 → 0.963017**；同时有源页和锚点证据支持顺序改善。其他样本的相似度保留在 CSV 中，不据此自动给文档打可用分。

### 3.3 表格保真

| 样本 | Inspector | Java 默认规则 | 可确认的收益或边界 |
|---|---|---|---|
| 15 工程数据表 | 题注混入表格，表头列名合并 | 题注在表外，六列表头和八条数据行正确 | 表头和列映射改善；数字内空格仍需处理 |
| 41 纳税表 | 3 张表 | 5 张表；参考为 6 张 | 更多区域成为表格；合并格、换行与原表布局仍须回归 |
| 45 跨页月度表 | 9 张碎表，30 个月乱序 | 2 张按页拆开的表，月份顺序正确 | 两边均有 30/30 行、150/150 个一致的数据单元格；Java 修复了碎表和顺序，仍应合为单张续表 |
| 13 / 14 通讯表、持仓表 | 能生成管道表，仍须核对结构 | 默认模式未生成表格 | 无框/弱边框表是后续 Stage 4 的重点 |
| 32 合并表头 | 扁平管道表 | 默认同样扁平；HTML 控制组表达跨度 | 需保留逻辑表头与合并关系 |

另对 13、14、32、41 运行纯 Java 的 `--table-method cluster --markdown-with-html` 控制组，仍关闭 Hybrid。13/14 仍未识别为表格；32 输出 1 个 HTML 表块，41 输出 5 个 HTML 表块。该组只用于确认规则路径和输出形式边界，不替换已评审的默认组，也不将 HTML 块数误记为 Pandoc 原生表格数。

### 3.4 中文空格

统计相邻汉字之间的空格候选，保留原稿不自动删字；字体排版中的真实间隔与误插空格需人工区分。

| 样本 | Inspector 候选数 | Java 候选数 |
|---|---:|---:|
| 02 中文诗词评注 | 86 | 13 |
| 33 中文植物试验报告 | 134 | 25 |
| 41 纳税表 | 9 | 5 |
| 32 侵蚀统计表 | 25 | 58 |

Java 在部分中文正文上明显改善，32 的编码与全角排版则仍是反例。Stage 2 应按 CJK/拉丁文字分别处理间距，并将小数点、负号、单位保留作为独立断言。

### 3.5 耗时

| 口径 | Inspector | Java |
|---|---:|---:|
| 45 份成功输出 | 45 | 45 |
| 单份 CLI 墙钟耗时中位数 | 69 ms | 1,443 ms |
| 45 份串行墙钟耗时合计 | 7.122 s | 71.104 s |

每份 PDF 各启动一次 CLI，Java 包含冷启动 JVM、写 JSON/MD 和导图，Inspector 包含 worker 启动。以上为单轮开发机观测，**不等于版面算法耗时或 Rust 移植的性能门槛**。Stage 6 再测进程复用、峰值内存和双平台性能。

## 4. 下游链路的前提修正

真实 Pandoc 3.14 探针使用同一个含 `colspan`、`rowspan` 和 `<br>` 的 HTML 表格：

| 读取方式 | DOCX 表格 | `gridSpan` | `vMerge` | 表格文字 |
|---|---:|---:|---:|---|
| `--from=gfm --to=docx` | 0 | 0 | 0 | 全部丢弃 |
| `--from=html --to=docx` | 1 | 2 | 2 | 全部标记文字保留 |

因此，“复杂表输出 HTML”这一中间表示可以保留，但**当前 GFM → DOCX 不能直接透传 HTML 表格**。Stage 5 必须先增加 HTML 表到 Pandoc AST 或等价的转换桥接，再验收合并格；不能只改提取器输出。简单管道表中的 `<br>` 在现有链路也可能被忽略，需与 41 的单元格换行一起处理。43 的年份误识别为列表、44 的代码块语义与换行，分别归入 Markdown 转义及代码识别回归。

## 5. 中文及痛点合成回归清单

Stage 0 完成场景与断言提炼；合成 PDF 构造器、Rust 测试实现和算法修复按 Stage 1B–5 落地。使用虚构文字、数值和联系方式构造最小样本，避免复制真实通讯录。

| 场景 ID | 对照样本 | 合成内容与必须验证的断言 | 阶段 |
|---|---|---|---|
| ZH-01 | 02、33、42 | 连续中文换行零误插空格；中英数字间保留必要间隔 | 2 |
| ZH-02 | 07、31 | 通栏标题下中文双栏、跨页展开；左栏结束后读右栏 | 2 |
| ZH-03 | 10、43 | 左栏长段/右栏短段、脚注位于左栏底部；正文不得被右栏标题或脚注截断 | 2–3 |
| ZH-04 | 38–40 | 中文条款、第一章/一/（一）/1 多层编号与参考文献；段落和层级独立 | 3 |
| ZH-05 | 13、14 | 无框通讯表、弱横线持仓表；虚构地域/姓名/号码始终属于对应行列 | 4 |
| ZH-06 | 15 | 表格题注在边框外；双组列、小数、负号和单位逐格不变 | 2、4 |
| ZH-07 | 32、33、41 | 双层合并表头、纵向合并标签；跨度进入 AST，不能靠补空格模拟 | 4–5 |
| ZH-08 | 17、18、45 | 同列宽跨页续表、重复表头；行序不变，表头不变成数据 | 4 |
| ZH-09 | 41 | 单元格内多段和多行说明；Word 中换行与合并格均保留 | 4–5 |
| ZH-10 | 43 | 段首年份 2025/1934、跨栏续句和脚注；GFM 解析后仍为原年值 | 2、5 |
| ZH-11 | 35、44 | 中文说明夹带多行等宽代码；换行、缩进、代码块语义均保留 | 3、5 |
| ZH-12 | 32 | 全角数字、合法 ToUnicode、PUA/缺映射变体；异常标记与小数点保真 | 1B、2 |
| ZH-13 | 33、42 | 图、图注、相邻正文；图片不覆盖正文，图注关联不漂移 | 1B、3 |
| ZH-14 | 25–30 | 纯图扫描与有现存 OCR 层的对照页；需 OCR 标记准确，不能把导图算识字 | 1B |

规则模式目前不提供纯扫描文字识别、复杂公式的完整语义恢复，也不保证所有无框表和脚注版式正确。上述反例与已确认收益一同冻结：后续移植先对齐 Java，再对这些问题做明确标注的改进，避免把上游残留缺陷固化成永久正确答案。
