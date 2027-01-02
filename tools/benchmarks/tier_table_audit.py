"""分档 PDF 表格验收：固定样本、逐页/跨页探针、带图/无图导出及交错性能对比。

表格候选、文本覆盖和拓扑检查都是筛查指标，不能替代人工单元格真值或称为95%正确率。
需要 Python 3.10+、PyMuPDF；run 使用项目 CLI 和 layout-probe 的现有接口。
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import hashlib
import html
import json
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import time
from urllib.request import Request, urlopen

import pymupdf as fitz

ROOT = Path(__file__).resolve().parents[2]
IMAGES = re.compile(r'!\[[^\]]*\]\(([^)]+)\)|<img\b[^>]*\bsrc=["\']([^"\']+)["\'][^>]*>', re.I)


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def save(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def digest(path):
    checksum = hashlib.sha256()
    with path.open("rb") as source:
        while block := source.read(1024 * 1024):
            checksum.update(block)
    return checksum.hexdigest()


def source_tree():
    paths = [*ROOT.glob("crates/**/src/**/*.rs"), *ROOT.glob("ports/**/src/**/*.rs"),
             *ROOT.glob("crates/**/Cargo.toml"), *ROOT.glob("ports/**/Cargo.toml"),
             ROOT / "Cargo.toml", ROOT / "Cargo.lock", ROOT / "rust-toolchain.toml"]
    return {p.relative_to(ROOT).as_posix(): digest(p) for p in sorted(paths)}


def documents(args):
    rows = read(args.manifest)["documents"]
    if len({r["id"] for r in rows}) != len(rows):
        raise ValueError("duplicate document IDs")
    for row in rows:
        path = args.inputs / (row["id"] + ".pdf")
        if not path.is_file() or digest(path) != row["sha256"]:
            raise ValueError(f"missing or changed PDF: {row['id']}")
    return rows


def empty_output(path):
    if path.exists() and any(path.iterdir()):
        raise ValueError("Use an empty output directory")
    path.mkdir(parents=True, exist_ok=True)


def prepare(args):
    args.inputs.mkdir(parents=True, exist_ok=True)
    for row in read(args.manifest)["documents"]:
        path = args.inputs / (row["id"] + ".pdf")
        if not path.exists():
            temp = path.with_suffix(".download")
            try:
                request = Request(row["url"], headers={"User-Agent": "mdspdf-table-audit/1.0"})
                with urlopen(request, timeout=60) as response, temp.open("wb") as dest:
                    shutil.copyfileobj(response, dest)
                if digest(temp) != row["sha256"]:
                    raise ValueError(f"download changed: {row['id']}")
                temp.replace(path)
            finally:
                temp.unlink(missing_ok=True)
        if digest(path) != row["sha256"]:
            raise ValueError(f"PDF changed: {row['id']}")
        with fitz.open(path) as pdf:
            if len(pdf) != row["pages"]:
                raise ValueError(f"page count changed: {row['id']}")
        print("prepared", row["id"], flush=True)


def execute(command, folder, label):
    started = time.perf_counter()
    folder.mkdir(parents=True, exist_ok=True)
    try:
        proc = subprocess.run([str(s) for s in command], cwd=ROOT, capture_output=True, timeout=300)
        code, stdout, stderr = proc.returncode, proc.stdout, proc.stderr
    except subprocess.TimeoutExpired as exc:
        code, stdout, stderr = 124, exc.stdout or b"", exc.stderr or b"timeout"
    (folder / (label + ".stdout.txt")).write_bytes(stdout)
    (folder / (label + ".stderr.txt")).write_bytes(stderr)
    result = dict(command=[str(s) for s in command], exit_code=code,
                  seconds=time.perf_counter() - started)
    save(folder / (label + ".run.json"), result)
    return result


def run(args):
    rows = documents(args)
    empty_output(args.output)
    tree = source_tree()
    proof = dict(started_utc=datetime.now(timezone.utc).isoformat(), source=tree,
                 git_head=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip())
    for name, path in [("mdspdf", args.cli), ("layout-probe", args.probe)]:
        frozen = args.output / (name + path.suffix)
        shutil.copy2(path, frozen)
        proof[name] = dict(original=str(path), sha256=digest(frozen))
    save(args.output / "manifest.json", read(args.manifest))
    save(args.output / "build.json", proof)
    def convert_document(row):
        commands = []
        pdf = args.inputs / (row["id"] + ".pdf")
        for mode in ["nomerge", "merge"]:
            folder = args.output / mode / row["id"]
            commands.append(execute([args.output / ("layout-probe" + args.probe.suffix), pdf,
                folder, "all", "default", mode, "figures"], folder, "probe"))
        folder = args.output / "convert" / row["id"]
        for label, flags in [("with-images", []), ("no-images", ["--no-images", "--allow-partial"])]:
            commands.append(execute([args.output / ("mdspdf" + args.cli.suffix), "convert", pdf,
                "-o", folder / (label + ".md"), "--page-markers", "--visual-hints", "--json", *flags], folder, label))
        print("converted and probed", row["id"], flush=True)
        return commands

    commands = []
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for result in pool.map(convert_document, rows):
            commands.extend(result)
            save(args.output / "commands.json", commands)
    proof.update(source_stable=tree == source_tree(), finished_utc=datetime.now(timezone.utc).isoformat())
    save(args.output / "build.json", proof)
    review(args)
    if not proof["source_stable"] or any(r["exit_code"] != 0 and not
        ("--no-images" in r["command"] and r["exit_code"] == 7) for r in commands):
        raise SystemExit(1)


def walk(nodes):
    """包括列表内和单元格内的嵌套表，避免只统计顶层节点而误报漏表。"""
    for node in nodes:
        yield node
        yield from walk(node.get("children", []))
        for item in node.get("items", []):
            yield from walk(item.get("children", []))
        for cell in node.get("cells", []):
            yield from walk(cell.get("children", []))


def visible(text):
    text = IMAGES.sub("", text)
    text = re.sub(r"<!--.*?-->", "", text, flags=re.S)
    text = re.sub(r"<br\s*/?>", " ", text)
    text = re.sub(r"<[^>]+>", " ", text)
    text = re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", text)
    # 图片引用替换后，管道表两侧的填充空格没有正文含义；保留其余词间边界。
    text = re.sub(r"\s*\|\s*", "|", text)
    return re.sub(r"\s+", " ", html.unescape(text)).strip()


def bodies(path, skipped):
    chunks = re.split(r"<!-- page: (\d+) -->", path.read_text(encoding="utf-8"))
    return {int(chunks[i]): visible(chunks[i + 1]) for i in range(1, len(chunks), 2)
            if int(chunks[i]) not in skipped}


def review(args):
    ledger, issues = [], []
    for row in read(args.output / "manifest.json")["documents"]:
        item = dict(id=row["id"], tier=row["tier"], pages=row["pages"], modes={})
        for mode in ["nomerge", "merge"]:
            path = args.output / mode / row["id"] / "result.json"
            if not path.is_file():
                issues.append([row["id"], mode, "missing probe output"])
                continue
            doc = read(path)
            tables = [dict(page=n["page"], end_page=n["end_page"], bbox=n["bbox"],
                rows=len(n["rows"]), cols=n["col_count"], valid=n["topology_valid"],
                header=[c["text"] for c in n["cells"] if c["row"] == 0],
                review="requires_manual_review")
                for p in doc["pages"] for n in walk(p["nodes"]) if n["kind"] == "table"]
            item["modes"][mode] = tables
            if not doc["deterministic"] or any(not t["valid"] for t in tables):
                issues.append([row["id"], mode, "parallel mismatch or invalid topology"])
        folder = args.output / "convert" / row["id"]
        if folder.is_dir():
            metadata = read(folder / "no-images.stdout.txt")
            skipped = metadata.get("skipped_pages", [])
            same = bodies(folder / "with-images.md", skipped) == bodies(folder / "no-images.md", skipped)
            refs = [html.unescape(a or b) for a, b in IMAGES.findall((folder / "with-images.md").read_text(encoding="utf-8"))]
            broken = [ref for ref in refs if not (folder / ref).is_file()]
            item.update(body_equal=same, skipped_pages=skipped, image_refs=len(refs), broken_images=broken)
            if not same or broken:
                issues.append([row["id"], "export", "body mismatch or broken image"])
        ledger.append(item)
    save(args.output / "table-ledger.json", ledger)
    save(args.output / "issues.json", issues)
    print("documents", len(ledger), "issues", len(issues))
    if issues:
        raise SystemExit(1)


def scan(args):
    """独立解析器候选；坐标在显式去旋转后统一到可见页，候选不是真值。"""
    for row in documents(args):
        pages = []
        with fitz.open(args.inputs / (row["id"] + ".pdf")) as pdf:
            for number, page in enumerate(pdf, 1):
                height, rotation, matrix = page.rect.height, page.rotation, page.rotation_matrix
                page.set_rotation(0)
                candidates = []
                for table in page.find_tables().tables:
                    if table.row_count < 2 or table.col_count < 2:
                        continue
                    b = fitz.Rect(table.bbox) * matrix
                    candidates.append(dict(bbox=[b.x0, height - b.y1, b.x1, height - b.y0],
                        rows=table.row_count, cols=table.col_count, values=table.extract()))
                pages.append(dict(page=number, rotation=rotation, candidates=candidates))
        save(args.output / (row["id"] + ".json"), pages)
        print(row["id"], sum(len(p["candidates"]) for p in pages), "candidates", flush=True)


def check(args):
    results = []
    for case in read(args.checkpoints)["cases"]:
        doc = read(args.output / case["mode"] / case["document"] / "result.json")
        nodes = [node for page in doc["pages"] if page["page"] == case["page"] for node in walk(page["nodes"])]
        tables = [node for node in nodes if node["kind"] == "table"]
        errors = []
        if case.get("forbid_any_table"):
            if tables:
                errors.append("visual region became a table")
        elif case.get("forbid_multicolumn_table"):
            if any(t["col_count"] > 1 for t in tables):
                errors.append("prose became a multicolumn table")
        else:
            matched = [t for t in tables if (len(t["rows"]), t["col_count"], t["end_page"]) ==
                       (case["rows"], case["cols"], case["end_page"])]
            if len(matched) != 1:
                errors.append("expected one matching table")
            else:
                table = matched[0]
                if not table["topology_valid"]:
                    errors.append("invalid topology")
                for expected in case.get("cells", []):
                    cell_id = table["rows"][expected["row"]]["cells"][expected["col"]]
                    cell = table["cells"][cell_id]
                    actual = re.sub(r"\s+", " ", cell["text"]).strip()
                    if ("text" in expected and actual != expected["text"]) or (
                        "contains" in expected and expected["contains"] not in actual) or (
                        "row_span" in expected and cell["row_span"] != expected["row_span"]) or (
                        "col_span" in expected and cell["col_span"] != expected["col_span"]):
                        errors.append(dict(expected=expected, actual=actual, row_span=cell["row_span"]))
        if "table_top_max" in case and any(t["bbox"][3] > case["table_top_max"] for t in tables):
            errors.append("diagram labels became a table")
        if "figure_contains_bbox" in case:
            b = case["figure_contains_bbox"]
            if not any(n["kind"] == "figure" and n["bbox"][0] <= b[0] + 1 and n["bbox"][1] <= b[1] + 1
                and n["bbox"][2] >= b[2] - 1 and n["bbox"][3] >= b[3] - 1 for n in nodes):
                errors.append("diagram crop is incomplete")
        if "min_figures" in case and sum(n["kind"] == "figure" for n in nodes) < case["min_figures"]:
            errors.append("missing visual regions")
        results.append(dict(id=case["id"], passed=not errors, errors=errors))
        print(case["id"], "PASS" if not errors else "FAIL", flush=True)
    save(args.output / "checkpoints.json", results)
    if not all(r["passed"] for r in results):
        raise SystemExit(1)


def bench(args):
    rows = documents(args)
    empty_output(args.output)
    executables = {}
    for name in ["baseline", "candidate"]:
        source = getattr(args, name)
        target = args.output / (name + source.suffix)
        shutil.copy2(source, target)
        executables[name] = target
    warmups = []
    for repetition in range(args.warmups):
        for index, row in enumerate(rows):
            pair = ["baseline", "candidate"] if (repetition + index) % 2 == 0 else ["candidate", "baseline"]
            for name in pair:
                folder = args.output / "warmup" / str(repetition) / row["id"] / name
                result = execute([executables[name], "convert", args.inputs / (row["id"] + ".pdf"),
                    "-o", folder / "out.md", "--no-images", "--allow-partial", "--json"], folder, "convert")
                if result["exit_code"] not in [0, 7]:
                    raise RuntimeError(result)
                warmups.append(dict(id=row["id"], repetition=repetition, version=name, **result))
        save(args.output / "warmups.json", warmups)
        print("completed warmup pair", repetition + 1, flush=True)
    results = []
    for repetition in range(args.repeats):
        for index, row in enumerate(rows):
            pair = ["baseline", "candidate"] if (repetition + index) % 2 == 0 else ["candidate", "baseline"]
            for name in pair:
                folder = args.output / str(repetition) / row["id"] / name
                result = execute([executables[name], "convert", args.inputs / (row["id"] + ".pdf"),
                    "-o", folder / "out.md", "--no-images", "--allow-partial", "--json"], folder, "convert")
                if result["exit_code"] not in [0, 7]:
                    raise RuntimeError(result)
                results.append(dict(id=row["id"], repetition=repetition, version=name, **result))
            save(args.output / "samples.json", results)
        print("completed benchmark pair", repetition + 1, flush=True)
    medians = {name: {row["id"]: statistics.median(r["seconds"] for r in results
        if r["version"] == name and r["id"] == row["id"]) for row in rows} for name in executables}
    totals = {name: sum(values.values()) for name, values in medians.items()}
    save(args.output / "summary.json", dict(repeats=args.repeats, warmups=args.warmups, samples=len(rows),
        sha256={name: digest(path) for name, path in executables.items()}, per_document_medians=medians,
        sum_of_medians_seconds=totals, candidate_over_baseline=totals["candidate"] / totals["baseline"]))
    print(totals, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "run", "review", "scan", "check", "bench"])
    parser.add_argument("--manifest", type=Path, default=ROOT / "tests/tier-table-audit-20.json")
    parser.add_argument("--inputs", type=Path, default=ROOT / "target/table-audit-round2/inputs")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--cli", type=Path, default=ROOT / "target/release/mdspdf.exe")
    parser.add_argument("--probe", type=Path, default=ROOT / "target/debug/layout-probe.exe")
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--checkpoints", type=Path, default=ROOT / "tests/tier-table-audit-checkpoints.json")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--warmups", type=int, default=0)
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    if args.action != "prepare" and args.output is None:
        parser.error("--output is required")
    if args.action == "bench" and (not args.baseline or not args.candidate or args.repeats < 3):
        parser.error("bench requires --baseline, --candidate and at least three repetitions")
    if not 1 <= args.jobs <= 4:
        parser.error("--jobs must be between 1 and 4")
    if args.warmups < 0:
        parser.error("--warmups must not be negative")
    for key, value in vars(args).items():
        if isinstance(value, Path):
            setattr(args, key, value.resolve())
    globals()[args.action](args)


if __name__ == "__main__":
    main()
