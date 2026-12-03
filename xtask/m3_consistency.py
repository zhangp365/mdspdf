"""M3 跨平台输出一致性（95 样本）与 3.6 发布质量门槛检查。"""
from __future__ import annotations

import argparse
from collections import Counter
from difflib import SequenceMatcher, unified_diff
import hashlib
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import unicodedata
import xml.etree.ElementTree as ET
import zipfile

from layout_metrics import ast_metrics, compact
from platforms import ensure_utf8_stdio, host_platform

ROOT = Path(__file__).resolve().parents[1]
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
ZH_DOCX_IDS = (
    "02-poetry-commentary",
    "03-literature-slide",
    "04-research-disclosures",
    "38-word-zh-market-notice",
    "39-word-zh-contract-clauses",
    "40-word-bilingual-references",
    "41-word-zh-tax-form",
    "42-word-zh-engineering-diagram",
)
IMAGE_SAMPLE_NUMBERS = frozenset({19, 20, 21, 22, 23, 24, 33, 36, 42})


class _HtmlTableParser(HTMLParser):
    def __init__(self):
        super().__init__()
        self.tables = []
        self._in_table = 0
        self._rows = []
        self._cols = 0

    def handle_starttag(self, tag, attrs):
        low = tag.lower()
        if low == "table":
            self._in_table += 1
            if self._in_table == 1:
                self._rows = []
        elif self._in_table == 1 and low == "tr":
            self._cols = 0
        elif self._in_table == 1 and low in ("td", "th"):
            attr_map = dict(attrs)
            span = int(attr_map.get("colspan") or "1")
            self._cols += max(1, span)

    def handle_endtag(self, tag):
        low = tag.lower()
        if self._in_table == 1 and low == "tr":
            self._rows.append(self._cols)
        elif low == "table" and self._in_table > 0:
            if self._in_table == 1 and self._rows:
                self.tables.append([len(self._rows), max(self._rows)])
            self._in_table -= 1


def compact_text(text: str) -> str:
    return "".join(unicodedata.normalize("NFC", text).split())


def is_gfm_separator(line: str) -> bool:
    stripped = line.strip()
    if "|" not in stripped:
        return False
    cells = [c.strip() for c in stripped.strip("|").split("|")]
    return bool(cells) and all(re.fullmatch(r":?-{3,}:?", c) for c in cells)


def parse_markdown_structure(markdown: str) -> dict:
    lines = markdown.replace("\r\n", "\n").splitlines()
    headings = 0
    gfm_shapes = []
    in_fence = False
    i = 0
    while i < len(lines):
        line = lines[i]
        if line.strip().startswith("```"):
            in_fence = not in_fence
            i += 1
            continue
        if in_fence:
            i += 1
            continue
        if re.match(r"^#{1,6}\s+\S", line):
            headings += 1
            i += 1
            continue
        if i + 1 < len(lines) and "|" in line and is_gfm_separator(lines[i + 1]):
            cols = len([c for c in line.strip().strip("|").split("|")])
            rows = 1
            j = i + 2
            while j < len(lines) and "|" in lines[j] and lines[j].strip():
                rows += 1
                j += 1
            gfm_shapes.append([rows, cols])
            i = j
            continue
        i += 1
    parser = _HtmlTableParser()
    parser.feed(markdown)
    all_shapes = gfm_shapes + parser.tables
    return {
        "headings": headings,
        "tables": len(all_shapes),
        "table_shapes": all_shapes,
    }


def list_corpus_pdfs(baseline_dir: Path, expansion_dir: Path | None):
    pdfs = [(f"base/{p.stem}", p) for p in sorted(baseline_dir.glob("*.pdf"))]
    if expansion_dir and expansion_dir.is_dir():
        pdfs += [(f"exp/{p.stem}", p) for p in sorted(expansion_dir.glob("*.pdf"))]
    return pdfs


