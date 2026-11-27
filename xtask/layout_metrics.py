"""Stage 0 的内容/结构观测；字符覆盖与相似度均不等于人工质量评分。"""
from collections import Counter
import csv
from difflib import SequenceMatcher, unified_diff
import hashlib
from html.parser import HTMLParser
import json
import re
import subprocess
import unicodedata
import xml.etree.ElementTree as ET
import zipfile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
CJK = r"\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff"


class HtmlText(HTMLParser):
    def __init__(self):
        super().__init__()
        self.parts = []

    def handle_data(self, data):
        self.parts.append(data)


def compact(text):
    return "".join(unicodedata.normalize("NFC", text).split())


def visible(node):
    if isinstance(node, list):
        return "".join(visible(item) for item in node)
    if not isinstance(node, dict):
        return ""
    tag, content = node.get("t"), node.get("c")
    if tag == "Str":
        return content
    if tag in ("Space", "SoftBreak"):
        return " "
    if tag == "LineBreak":
        return "\n"
    if tag in ("Para", "Plain", "Header"):
        return visible(content) + "\n"
    if tag in ("Code", "CodeBlock", "Math"):
        return content[-1]
    if tag in ("RawInline", "RawBlock"):
        if content[0] != "html":
            return ""
        parser = HtmlText()
        parser.feed(content[1])
        return " ".join(parser.parts)
    if tag == "OrderedList":
        start, items = content[0][0], content[1]
        return "\n".join(f"{start + index}. {visible(item)}" for index, item in enumerate(items))
    return visible(content) if tag else visible(list(node.values()))


def nodes(node, tag):
    if isinstance(node, dict):
        if node.get("t") == tag:
            yield node
        for value in node.values():
            yield from nodes(value, tag)
    elif isinstance(node, list):
        for item in node:
            yield from nodes(item, tag)


def table_rows_from_ast(table):
    head, bodies, foot = table["c"][3:6]
    return head[1] + [row for body in bodies for row in body[2] + body[3]] + foot[1]


def table_data(ast):
    tables = []
    for table in nodes(ast, "Table"):
        rows = table_rows_from_ast(table)
        tables.append([[compact(visible(cell[4])) for cell in row[1]] for row in rows])
    return tables


def table_span_count(ast):
    spans = 0
    for table in nodes(ast, "Table"):
        for row in table_rows_from_ast(table):
            for cell in row[1]:
                if cell[2] > 1 or cell[3] > 1:
                    spans += 1
    return spans


def parse_html_tables(ast, pandoc):
    blocks = [
        node["c"][1]
        for node in nodes(ast, "RawBlock")
        if node["c"][0] == "html" and "<table" in node["c"][1].lower()
    ]
    if not blocks:
        return [], 0
    payload = "\n".join(blocks).encode("utf-8")
    html_ast = json.loads(
        subprocess.check_output([pandoc, "--from=html", "--to=json"], input=payload, timeout=30)
    )
    return table_data(html_ast), table_span_count(html_ast)


def ast_metrics(markdown, pandoc):
    ast = json.loads(subprocess.check_output([pandoc, "--from=gfm", "--to=json"], input=markdown.encode("utf-8"), timeout=30))
    text = visible(ast["blocks"])
    gfm_tables = table_data(ast)
    html_tables, html_spans = parse_html_tables(ast, pandoc)
    all_tables = gfm_tables + html_tables
    return {"visible_text": text, "tables": gfm_tables, "table_count": len(gfm_tables),
            "table_rows": sum(map(len, gfm_tables)), "table_cells": sum(len(row) for table in gfm_tables for row in table),
            "html_tables": html_tables, "html_table_blocks": len(html_tables),
            "all_tables": all_tables, "total_table_count": len(all_tables),
            "total_table_rows": sum(map(len, all_tables)),
            "total_table_cells": sum(len(row) for table in all_tables for row in table),
            "merged_span_cells": table_span_count(ast) + html_spans,
            "code_blocks": len(list(nodes(ast, "CodeBlock"))), "headings": len(list(nodes(ast, "Header"))),
            "paragraphs": len(list(nodes(ast, "Para"))), "images": len(list(nodes(ast, "Image"))),
            "ordered_list_starts": [n["c"][0][0] for n in nodes(ast, "OrderedList")],
            "cjk_space_candidates": len(re.findall(rf"(?<=[{CJK}])[ \t]+(?=[{CJK}])", text)),
            "cjk_characters": len(re.findall(rf"[{CJK}]", text)),
            "replacement_characters": text.count("\ufffd"),
            "private_use_characters": sum(unicodedata.category(c) == "Co" for c in text)}


def docx_reference(path):
    with zipfile.ZipFile(path) as z:
        xml = ET.fromstring(z.read("word/document.xml"))
    text = "".join(n.text or "" for n in xml.iter(W + "t"))
    tables = [[[compact("".join(n.text or "" for n in c.iter(W + "t"))) for c in r.findall(W + "tc")]
               for r in t.findall(W + "tr")] for t in xml.iter(W + "tbl")]
    return text, tables


