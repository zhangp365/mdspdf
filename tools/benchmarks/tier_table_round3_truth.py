"""第三组专项对照：独立读取源 PDF，核对任务、管脚和跨页缩略语字段。

按已恢复单元格的物理位置比较文字，只证明这些字段的内容与归属；
不把它解释为全文语义正确率。依赖 PyMuPDF。
"""
import argparse
from collections import Counter
from pathlib import Path
import re
import unicodedata

import pymupdf as fitz

from tier_table_audit import digest, read, save, walk

ROOT = Path(__file__).resolve().parents[2]
TASK_ID = re.compile(r"\b(?:PO|PS|PW|RV)\.\d+\.\d+(?=\s*:)")


def normalized(text):
    return "".join(c for c in unicodedata.normalize("NFKC", text) if not c.isspace())


def tables(output, mode, name):
    doc = read(output / mode / name / "result.json")
    return [n for p in doc["pages"] for n in walk(p["nodes"]) if n["kind"] == "table"]


def words(page):
    matrix = page.rotation_matrix
    height = page.rect.height
    result = []
    for word in page.get_text("words"):
        b = fitz.Rect(word[:4]) * matrix
        result.append((b.x0, height - b.y1, b.x1, height - b.y0, word[4]))
    return result


def source_cell(cell, page_words):
    left, bottom, right, top = cell["bbox"]
    selected = [w for w in page_words if left <= (w[0] + w[2]) / 2 <= right
                and bottom <= (w[1] + w[3]) / 2 <= top]
    # Character multisets tolerate equivalent wrapping and PDF word segmentation.
    return Counter(normalized(" ".join(w[4] for w in selected)))