def collect_platform(binary: Path, output_dir: Path, baseline_dir: Path, expansion_dir: Path | None):
    output_dir.mkdir(parents=True, exist_ok=True)
    md_dir = output_dir / "markdown"
    md_dir.mkdir(exist_ok=True)
    plat = host_platform()
    records = {}
    with tempfile.TemporaryDirectory(prefix="mdspdf-collect-") as tmp:
        tmp_path = Path(tmp)
        for sample_id, pdf_path in list_corpus_pdfs(baseline_dir, expansion_dir):
            out_json = tmp_path / "baseline.json"
            res = subprocess.run(
                [str(binary), "baseline", str(pdf_path), "-o", str(out_json), "--force"],
                capture_output=True,
                text=True,
                timeout=120,
            )
            if res.returncode != 0:
                raise RuntimeError(f"baseline 失败：{sample_id} (rc={res.returncode}): {res.stderr}")
            data = json.loads(out_json.read_text(encoding="utf-8"))
            md = (data.get("markdown") or "").replace("\r\n", "\n")
            safe_name = sample_id.replace("/", "__") + ".md"
            (md_dir / safe_name).write_text(md, encoding="utf-8", newline="\n")
            struct_info = parse_markdown_structure(md)
            records[sample_id] = {
                "file": safe_name,
                "sha256": hashlib.sha256(md.encode("utf-8")).hexdigest(),
                "bytes": len(md.encode("utf-8")),
                "pages": data.get("pages"),
                "pages_needing_ocr": data.get("pages_needing_ocr", []),
                **struct_info,
            }
    manifest = {
        "schema_version": 1,
        "target": plat.triple,
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "sample_count": len(records),
        "samples": records,
    }
    (output_dir / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"COLLECTED: {plat.triple} {len(records)} samples -> {output_dir}")
    return manifest


def compare_two_manifests(dir_a: Path, dir_b: Path):
    man_a = json.loads((dir_a / "manifest.json").read_text(encoding="utf-8"))
    man_b = json.loads((dir_b / "manifest.json").read_text(encoding="utf-8"))
    keys_a, keys_b = sorted(man_a["samples"].keys()), sorted(man_b["samples"].keys())
    if keys_a != keys_b:
        raise RuntimeError(f"样本集合不一致：{len(keys_a)} vs {len(keys_b)}")
    exact = 0
    differences = []
    min_sim = 1.0
    structure_ok = True
    for key in keys_a:
        rec_a, rec_b = man_a["samples"][key], man_b["samples"][key]
        if rec_a["sha256"] == rec_b["sha256"]:
            exact += 1
            continue
        md_a = (dir_a / "markdown" / rec_a["file"]).read_text(encoding="utf-8")
        md_b = (dir_b / "markdown" / rec_b["file"]).read_text(encoding="utf-8")
        sim = SequenceMatcher(None, compact_text(md_a), compact_text(md_b), autojunk=False).ratio()
        min_sim = min(min_sim, sim)
        headings_ok = rec_a["headings"] == rec_b["headings"]
        tables_ok = rec_a["tables"] == rec_b["tables"]
        shapes_ok = rec_a["table_shapes"] == rec_b["table_shapes"]
        if not (headings_ok and tables_ok and shapes_ok):
            structure_ok = False
        diff_lines = list(unified_diff(
            md_a.splitlines(), md_b.splitlines(),
            fromfile=man_a["target"], tofile=man_b["target"], n=1, lineterm="",
        ))
        differences.append({
            "id": key,
            "similarity": round(sim, 6),
            "headings_match": headings_ok,
            "tables_match": tables_ok,
            "table_shapes_match": shapes_ok,
            "reason": "whitespace_or_float_boundary" if sim >= 0.995 else "content_divergence",
            "diff_preview": diff_lines[:20],
        })
    total = len(keys_a)
    exact_ratio = exact / max(1, total)
    passed = exact_ratio >= 0.95 and min_sim >= 0.995 and structure_ok
    return {
        "pair": [man_a["target"], man_b["target"]],
        "total": total,
        "exact_matches": exact,
        "exact_ratio": round(exact_ratio, 6),
        "min_similarity": round(min_sim, 6),
        "structure_match": structure_ok,
        "differences": differences,
        "passed": passed,
    }