def coverage(expected, actual):
    counts = Counter(compact(expected))
    return round(sum((counts & Counter(compact(actual))).values()) / sum(counts.values()), 6) if counts else None


def compare_engines(baseline, candidate, references, output, manifest, pandoc):
    samples = json.loads(manifest.read_text(encoding="utf-8"))["samples"]
    runs = {}
    for name, folder in [("inspector", baseline), ("java", candidate)]:
        with (folder / "summary.csv").open(encoding="utf-8-sig", newline="") as stream:
            runs[name] = {r["sha256"]: r for r in csv.DictReader(stream)}
    output.mkdir(parents=True, exist_ok=False)
    reports = []
    for sample in samples:
        report = {"id": sample["id"], "category": sample["category"], "language": sample["language"], "pages": sample["pages"]}
        markdown = {}
        for name, folder in [("inspector", baseline), ("java", candidate)]:
            run = runs[name][sample["sha256"]]
            if run["exit_code"] != "0":
                raise ValueError(f"{name}/{sample['id']} 提取失败，不能作为完整基线冻结")
            raw = json.loads((folder / f"{run['id']}.json").read_text(encoding="utf-8"))
            markdown[name] = raw["markdown"] or ""
            report[name] = ast_metrics(markdown[name], pandoc)
            report[name].update(wall_ms=int(run["wall_ms"]), empty_text=not compact(report[name]["visible_text"]))
        before, after = compact(markdown["inspector"]), compact(markdown["java"])
        report["engine_markdown_similarity"] = round(SequenceMatcher(None, before, after, autojunk=False).ratio(), 6)
        if "markdown" in sample:
            reference = (references / (sample["id"] + ".md")).read_text(encoding="utf-8")
            if hashlib.sha256(reference.encode()).hexdigest() != sample["markdown"]["sha256"]:
                # Windows read_text 的通用换行不能改变原始参考稿摘要。
                if hashlib.sha256((references / (sample["id"] + ".md")).read_bytes()).hexdigest() != sample["markdown"]["sha256"]:
                    raise ValueError("参考 Markdown SHA-256 不符")
            expected = ast_metrics(reference, pandoc)["visible_text"]
            report["reference_kind"] = "markdown"
            for name in markdown:
                report[name]["reference_character_coverage"] = coverage(expected, report[name]["visible_text"])
                report[name]["reference_markdown_similarity"] = round(SequenceMatcher(None, compact(reference), compact(markdown[name]), autojunk=False).ratio(), 6)
        elif "docx" in sample:
            expected, tables = docx_reference(references / (sample["id"] + ".docx"))
            report.update(reference_kind="docx", reference_table_count=len(tables))
            for name in markdown:
                report[name]["reference_character_coverage"] = coverage(expected, report[name]["visible_text"])
                report[name]["table_structure_exact"] = report[name]["tables"] == tables
            if sample["id"].startswith("45-"):
                expected_rows = [r for t in tables for r in t if re.match(r"20\d\d년", r[0])]
                for name in markdown:
                    actual = [r for t in report[name]["tables"] for r in t if r and re.match(r"20\d\d년", r[0])]
                    expected_map = {r[0]: r for r in expected_rows}
                    actual_map = {r[0]: r for r in actual}
                    report[name]["month_rows"] = {"count": len(actual), "exact": sum(actual_map.get(k) == v for k, v in expected_map.items()),
                                                  "order_correct": [r[0] for r in expected_rows] == [r[0] for r in actual]}
        else:
            report["reference_kind"] = None
        diff = unified_diff(markdown["inspector"].splitlines(), markdown["java"].splitlines(),
                            fromfile=f"inspector/{sample['id']}.md", tofile=f"java/{sample['id']}.md", lineterm="")
        (output / (sample["id"] + ".diff")).write_text("\n".join(diff) + "\n", encoding="utf-8")
        reports.append(report)
    (output / "summary.json").write_text(json.dumps(reports, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    fields = ["id", "category", "language", "pages", "reference_kind", "engine_markdown_similarity"]
    fields += [f"{engine}_{metric}" for engine in ("inspector", "java") for metric in (
        "wall_ms", "reference_character_coverage", "reference_markdown_similarity", "table_count", "table_rows", "table_cells",
        "code_blocks", "headings", "paragraphs", "images", "cjk_space_candidates", "cjk_characters", "private_use_characters", "empty_text")]
    with (output / "summary.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields)
        writer.writeheader()
        for report in reports:
            flat = {k: report.get(k) for k in fields if k in report}
            flat.update({f"{engine}_{metric}": value for engine in ("inspector", "java") for metric, value in report[engine].items() if f"{engine}_{metric}" in fields})
            writer.writerow(flat)
    print(f"已完成 {len(reports)} 份双引擎对照；字符覆盖与 Markdown 相似度仅为观测指标：{output / 'summary.csv'}")
    return True
