"""汇总新增材料的 Rust / Java 观测，不把 Java 输出当成人工真值。"""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import statistics

from fetch_baseline import ROOT
from layout_metrics import compact, docx_reference
from expansion_baseline import java_text, walk
from stage0_baseline import sha256, write_json


def mean(rows, key):
    values = [r[key] for r in rows if r.get(key) is not None]
    return statistics.mean(values) if values else None


def pct(value):
    return f"{value * 100:.2f}%" if value is not None else "—"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("run", type=Path)
    p.add_argument("--inputs", type=Path, default=ROOT / "target/pdf-expansion-50/inputs")
    p.add_argument("--report-dir", type=Path, required=True)
    args = p.parse_args()
    folder = args.run.resolve()
    report = args.report_dir.resolve()
    if report.exists():
        raise ValueError("报告目录已存在，请指定新目录，避免覆盖历史报告")
    run = json.loads((folder / "run.json").read_text(encoding="utf-8"))
    rows = json.loads((folder / "results.json").read_text(encoding="utf-8"))
    samples = json.loads((folder / "sample-manifest.json").read_text(encoding="utf-8"))["samples"]
    if len(rows) != len(samples) or "results" not in run:
        raise ValueError("采集尚未完成")
    sample_ids = [s["id"] for s in samples]
    row_map = {r["id"]: r for r in rows}
    if len(row_map) != len(rows) or set(row_map) != set(sample_ids):
        raise ValueError("结果编号与材料清单不一致")
    rows = [row_map[sid] for sid in sample_ids]
    for sample in samples:
        for kind, suffix in [("docx", ".docx"), ("markdown", ".md")]:
            if kind in sample and sha256(args.inputs / (sample["id"] + suffix)) != sample[kind]["sha256"]:
                raise ValueError("参考文件摘要不符：" + sample["id"] + suffix)
    cell_results = []
    continuation_results = []
    for r in rows:
        if r["rust_exit_code"] or r["java_exit_code"] or r["category"] != "表格" or r["pages"] < 2 or not r.get("java_tables"):
            continue
        sid = r["id"]
        rust = json.loads((folder / "rust" / sid / "result.json").read_text(encoding="utf-8"))
        java = json.loads((folder / "java" / (sid + ".json")).read_text(encoding="utf-8"))
        actual, expected = [], []
        for page in rust["pages"]:
            for table in walk(page["nodes"]):
                if table.get("kind") != "table":
                    continue
                for row in table["rows"]:
                    cells = sorted((c for c in table["cells"] if c["row"] == row["row_index"]), key=lambda c: c["col"])
                    values = [compact(c["text"]) for c in cells]
                    if values and re.fullmatch(r"\d+", values[0]):
                        actual.append(values)
        for table in walk(java["kids"]):
            if table.get("type") == "table":
                for row in table["rows"]:
                    values = [compact(java_text(c)) for c in row["cells"]]
                    if values and re.fullmatch(r"\d+", values[0]):
                        expected.append(values)
        if expected:
            continuation_results.append(dict(id=sid, rust_numbered_rows=len(actual), java_numbered_rows=len(expected),
                                             all_numbered_cell_text_and_order_equal=actual == expected))
    for s, r in zip(samples, rows):
        if not s.get("reference_docx_tables") or r["rust_exit_code"] or r["java_exit_code"]:
            continue
        _, tables = docx_reference(args.inputs / (s["id"] + ".docx"))
        expected = Counter(c for t in tables for row in t for c in row if c)
        rust = json.loads((folder / "rust" / s["id"] / "result.json").read_text(encoding="utf-8"))
        java = json.loads((folder / "java" / (s["id"] + ".json")).read_text(encoding="utf-8"))
        rtables = [n for page in rust["pages"] for n in walk(page["nodes"]) if n.get("kind") == "table" and "cells" in n]
        jtables = [n for n in walk(java["kids"]) if n.get("type") == "table"]
        rcells = Counter(compact(c["text"]) for t in rtables for c in t["cells"] if compact(c["text"]))
        jcells = Counter(compact(java_text(c)) for t in jtables for row in t["rows"] for c in row["cells"] if compact(java_text(c)))
        total = sum(expected.values())
        cell_results.append(dict(id=s["id"], reference_nonempty_cells=total,
                                 rust_exact_cell_text_recall=sum((expected & rcells).values()) / total if total else None,
                                 java_exact_cell_text_recall=sum((expected & jcells).values()) / total if total else None))
    completed = [r for r in rows if not r["rust_exit_code"] and not r["java_exit_code"]]
    table_rows = [r for r in completed if r["category"] == "表格"]
    text_rows = [r for r in rows if r.get("java_chars", 0)]
    refs = [r for r in rows if r.get("reference_kind") == "docx"]
    summary = dict(samples=len(rows), pages=sum(r["pages"] for r in rows),
                   results=run["results"], all_page_counts_match=run["all_page_counts_match"],
                   all_deterministic=run["all_deterministic"], source_unchanged=run["source_unchanged_during_run"],
                   rust_invalid_table_topology=[r["id"] for r in rows if r.get("rust_table_topology_valid") is False],
                   table_category_samples=len(table_rows),
                   rust_table_category_detected=sum(r.get("rust_tables", 0) > 0 for r in table_rows),
                   java_table_category_detected=sum(r.get("java_tables", 0) > 0 for r in table_rows),
                   table_category_count_equal=sum(r.get("rust_tables") == r.get("java_tables") for r in table_rows),
                   mean_java_character_coverage=mean(text_rows, "java_character_coverage"),
                   mean_java_order_similarity=mean(text_rows, "order_similarity"),
                   docx_reference_samples=len(refs), rust_docx_character_coverage=mean(refs, "rust_reference_character_coverage"),
                   java_docx_character_coverage=mean(refs, "java_reference_character_coverage"),
                   scan_samples=[r["id"] for r in rows if r["category"] == "扫描和图像页"],
                   scan_nonempty_output=[r["id"] for r in rows if r["category"] == "扫描和图像页" and (r.get("rust_chars") or r.get("java_chars"))],
                   rust_extraction_total_ms=sum(r.get("rust_extract_ms", 0) for r in rows),
                   rust_layout_total_ms=sum(r.get("rust_layout_ms", 0) for r in rows),
                   rust_layout_median_ms=statistics.median(r["rust_layout_ms"] for r in completed) if completed else None,
                   table_reference_cell_observations=cell_results,
                   continuation_numbered_row_observations=continuation_results)
    report.mkdir(parents=True)
    write_json(report / "summary.json", summary)
    for name in ["results.csv", "results.json", "run.json", "source-sha256.json"]:
        (report / name).write_bytes((folder / name).read_bytes())
    table_total = sum(r["category"] == "表格" for r in rows)
    scans = [r for r in rows if r["category"] == "扫描和图像页"]
    lines = [
        "# Rust与Java材料对照", "",
        f"运行时间：{run['date']}；源码提交：`{run['git_head']}`。",
        f"材料共{len(rows)}份、{summary['pages']}页；Java固定版本2.5.24，关闭Hybrid和OCR。", "",
        "## 执行结果", "",
        "| 项目 | Rust | Java |", "| --- | ---: | ---: |",
        f"| 完成 / 失败 | {run['results']['rust']['completed']} / {len(run['results']['rust']['failed'])} | {run['results']['java']['completed']} / {len(run['results']['java']['failed'])} |",
        f"| {table_total}份表格类中检出表格 | {summary['rust_table_category_detected']} | {summary['java_table_category_detected']} |",
        f"| {len(refs)}份参考DOCX的平均字符覆盖 | {pct(summary['rust_docx_character_coverage'])} | {pct(summary['java_docx_character_coverage'])} |", "",
        f"页数全部一致：{summary['all_page_counts_match']}；单线程与自动并行布局一致：{summary['all_deterministic']}。",
        f"表格拓扑异常：{summary['rust_invalid_table_topology']}；采集期间源码保持不变：{summary['source_unchanged']}。",
        f"成功执行的表格类中，{summary['table_category_count_equal']}/{len(table_rows)}份的两端表格数相同。",
        "表格数差异可能来自跨页合并；数量相同也不表示单元格还原正确。", "",
        f"{len(text_rows)}份Java有文字输出的样本，Rust覆盖Java字符的均值为{pct(summary['mean_java_character_coverage'])}，去空白字符序列相似度均值为{pct(summary['mean_java_order_similarity'])}。",
        f"扫描类共{len(scans)}份，其中非空文字输出样本：{summary['scan_nonempty_output']}。", "",
        "## 分类别观测", "",
        "| 类别 | 份数 | Rust表格数 | Java表格数 | Rust覆盖Java字符均值 | 序列相似度均值 |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for category in dict.fromkeys(r["category"] for r in rows):
        group = [r for r in rows if r["category"] == category]
        lines.append(f"| {category} | {len(group)} | {sum(r.get('rust_tables', 0) for r in group)} | {sum(r.get('java_tables', 0) for r in group)} | {pct(mean(group, 'java_character_coverage'))} | {pct(mean(group, 'order_similarity'))} |")
    lines += ["", "## 优先复核差异", "",
              "仅列本轮观测，不预设哪个引擎更正确。", "",
              "| 编号 | 类别 | Rust字符 | Java字符 | 字符覆盖 | 序列相似度 | Rust / Java表格数 |",
              "| --- | --- | ---: | ---: | ---: | ---: | ---: |"]
    for r in sorted(text_rows, key=lambda r: r["order_similarity"])[:10]:
        lines.append(f"| {r['id']} | {r['category']} | {r['rust_chars']} | {r['java_chars']} | {pct(r['java_character_coverage'])} | {pct(r['order_similarity'])} | {r['rust_tables']} / {r['java_tables']} |")
    lines += ["", "## 参考Word中的表格", "",
              f"共{len(cell_results)}份。非空单元格文字去空白后按多重集合完全匹配，不评价行列位置、样式和阅读顺序。", "",
              "| 编号 | 参考非空单元格 | Rust召回 | Java召回 |", "| --- | ---: | ---: | ---: |"]
    for r in cell_results:
        lines.append(f"| {r['id']} | {r['reference_nonempty_cells']} | {pct(r['rust_exact_cell_text_recall'])} | {pct(r['java_exact_cell_text_recall'])} |")
    lines += ["", "## 跨页合并核对", "",
              "仅比较首列为纯数字序号的数据行：按页顺序提取单元格文字、去空白后比较。不覆盖表头、注释和无序号续行。", "",
              "| 编号 | Rust数据行 | Java数据行 | 全部文字及顺序相同 |", "| --- | ---: | ---: | --- |"]
    for r in continuation_results:
        lines.append(f"| {r['id']} | {r['rust_numbered_rows']} | {r['java_numbered_rows']} | {'是' if r['all_numbered_cell_text_and_order_equal'] else '否'} |")
    lines += ["", "## 耗时与原始证据", "",
              f"Rust进程墙钟总计{run['results']['rust']['total_wall_ms']/1000:.3f}秒；Java总计{run['results']['java']['total_wall_ms']/1000:.3f}秒。",
              f"Rust单次抽取累计{summary['rust_extraction_total_ms']:.2f}毫秒，单次布局累计{summary['rust_layout_total_ms']:.2f}毫秒。", "",
              run["timing_note"], "",
              f"原始结果目录：`{folder.as_posix()}`。源码版本与摘要见 `run.json`、`source-sha256.json`；原始AST、Markdown、图片及日志仍在运行目录中。",
              "Java不是人工真值；字符多重集合覆盖不评价阅读顺序，字符序列相似度也不是人工阅读顺序评分。本报告不包含Word导出或视觉验收。"]
    (report / "README.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in summary.items() if k != "table_reference_cell_observations"}, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