def check_image_header(path: Path) -> tuple[int, int]:
    data = path.read_bytes()
    if data[:8] == b"\x89PNG\r\n\x1a\n" and len(data) >= 24:
        return struct.unpack(">II", data[16:24])
    if data[:2] == b"\xff\xd8":
        i = 2
        while i + 9 < len(data):
            if data[i] != 0xFF:
                i += 1
                continue
            marker = data[i + 1]
            if marker in (0xC0, 0xC1, 0xC2):
                h, w = struct.unpack(">HH", data[i + 5 : i + 9])
                return w, h
            length = struct.unpack(">H", data[i + 2 : i + 4])[0]
            i += 2 + length
    raise RuntimeError(f"无法解码导出图片头：{path}")


def docx_info(path: Path) -> dict:
    with zipfile.ZipFile(path) as pkg:
        if pkg.testzip() is not None:
            raise RuntimeError(f"DOCX ZIP 校验失败：{path}")
        doc_xml = pkg.read("word/document.xml").decode("utf-8")
        styles_xml = pkg.read("word/styles.xml").decode("utf-8")
    tree = ET.fromstring(doc_xml)
    text = "".join(node.text or "" for node in tree.iter(W + "t"))
    return {
        "text": text,
        "has_zh_fonts": ("宋体" in styles_xml and "黑体" in styles_xml),
        "has_a4": ("11906" in doc_xml and "16838" in doc_xml),
    }


def char_recall(expected_text: str, actual_text: str) -> float:
    exp = Counter(compact_text(expected_text))
    act = Counter(compact_text(actual_text))
    return round(sum((exp & act).values()) / max(1, sum(exp.values())), 6)


def check_images_gate(binary: Path, inputs_dir: Path, tmp_dir: Path) -> dict:
    exported_ok = 0
    skipped_total = 0
    for pdf_path in sorted(inputs_dir.glob("*.pdf")):
        if int(pdf_path.name[:2]) not in IMAGE_SAMPLE_NUMBERS:
            continue
        out_dir = tmp_dir / f"img-{pdf_path.stem}"
        res = subprocess.run(
            [str(binary), "extract-images", str(pdf_path), "-o", str(out_dir), "--json"],
            capture_output=True,
            text=True,
            timeout=90,
            check=True,
        )
        rep = json.loads(res.stdout)
        for item in rep.get("images", []):
            w, h = check_image_header(out_dir / item["file"])
            if w <= 0 or h <= 0 or (item.get("width") and (w, h) != (item["width"], item["height"])):
                raise RuntimeError(f"图片尺寸不符：{pdf_path.name} {item} vs {(w, h)}")
            exported_ok += 1
        for skip in rep.get("skipped_images", []):
            if not skip.get("reason"):
                raise RuntimeError(f"跳过图片缺少原因：{pdf_path.name} {skip}")
            skipped_total += 1
    return {"exported_verified": exported_ok, "skipped_with_reason": skipped_total, "passed": True}


def check_reading_order_anchors(binary: Path, inputs_dir: Path, reading_order_path: Path, tmp_dir: Path, pandoc="pandoc"):
    spec = json.loads(reading_order_path.read_text(encoding="utf-8"))
    passed_count = 0
    details = []
    for item in spec:
        pdf_path = inputs_dir / f"{item['id']}.pdf"
        out_json = tmp_dir / f"ro-{item['id']}.json"
        subprocess.run(
            [str(binary), "baseline", str(pdf_path), "-o", str(out_json), "--force"],
            check=True,
            capture_output=True,
            timeout=90,
        )
        md = json.loads(out_json.read_text(encoding="utf-8")).get("markdown") or ""
        visible_text = compact(ast_metrics(md, pandoc)["visible_text"]).replace("\u2019", "'")
        positions = [visible_text.find(compact(anchor).replace("\u2019", "'")) for anchor in item["anchors"]]
        all_present = min(positions) >= 0
        ordered = all_present and positions == sorted(positions) and len(set(positions)) == len(positions)
        if ordered:
            passed_count += 1
        details.append({"id": item["id"], "all_present": all_present, "order_correct": ordered})
    return passed_count, details