def glossary_truth(inputs, output):
    """Source rows come from the two printed columns, not recovered table edges."""
    name = "r3-t1-incident"
    source = []
    with fitz.open(inputs / (name + ".pdf")) as pdf:
        for page_number, bottom, top in [(71, 70, 668), (72, 528, 721)]:
            body = [w for w in words(pdf[page_number - 1])
                    if 70 <= w[0] and w[2] <= 500 and bottom <= w[1] <= top]
            keys = sorted((w for w in body if w[2] < 136), key=lambda w: -w[1])
            definitions = [[] for _ in keys]
            for word in (w for w in body if w[0] >= 140):
                row = min(range(len(keys)), key=lambda i: abs(keys[i][1] - word[1]))
                if abs(keys[row][1] - word[1]) > 7:
                    raise ValueError(f"unassigned glossary word on page {page_number}: {word}")
                definitions[row].append(word)
            source.extend(dict(page=page_number, key=key[4],
                definition=" ".join(w[4] for w in sorted(definition, key=lambda w: w[0])))
                for key, definition in zip(keys, definitions))
    local = [t for t in tables(output, "nomerge", name) if t["page"] in (71, 72)]
    merged = [t for t in tables(output, "merge", name) if t["page"] == 71]
    actual = [(t, row) for t in local for row in range(len(t["rows"]))]
    merged_rows = [(t, row) for t in merged for row in range(len(t["rows"]))]
    comparisons = []
    for mode, rows in [("nomerge", actual), ("merge", merged_rows)]:
        for index, expected in enumerate(source):
            for col, field in enumerate(["key", "definition"]):
                cell = None
                if index < len(rows):
                    table, row = rows[index]
                    cell = table["cells"][table["rows"][row]["cells"][col]]
                passed = cell is not None and cell["page"] == expected["page"] and (
                    Counter(normalized(cell["text"])) == Counter(normalized(expected[field])))
                comparisons.append(dict(mode=mode, row=index, col=col, key=expected["key"], passed=passed))
    doc = read(output / "nomerge" / name / "result.json")
    intro = [n for p in doc["pages"] if p["page"] == 71 for n in p["nodes"]
             if n["text"] == "Selected acronyms used in the publication are defined below."]
    return dict(source_rows=source, source_counts=[sum(r["page"] == p for r in source) for p in (71, 72)],
        local_rows=len(actual), merged_rows=len(merged_rows),
        single_cross_page_table=len(merged) == 1 and merged[0]["end_page"] == 72,
        intro_is_paragraph=len(intro) == 1 and intro[0]["kind"] == "paragraph", fields=comparisons)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, default=ROOT / "target/table-audit-round3/inputs")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    manifest = read(args.output / "manifest.json")
    for item in manifest["documents"]:
        if digest(args.inputs / (item["id"] + ".pdf")) != item["sha256"]:
            raise ValueError(f"PDF changed: {item['id']}")

    name = "r3-t1-ssdf"
    local = [t for t in tables(args.output, "nomerge", name) if 14 <= t["page"] <= 28]
    merged = next(t for t in tables(args.output, "merge", name) if t["page"] == 14)
    source_ids, comparisons = [], []
    with fitz.open(args.inputs / (name + ".pdf")) as pdf:
        for table in local:
            page_words = words(pdf[table["page"] - 1])
            left, right = table["x_coords"][1:3]
            source_ids.extend(TASK_ID.findall(" ".join(w[4] for w in page_words
                if left <= (w[0] + w[2]) / 2 <= right)))
            for cell in table["cells"]:
                if cell["col"] == 1 and TASK_ID.match(cell["text"]):
                    expected = source_cell(cell, page_words)
                    actual = Counter(normalized(cell["text"]))
                    comparisons.append(dict(id=TASK_ID.match(cell["text"])[0],
                        page=cell["page"], passed=expected == actual))
    actual_ids = [m for c in merged["cells"] if c["col"] == 1 for m in TASK_ID.findall(c["text"])]
    ssdf = dict(source_ids=source_ids, actual_ids=actual_ids,
                identifiers_equal=Counter(source_ids) == Counter(actual_ids),
                task_cells=comparisons, header_copies=sum(c["text"] == "Tasks" for c in merged["cells"]))

    name = "r3-t1-esp32s3-cn"
    table = next(t for t in tables(args.output, "nomerge", name) if t["page"] == 76)
    comparisons, pin_names, sequence = [], [], []
    with fitz.open(args.inputs / (name + ".pdf")) as pdf:
        page_words = words(pdf[75])
        for cell in table["cells"]:
            if cell["row"] < 2:
                continue
            expected = source_cell(cell, page_words)
            actual = Counter(normalized(cell["text"]))
            item = dict(row=cell["row"], col=cell["col"], text=cell["text"],
                        passed=expected == actual,
                        missing=dict(expected - actual), extra=dict(actual - expected))
            comparisons.append(item)
            if cell["col"] == 0:
                sequence.append(cell["text"].strip())
            if cell["col"] == 1:
                pin_names.append(item)
    pins = dict(pin_sequence=sequence, sequence_equal=sequence == [str(i) for i in range(1, 58)],
                pin_names=pin_names, body_fields=comparisons)
    glossary = glossary_truth(args.inputs, args.output)
    result = dict(ssdf=ssdf, pin_overview=pins, incident_glossary=glossary,
                  limitation="源文字与已恢复物理单元格对照；不代表全文人工语义真值或95%正确率")
    save(args.output / "field-truth.json", result)
    print("SSDF IDs", len(source_ids), ssdf["identifiers_equal"], "task cells",
          sum(c["passed"] for c in ssdf["task_cells"]), "/", len(ssdf["task_cells"]))
    print("pins", len(sequence), pins["sequence_equal"], "names",
          sum(c["passed"] for c in pin_names), "/", len(pin_names), "body fields",
          sum(c["passed"] for c in comparisons), "/", len(comparisons))
    print("glossary source rows", glossary["source_counts"], "fields",
          sum(c["passed"] for c in glossary["fields"]), "/", len(glossary["fields"]),
          "intro paragraph", glossary["intro_is_paragraph"])
    if not ssdf["identifiers_equal"] or not pins["sequence_equal"] or ssdf["header_copies"] != 1:
        raise SystemExit(1)
    if not all(c["passed"] for c in ssdf["task_cells"] + pin_names + comparisons):
        raise SystemExit(1)
    if (glossary["source_counts"] != [47, 15] or glossary["local_rows"] != 62
        or glossary["merged_rows"] != 62 or not glossary["single_cross_page_table"]
        or not glossary["intro_is_paragraph"] or not all(c["passed"] for c in glossary["fields"])):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
