"""采集 M2 公开样本数据；字符召回不代替阅读顺序与版式复核。"""
import argparse
from collections import Counter
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import time
import unicodedata
import xml.etree.ElementTree as ET
import zipfile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


def docx_stats(path):
    with zipfile.ZipFile(path) as package:
        assert package.testzip() is None
        document = ET.fromstring(package.read("word/document.xml"))
        text = "".join(node.text or "" for node in document.iter(W + "t"))
        return {"text": text, "tables": len(list(document.iter(W + "tbl"))), "cells": len(list(document.iter(W + "tc"))), "images": sum(name.startswith("word/media/") and not name.endswith("/") for name in package.namelist())}


def normalized(text):
    return "".join(unicodedata.normalize("NFC", text).split())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--inputs", type=Path, default=Path("target/pdf-baseline/inputs"))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--soffice", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    inputs, binary = args.inputs.resolve(), args.binary.resolve()
    rows = []
    image_ids = set(range(19, 25)) | {33, 36, 42}
    for source in sorted(inputs.glob("*.pdf")):
        number = int(source.name[:2])
        key = source.stem
        row = {"id": key, "sha256": hashlib.sha256(source.read_bytes()).hexdigest(), "reading_order": "", "layout_notes": ""}

        def call(name, *words):
            start = time.perf_counter()
            result = subprocess.run([str(binary), *map(str, words), "--json"], capture_output=True, timeout=90)
            report = json.loads(result.stdout)
            (args.output / f"{key}-{name}.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
            (args.output / f"{key}-{name}.log").write_bytes(result.stderr)
            return result.returncode, report, round((time.perf_counter() - start) * 1000)

        baseline = args.output / f"{key}-baseline.json"
        code, _, elapsed = call("baseline-report", "baseline", source, "-o", baseline)
        row.update(baseline_exit=code, baseline_ms=elapsed)
        if code == 0:
            extracted = json.loads(baseline.read_text(encoding="utf-8"))
            (args.output / f"{key}.md").write_text(extracted.get("markdown") or "", encoding="utf-8")
            row["ocr_pages"] = json.dumps(extracted["pages_needing_ocr"])
        if number in image_ids:
            code, report, elapsed = call("images", "extract-images", source, "-o", args.output / f"{key}-images")
            row.update(images_exit=code, images_ms=elapsed, images_exported=len(report.get("images", [])), images_skipped=len(report.get("skipped_images", [])), image_skip_reasons=json.dumps(Counter(i["reason"] for i in report.get("skipped_images", [])), ensure_ascii=False))
        if number <= 6 or number >= 38:
            output = args.output / f"{key}.docx"
            code, report, elapsed = call("docx", source, "-o", output, "--allow-partial")
            row.update(docx_exit=code, docx_ms=elapsed, template=report.get("template", ""))
            if code in (0, 7):
                actual = docx_stats(output)
                row.update(actual_tables=actual["tables"], actual_cells=actual["cells"], actual_images=actual["images"])
                reference = source.with_suffix(".docx")
                if reference.exists():
                    expected = docx_stats(reference)
                    counts = Counter(normalized(expected["text"]))
                    recall = sum((counts & Counter(normalized(actual["text"]))).values()) / max(1, sum(counts.values()))
                    row.update(character_recall=round(recall, 6), reference_tables=expected["tables"], reference_cells=expected["cells"], reference_images=expected["images"])
                if args.soffice:
                    directory = args.output / "opened"
                    directory.mkdir(exist_ok=True)
                    result = subprocess.run([str(args.soffice), "--headless", "--convert-to", "pdf", "--outdir", str(directory), str(output.resolve())], capture_output=True, timeout=90)
                    row["libreoffice_opened"] = result.returncode == 0 and (directory / output.with_suffix(".pdf").name).is_file()
        rows.append(row)
        print(f"{key}: baseline={row['baseline_exit']} docx={row.get('docx_exit','-')} images={row.get('images_exported','-')}", flush=True)
    assert len(rows) == 45, len(rows)
    fields = list(dict.fromkeys(key for row in rows for key in row))
    with (args.output / "summary.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields)
        writer.writeheader()
        writer.writerows(rows)
    (args.output / "summary.json").write_text(json.dumps(rows, ensure_ascii=False, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