def convert_docx_once(binary: Path, pdf_path: Path, out_docx: Path, cache: dict):
    key = pdf_path.stem
    if key in cache:
        return cache[key]
    res = subprocess.run(
        [str(binary), str(pdf_path), "-o", str(out_docx), "--allow-partial", "--timeout-seconds", "120", "--json"],
        capture_output=True,
        text=True,
        timeout=150,
    )
    entry = (res.returncode, json.loads(res.stdout) if res.stdout.strip() else {}, out_docx)
    cache[key] = entry
    return entry


def check_zh_templates(binary: Path, inputs_dir: Path, tmp_dir: Path, cache: dict, hard_failures: list):
    zh_ok = 0
    zh_total = 0
    for sample_id in ZH_DOCX_IDS:
        pdf_path = inputs_dir / f"{sample_id}.pdf"
        code, rep, out_docx = convert_docx_once(binary, pdf_path, tmp_dir / f"{sample_id}.docx", cache)
        if code not in (0, 7):
            hard_failures.append(f"中文模板转换失败：{sample_id} rc={code}")
            continue
        info = docx_info(out_docx)
        zh_total += 1
        if rep.get("template") == "builtin:zh" and info["has_zh_fonts"] and info["has_a4"]:
            zh_ok += 1
        else:
            hard_failures.append(f"中文模板校验失败：{sample_id} tpl={rep.get('template')}")
    return zh_ok, zh_total


def check_docx_and_ocr_regression(binary: Path, inputs_dir: Path, stage6: dict, tmp_dir: Path, cache: dict, hard_failures: list):
    docx_results = []
    recalls = []
    for ref_stage6 in stage6["docx_38_45"]:
        sample_id = ref_stage6["id"]
        pdf_path = inputs_dir / f"{sample_id}.pdf"
        code, _, out_docx = convert_docx_once(binary, pdf_path, tmp_dir / f"{sample_id}.docx", cache)
        if code not in (0, 7):
            hard_failures.append(f"DOCX 转换失败：{sample_id} rc={code}")
            continue
        actual = docx_info(out_docx)
        expected = docx_info(pdf_path.with_suffix(".docx"))
        recall = char_recall(expected["text"], actual["text"])
        recalls.append(recall)
        if recall + 1e-3 < ref_stage6["char_recall"]:
            hard_failures.append(f"回归低于 Stage 6：{sample_id} {recall} < {ref_stage6['char_recall']}")
        docx_results.append({"id": sample_id, "char_recall": recall, "stage6_recall": ref_stage6["char_recall"]})

    mean_recall = round(sum(recalls) / max(1, len(recalls)), 6)
    if mean_recall < 0.99:
        hard_failures.append(f"正文平均字符召回率低于 99%：{mean_recall}")

    for scan_id, expected_ocr in stage6["scan_ocr_check"].items():
        out_json = tmp_dir / f"ocr-{scan_id}.json"
        subprocess.run(
            [str(binary), "baseline", str(inputs_dir / f"{scan_id}.pdf"), "-o", str(out_json), "--force"],
            check=True,
            capture_output=True,
            timeout=90,
        )
        actual_ocr = json.loads(out_json.read_text(encoding="utf-8"))["pages_needing_ocr"]
        if actual_ocr != expected_ocr:
            hard_failures.append(f"扫描 OCR 判别回归：{scan_id} {actual_ocr} != {expected_ocr}")
    return mean_recall, docx_results


