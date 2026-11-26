# 新增50份测试材料

2026-11-26 完成材料收集。编号为46–95，沿用原45份基线的六个来源及固定版本。新增50份PDF共81页，与旧集的SHA-256和上游文件路径均无重复；旧清单不变。

## 数量要求

| 主类别 | 编号 | 份数 | 典型内容 |
| --- | --- | ---: | --- |
| 表格 | 46–65 | 20 | 医学统计、模型指标、航空维修清单、报告表单、经济统计、发票、产品对比、中文书籍表格、跨页持仓及税务报表 |
| 正文 | 66–75 | 10 | 学位论文、教育通知、合同、简历、韩文公函、中英讲义、作文材料、软件README |
| 多栏 | 76–83 | 8 | 英文论文、演讲记录、三栏税务说明、参考文献、问答数据集论文 |
| 图文 | 84–89 | 6 | 报纸版面、科研曲线、关系图、研报、图文教材、物理公式与插图 |
| 扫描和图像页 | 90–95 | 6 | 英文手写信、旧报纸、微积分旧书、中文手写笔记、扫描教材 |

主类别互斥，另用 `intended_output: "docx"` 标记Word转换用途。46–55、66–70、76–78、82、84–85共21份具备同名参考DOCX，其中46–55及84共11份参考Word包含原生 `w:tbl` 表格。主类别为图文的84不重复计入20份表格配额。74、75、83另有上游参考Markdown。

## 来源

| 来源 | 新增份数 | 选取依据 |
| --- | ---: | --- |
| [DocX-Bench](https://zenodo.org/records/22828089) | 17 | 同编号PDF/DOCX成对，校验ZIP条目与文件哈希 |
| [office2pdf](https://github.com/developer0hye/office2pdf/tree/e02eee43b7b96c2666c0d2233c8d77b74d77b144/tests/golden_mocks/business) | 4 | 上游合成业务样本及其源DOCX：发票、产品对比、简历、韩文公函 |
| [OmniDocBench](https://huggingface.co/datasets/opendatalab/OmniDocBench/tree/f5f559bddf50e36f7f9899d842d0006f13ce8afc) | 15 | 原始单页PDF切片，与 `OmniDocBench.json` 的同名图片标注对应 |
| [ExtractBench](https://huggingface.co/datasets/llamaindex/ExtractBench/tree/f9b910906cd7e73cc9eb5379a8d5d935c67b92c4) | 5 | `short.jsonl` 中均带 `source:real` 和 `structure:S3`，包含2–8页跨页表格 |
| [READoc](https://github.com/icip-cas/READoc/tree/afa047715184ac319046ce0230a6109cd270e6fc/data) | 3 | 两份README和一篇双栏论文，保留配对参考Markdown |
| [olmOCR-bench](https://huggingface.co/datasets/allenai/olmOCR-bench/tree/54a96a6fb6a2bd3b297e59869491db4d3625b711) | 6 | 英文多栏、手写扫描、旧报纸和数学扫描，对应各子集JSONL测试项 |

上游路径、固定版本、下载地址、SHA-256、语言、页数及逐份复核重点见 [机器清单](../pdf-expansion-50.json)。单页切片按独立PDF计数，与旧集口径一致；同一上游原书的不同页面可能分别入选。数据使用条件沿用各上游说明。

## 本地材料

材料目录为仓库根目录下的 `target/pdf-expansion-50/`：

- `inputs/`：50份PDF、21份参考DOCX、3份参考Markdown，同编号配对。
- `材料清单.csv`：可用Excel打开的中文索引，包含类型、Word用途、表格数量、文件绝对路径和来源地址。
- `annotations/`：OmniDocBench、ExtractBench、olmOCR-bench中选中记录的原始标注摘录，机器清单记录摘录哈希。
- `preview/sheet-1.jpg` 至 `sheet-5.jpg`：50份PDF的首页缩略图。

原始材料沿用仓库约定放在Git忽略的 `target/`。本轮复用此前候选池中未入选的同来源文件并校验哈希，缺失材料从固定版本下载。清单和校验记录进入 `tests/`，不把本地缓存当作唯一下载入口。

## 重新下载与校验

在仓库根目录执行，使用Python 3.10+标准库：

```text
python xtask/fetch_baseline.py --manifest tests/pdf-expansion-50.json --output target/pdf-expansion-50/inputs
```

可将 `--output` 换成新的空目录。已有文件按SHA-256校验并复用，DocX-Bench仍只下载对应ZIP条目的字节范围。不传 `--manifest` 时保持原45份基线行为。

## 本轮验证边界

[校验记录](validation.json)记录全部74份PDF及参考文件的字节数和SHA-256。50份PDF的81页均成功打开并渲染；21份DOCX均通过ZIP完整性与正文XML解析检查；11份通过原生表格节点确认含表格。6份扫描/图像PDF均无可提取文字层。已查看50份首页缩略图并修正分类。

这些检查证明输入材料已就绪。参考DOCX来自上游，尚未运行mdspdf的PDF→Word转换，也未对转换质量评分；原始PDF的页眉、脚注与数据集标注可能有差异，后续以PDF逐页复核为准。