def run_quality_gate(binary: Path, inputs_dir: Path, stage6_summary: Path, reading_order_path: Path):
    stage6 = json.loads(stage6_summary.read_text(encoding="utf-8"))
    hard_failures = []
    cache = {}
    with tempfile.TemporaryDirectory(prefix="mdspdf-m3-gate-") as tmp:
        tmp_dir = Path(tmp)
        zh_ok, zh_total = check_zh_templates(binary, inputs_dir, tmp_dir, cache, hard_failures)
        mean_recall, docx_results = check_docx_and_ocr_regression(binary, inputs_dir, stage6, tmp_dir, cache, hard_failures)
        images_report = check_images_gate(binary, inputs_dir, tmp_dir)
        ro_passed, ro_details = check_reading_order_anchors(binary, inputs_dir, reading_order_path, tmp_dir)
        stage6_ro = stage6["reading_order_pass"]["pdfium_rs"]
        if ro_passed < stage6_ro:
            hard_failures.append(f"阅读顺序回归：{ro_passed} < {stage6_ro}")

    return {
        "target": host_platform().triple,
        "hard_gates": {
            "body_mean_char_recall": mean_recall,
            "body_threshold": 0.99,
            "zh_template_passed": zh_ok,
            "zh_template_total": zh_total,
            "images": images_report,
            "reading_order_anchors_passed": ro_passed,
            "stage6_reading_order_baseline": stage6_ro,
            "docx_38_45": docx_results,
            "failures": hard_failures,
            "passed": not hard_failures,
        },
        "tracked_only": {
            "multi_column_reading_order_anchors": ro_details,
            "note": "多栏（建议>=90%）与表格（建议>=95%）按 M3 决策只跟踪、不阻断发布",
        },
    }


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_col = sub.add_parser("collect", help="采集当前平台在 95 样本上的 Markdown 输出与结构指纹")
    p_col.add_argument("--binary", type=Path, required=True)
    p_col.add_argument("--output", type=Path, required=True)
    p_col.add_argument("--baseline-dir", type=Path, default=ROOT / "target/pdf-baseline/inputs")
    p_col.add_argument("--expansion-dir", type=Path, default=ROOT / "target/pdf-expansion-50/inputs")

    p_cmp = sub.add_parser("compare", help="对比 2 个或 3 个平台的采集结果并检查 3.6 一致性门槛")
    p_cmp.add_argument("dirs", type=Path, nargs="+")
    p_cmp.add_argument("--report", type=Path)

    p_gate = sub.add_parser("gate", help="运行 3.6 发布质量硬门槛与 Stage 6 回归检查")
    p_gate.add_argument("--binary", type=Path, required=True)
    p_gate.add_argument("--inputs", type=Path, default=ROOT / "target/pdf-baseline/inputs")
    p_gate.add_argument(
        "--stage6-summary",
        type=Path,
        default=ROOT / "tests/pdfium-stage6/2026-11-27/windows-summary.json",
    )
    p_gate.add_argument(
        "--reading-order",
        type=Path,
        default=ROOT / "tests/pdfium-stage6/2026-11-27/reading-order.json",
    )
    p_gate.add_argument("--report", type=Path)

    args = parser.parse_args()
    if args.command == "collect":
        collect_platform(args.binary.resolve(), args.output.resolve(), args.baseline_dir.resolve(), args.expansion_dir.resolve())
    elif args.command == "compare":
        if len(args.dirs) < 2:
            raise RuntimeError("compare 至少需要 2 个平台采集目录")
        pairs = []
        for i in range(len(args.dirs)):
            for j in range(i + 1, len(args.dirs)):
                pairs.append(compare_two_manifests(args.dirs[i].resolve(), args.dirs[j].resolve()))
        summary = {"pairs": pairs, "passed": all(p["passed"] for p in pairs)}
        if args.report:
            args.report.parent.mkdir(parents=True, exist_ok=True)
            args.report.write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(json.dumps(summary, ensure_ascii=False, indent=2))
        if not summary["passed"]:
            raise SystemExit(1)
    else:
        result = run_quality_gate(
            args.binary.resolve(),
            args.inputs.resolve(),
            args.stage6_summary.resolve(),
            args.reading_order.resolve(),
        )
        if args.report:
            args.report.parent.mkdir(parents=True, exist_ok=True)
            args.report.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(json.dumps(result, ensure_ascii=False, indent=2))
        if not result["hard_gates"]["passed"]:
            raise SystemExit(1)


if __name__ == "__main__":
    main()
