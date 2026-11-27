"""Stage 6 三方基线量化对比：pdf-inspector 1.26.1 vs ODL Java 2.5.24 vs mdspdf (PDFium + opendataloader-rs)。"""
import argparse
from collections import Counter
import csv
import ctypes
from datetime import datetime, timedelta, timezone
from difflib import SequenceMatcher
import hashlib
import io
import json
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time
import zipfile

from fetch_baseline import MANIFEST, ROOT
from layout_metrics import ast_metrics, compact, coverage, docx_reference
from sync_licenses import parse_upstream_versions

STAGE0_DEFAULT = ROOT / "tests/pdfium-stage0/2026-11-24"


class IoCounters(ctypes.Structure):
    _fields_ = [
        (name, ctypes.c_uint64)
        for name in (
            "ReadOperationCount",
            "WriteOperationCount",
            "OtherOperationCount",
            "ReadTransferCount",
            "WriteTransferCount",
            "OtherTransferCount",
        )
    ]


class JobBasicLimit(ctypes.Structure):
    _fields_ = [
        ("PerProcessUserTimeLimit", ctypes.c_int64),
        ("PerJobUserTimeLimit", ctypes.c_int64),
        ("LimitFlags", ctypes.c_uint32),
        ("MinimumWorkingSetSize", ctypes.c_size_t),
        ("MaximumWorkingSetSize", ctypes.c_size_t),
        ("ActiveProcessLimit", ctypes.c_uint32),
        ("Affinity", ctypes.c_size_t),
        ("PriorityClass", ctypes.c_uint32),
        ("SchedulingClass", ctypes.c_uint32),
    ]


class JobExtendedLimit(ctypes.Structure):
    _fields_ = [
        ("BasicLimitInformation", JobBasicLimit),
        ("IoInfo", IoCounters),
        ("ProcessMemoryLimit", ctypes.c_size_t),
        ("JobMemoryLimit", ctypes.c_size_t),
        ("PeakProcessMemoryUsed", ctypes.c_size_t),
        ("PeakJobMemoryUsed", ctypes.c_size_t),
    ]


def sha256_bytes(data):
    return hashlib.sha256(data).hexdigest()


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")


def run_measured_windows(command, timeout):
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.CreateJobObjectW.restype = ctypes.c_void_p
    k32.AssignProcessToJobObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    k32.QueryInformationJobObject.argtypes = [
        ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32, ctypes.POINTER(ctypes.c_uint32),
    ]
    k32.CloseHandle.argtypes = [ctypes.c_void_p]
    job = k32.CreateJobObjectW(None, None)
    started = time.perf_counter()
    proc = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    assigned = bool(job) and bool(k32.AssignProcessToJobObject(job, int(proc._handle)))
    try:
        stdout, stderr = proc.communicate(timeout=timeout)
        code = proc.returncode
    except subprocess.TimeoutExpired:
        proc.kill()
        stdout, stderr = proc.communicate()
        code = 124
    wall_ms = round((time.perf_counter() - started) * 1000)
    peak_proc = None
    peak_job = None
    if assigned:
        info = JobExtendedLimit()
        if k32.QueryInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info), None):
            peak_proc = int(info.PeakProcessMemoryUsed)
            peak_job = int(info.PeakJobMemoryUsed)
    if job:
        k32.CloseHandle(job)
    return {
        "exit_code": code,
        "stdout": stdout,
        "stderr": stderr,
        "wall_ms": wall_ms,
        "peak_process_bytes": peak_proc,
        "peak_job_bytes": peak_job,
    }


def run_measured_unix(command, timeout):
    helper = (
        "import json, resource, subprocess, sys; "
        "r = subprocess.run(sys.argv[2:], capture_output=True); "
        "u = resource.getrusage(resource.RUSAGE_CHILDREN); "
        "open(sys.argv[1], 'w', encoding='utf-8').write(json.dumps({'code': r.returncode, 'rss_kb': u.ru_maxrss})); "
        "sys.stdout.buffer.write(r.stdout); sys.stderr.buffer.write(r.stderr); sys.exit(r.returncode)"
    )
    marker = Path(f"/tmp/mdspdf-stage6-mem-{time.time_ns()}.json")
    started = time.perf_counter()
    try:
        result = subprocess.run(
            [sys.executable, "-c", helper, str(marker), *command],
            capture_output=True,
            timeout=timeout,
        )
        code, stdout, stderr = result.returncode, result.stdout, result.stderr
    except subprocess.TimeoutExpired as exc:
        code, stdout, stderr = 124, exc.stdout or b"", exc.stderr or b""
    wall_ms = round((time.perf_counter() - started) * 1000)
    peak_rss = None
    if marker.is_file():
        meta = json.loads(marker.read_text(encoding="utf-8"))
        peak_rss = int(meta["rss_kb"]) * 1024
        marker.unlink(missing_ok=True)
    return {
        "exit_code": code,
        "stdout": stdout,
        "stderr": stderr,
        "wall_ms": wall_ms,
        "peak_process_bytes": peak_rss,
        "peak_job_bytes": peak_rss,
    }


def run_measured(command, timeout):
    if sys.platform == "win32":
        return run_measured_windows(command, timeout)
    return run_measured_unix(command, timeout)


def verify_inputs(samples, inputs_dir):
    for sample in samples:
        for kind, suffix in [(None, ".pdf"), ("markdown", ".md"), ("docx", ".docx")]:
            if kind is None or kind in sample:
                expected = sample if kind is None else sample[kind]
                path = inputs_dir / (sample["id"] + suffix)
                if not path.is_file() or sha256_file(path) != expected["sha256"]:
                    raise ValueError(f"输入或参考文件 SHA-256 校验失败：{path}")


def load_stage0_archive(archive_dir):
    index = json.loads((archive_dir / "archive-index.json").read_text(encoding="utf-8"))
    zip_path = archive_dir / "baselines.zip"
    if sha256_file(zip_path) != index["archive_sha256"]:
        raise ValueError("Stage 0 baselines.zip SHA-256 校验失败")
    review = json.loads((archive_dir / "review.json").read_text(encoding="utf-8"))
    run_meta = json.loads((archive_dir / "run.json").read_text(encoding="utf-8"))
    data = {"inspector": {}, "java": {}, "review": review, "run": run_meta}
    with zipfile.ZipFile(zip_path) as zf:
        for engine, folder in [("inspector", "inspector-1.26.1"), ("java", "odl-java-ref")]:
            rows = list(csv.DictReader(io.StringIO(zf.read(f"{folder}/summary.csv").decode("utf-8-sig"))))
            for row in rows:
                sid = row["sample_id"]
                raw = json.loads(zf.read(f"{folder}/{row['id']}.json").decode("utf-8"))
                data[engine][sid] = {
                    "wall_ms": int(row["wall_ms"]),
                    "extraction_ms": raw.get("elapsed_ms"),
                    "pages": raw.get("pages"),
                    "pages_needing_ocr": raw.get("pages_needing_ocr"),
                    "has_encoding_issues": raw.get("has_encoding_issues"),
                    "markdown": raw.get("markdown") or "",
                }
    return data


def collect_mdspdf(binary, inputs_dir, samples, out_dir, timeout):
    out_dir.mkdir(parents=True, exist_ok=True)
    runs = {}
    for idx, sample in enumerate(samples, 1):
        sid = sample["id"]
        source = inputs_dir / f"{sid}.pdf"
        json_out = out_dir / f"{idx:03}.json"
        cmd = [str(binary), "baseline", str(source), "-o", str(json_out), "--timeout-seconds", str(timeout)]
        res = run_measured(cmd, timeout + 10)
        (out_dir / f"{idx:03}.log").write_bytes(res["stderr"])
        payload = json.loads(json_out.read_text(encoding="utf-8")) if res["exit_code"] == 0 else {}
        if res["exit_code"] == 0:
            (out_dir / f"{sid}.md").write_text(payload.get("markdown") or "", encoding="utf-8", newline="\n")
            if payload.get("pages") != sample["pages"]:
                raise ValueError(f"页数不符：{sid} expected={sample['pages']} actual={payload.get('pages')}")
        runs[sid] = {
            "id": f"{idx:03}",
            "exit_code": res["exit_code"],
            "wall_ms": res["wall_ms"],
            "extraction_ms": payload.get("elapsed_ms"),
            "peak_process_bytes": res["peak_process_bytes"],
            "peak_job_bytes": res["peak_job_bytes"],
            "pages": payload.get("pages"),
            "pages_needing_ocr": payload.get("pages_needing_ocr") or [],
            "has_encoding_issues": payload.get("has_encoding_issues"),
            "engine": payload.get("engine"),
            "markdown": payload.get("markdown") or "",
        }
        mem_mb = round((res["peak_job_bytes"] or 0) / 1048576, 2)
        print(f"[{idx:02d}/{len(samples)}] mdspdf {sid}: exit={res['exit_code']} wall={res['wall_ms']}ms extract={runs[sid]['extraction_ms']}ms mem={mem_mb}MiB", flush=True)
    return runs


def collect_java_memory(jar, java_bin, inputs_dir, samples, out_dir, timeout):
    upstream = parse_upstream_versions(ROOT / "ports/opendataloader-rs/UPSTREAM.toml")
    if sha256_file(jar) != upstream["opendataloader"]["cli_jar_sha256"]:
        raise ValueError("Java CLI JAR SHA-256 与 UPSTREAM.toml 不一致")
    out_dir.mkdir(parents=True, exist_ok=True)
    runs = {}
    for idx, sample in enumerate(samples, 1):
        sid = sample["id"]
        source = inputs_dir / f"{sid}.pdf"
        sample_dir = out_dir / sid
        sample_dir.mkdir(parents=True, exist_ok=True)
        cmd = [
            java_bin, "-Dfile.encoding=UTF-8", "-Xmx2g", "-jar", str(jar),
            "--format", "markdown,json", "--hybrid", "off", "--threads", "1",
            "--reading-order", "xycut", "--table-method", "default", "--image-output", "external",
            "--output-dir", str(sample_dir), str(source),
        ]
        res = run_measured(cmd, timeout)
        runs[sid] = {
            "exit_code": res["exit_code"],
            "wall_ms": res["wall_ms"],
            "peak_process_bytes": res["peak_process_bytes"],
            "peak_job_bytes": res["peak_job_bytes"],
        }
        mem_mb = round((res["peak_job_bytes"] or 0) / 1048576, 2)
        print(f"[{idx:02d}/{len(samples)}] java-mem {sid}: exit={res['exit_code']} wall={res['wall_ms']}ms mem={mem_mb}MiB", flush=True)
    return runs


def compute_sample_45_months(tables, expected_rows):
    actual = [row for table in tables for row in table if row and re.match(r"20\d\d년", row[0])]
    expected_map = {row[0]: row for row in expected_rows}
    actual_map = {row[0]: row for row in actual}
    exact_rows = sum(actual_map.get(key) == val for key, val in expected_map.items())
    exact_cells = sum(
        sum(a == b for a, b in zip(actual_map.get(key, []), val))
        for key, val in expected_map.items()
    )
    return {
        "row_count": len(actual),
        "exact_rows": exact_rows,
        "exact_cells": exact_cells,
        "total_expected_cells": sum(len(row) for row in expected_rows),
        "order_correct": [row[0] for row in expected_rows] == [row[0] for row in actual],
    }


def evaluate_reading_order(review, engines_markdown, pandoc):
    results = []
    for case in review["reading_order_anchors"]:
        entry = {"id": case["id"], "criterion": case["criterion"], "anchors": case["anchors"]}
        for name, md_map in engines_markdown.items():
            vis = ast_metrics(md_map[case["id"]], pandoc)["visible_text"]
            text = compact(vis).replace("\u2019", "'")
            positions = [text.find(compact(anchor).replace("\u2019", "'")) for anchor in case["anchors"]]
            entry[name] = {
                "positions": positions,
                "all_present": min(positions) >= 0,
                "order_correct": min(positions) >= 0 and positions == sorted(positions) and len(set(positions)) == len(positions),
            }
        results.append(entry)
    return results


def cell_recall(expected_tables, actual_tables):
    expected = Counter(cell for table in expected_tables for row in table for cell in row if cell)
    if not expected:
        return None
    actual = Counter(cell for table in actual_tables for row in table for cell in row if cell)
    return round(sum((expected & actual).values()) / sum(expected.values()), 6)


def evaluate_sample(sample, inputs_dir, stage0, mdspdf_run, java_mem, pandoc):
    sid = sample["id"]
    sources = {
        "inspector": stage0["inspector"][sid],
        "java": stage0["java"][sid],
        "pdfium_rs": mdspdf_run,
    }
    row = {"id": sid, "category": sample["category"], "language": sample["language"], "pages": sample["pages"]}
    for name, src in sources.items():
        metrics = ast_metrics(src["markdown"], pandoc)
        entry = {
            "wall_ms": src["wall_ms"],
            "extraction_ms": src.get("extraction_ms"),
            "peak_job_bytes": src.get("peak_job_bytes"),
            "peak_process_bytes": src.get("peak_process_bytes"),
            "pages_needing_ocr": src.get("pages_needing_ocr"),
            "has_encoding_issues": src.get("has_encoding_issues"),
            "gfm_table_count": metrics["table_count"],
            "html_table_count": metrics["html_table_blocks"],
            "total_table_count": metrics["total_table_count"],
            "total_table_rows": metrics["total_table_rows"],
            "total_table_cells": metrics["total_table_cells"],
            "merged_span_cells": metrics["merged_span_cells"],
            "headings": metrics["headings"],
            "paragraphs": metrics["paragraphs"],
            "code_blocks": metrics["code_blocks"],
            "cjk_space_candidates": metrics["cjk_space_candidates"],
            "cjk_characters": metrics["cjk_characters"],
            "replacement_characters": metrics["replacement_characters"],
            "private_use_characters": metrics["private_use_characters"],
            "visible_chars": len(compact(metrics["visible_text"])),
            "empty_text": not compact(metrics["visible_text"]),
            "_visible_text": metrics["visible_text"],
            "_all_tables": metrics["all_tables"],
        }
        if name == "java" and java_mem and sid in java_mem:
            entry["rerun_wall_ms"] = java_mem[sid]["wall_ms"]
            entry["peak_job_bytes"] = java_mem[sid]["peak_job_bytes"]
            entry["peak_process_bytes"] = java_mem[sid]["peak_process_bytes"]
        row[name] = entry
    java_vis = row["java"]["_visible_text"]
    rust_vis = row["pdfium_rs"]["_visible_text"]
    row["rust_vs_java_char_coverage"] = coverage(java_vis, rust_vis)
    j_comp, r_comp = compact(java_vis), compact(rust_vis)
    row["rust_vs_java_seq_similarity"] = (
        round(SequenceMatcher(None, j_comp, r_comp, autojunk=False).ratio(), 6) if (j_comp or r_comp) else None
    )
    attach_reference_metrics(row, sample, inputs_dir, sources, pandoc)
    for name in sources:
        row[name].pop("_visible_text")
        row[name].pop("_all_tables")
    return row


def attach_reference_metrics(row, sample, inputs_dir, sources, pandoc):
    sid = sample["id"]
    if "markdown" in sample:
        ref_md = (inputs_dir / f"{sid}.md").read_text(encoding="utf-8")
        ref_vis = ast_metrics(ref_md, pandoc)["visible_text"]
        row["reference_kind"] = "markdown"
        for name, src in sources.items():
            row[name]["reference_char_coverage"] = coverage(ref_vis, row[name]["_visible_text"])
            row[name]["reference_md_similarity"] = round(
                SequenceMatcher(None, compact(ref_md), compact(src["markdown"]), autojunk=False).ratio(), 6
            )
    elif "docx" in sample:
        ref_text, ref_tables = docx_reference(inputs_dir / f"{sid}.docx")
        row["reference_kind"] = "docx"
        row["reference_table_count"] = len(ref_tables)
        row["reference_nonempty_cells"] = sum(1 for t in ref_tables for r in t for c in r if c)
        expected_45 = [r for t in ref_tables for r in t if r and re.match(r"20\d\d년", r[0])] if sid.startswith("45-") else []
        for name in sources:
            row[name]["reference_char_coverage"] = coverage(ref_text, row[name]["_visible_text"])
            row[name]["docx_cell_recall"] = cell_recall(ref_tables, row[name]["_all_tables"])
            if expected_45:
                row[name]["sample_45_months"] = compute_sample_45_months(row[name]["_all_tables"], expected_45)
    else:
        row["reference_kind"] = None


def evaluate_docx_samples(binary, inputs_dir, samples, out_dir, timeout):
    out_dir.mkdir(parents=True, exist_ok=True)
    results = []
    for sample in samples:
        if "docx" not in sample:
            continue
        sid = sample["id"]
        source = inputs_dir / f"{sid}.pdf"
        output = out_dir / f"{sid}.docx"
        cmd = [str(binary), str(source), "-o", str(output), "--json", "--allow-partial", "--timeout-seconds", str(timeout)]
        res = run_measured(cmd, timeout + 15)
        report = json.loads(res["stdout"].decode("utf-8")) if res["stdout"] else {}
        ref_text, ref_tables = docx_reference(inputs_dir / f"{sid}.docx")
        item = {
            "id": sid,
            "exit_code": res["exit_code"],
            "status": report.get("status"),
            "template": report.get("template"),
            "wall_ms": res["wall_ms"],
            "peak_job_bytes": res["peak_job_bytes"],
            "reference_tables": len(ref_tables),
            "reference_cells": sum(len(r) for t in ref_tables for r in t),
        }
        if output.is_file():
            with zipfile.ZipFile(output) as zf:
                assert zf.testzip() is None
                xml_text = zf.read("word/document.xml").decode("utf-8")
                media = [n for n in zf.namelist() if n.startswith("word/media/") and not n.endswith("/")]
            actual_text, actual_tables = docx_reference(output)
            item.update(
                docx_bytes=output.stat().st_size,
                actual_tables=len(actual_tables),
                actual_cells=sum(len(r) for t in actual_tables for r in t),
                grid_span_count=xml_text.count("<w:gridSpan"),
                v_merge_count=xml_text.count("<w:vMerge"),
                line_break_count=xml_text.count("<w:br"),
                media_count=len(media),
                char_recall=coverage(ref_text, actual_text),
                cell_recall=cell_recall(ref_tables, actual_tables),
            )
        results.append(item)
        print(f"docx {sid}: exit={item['exit_code']} tpl={item['template']} tbl={item.get('actual_tables')}/{item['reference_tables']} span={item.get('grid_span_count')}/{item.get('v_merge_count')} recall={item.get('char_recall')}", flush=True)
    return results


def summarize_engine(rows, engine):
    walls = [r[engine]["wall_ms"] for r in rows]
    extracts = [r[engine]["extraction_ms"] for r in rows if r[engine].get("extraction_ms") is not None]
    mems = [r[engine]["peak_job_bytes"] for r in rows if r[engine].get("peak_job_bytes") is not None]
    ref_cov = [r[engine]["reference_char_coverage"] for r in rows if r[engine].get("reference_char_coverage") is not None]
    ref_sim = [r[engine]["reference_md_similarity"] for r in rows if r[engine].get("reference_md_similarity") is not None]
    doc_cell = [r[engine]["docx_cell_recall"] for r in rows if r[engine].get("docx_cell_recall") is not None]
    return {
        "total_wall_ms": sum(walls),
        "median_wall_ms": statistics.median(walls),
        "p95_wall_ms": sorted(walls)[int(len(walls) * 0.95)],
        "total_extraction_ms": sum(extracts) if extracts else None,
        "median_extraction_ms": statistics.median(extracts) if extracts else None,
        "median_peak_job_mib": round(statistics.median(mems) / 1048576, 2) if mems else None,
        "max_peak_job_mib": round(max(mems) / 1048576, 2) if mems else None,
        "mean_reference_char_coverage": round(statistics.mean(ref_cov), 6) if ref_cov else None,
        "mean_reference_md_similarity": round(statistics.mean(ref_sim), 6) if ref_sim else None,
        "mean_docx_cell_recall": round(statistics.mean(doc_cell), 6) if doc_cell else None,
        "total_gfm_tables": sum(r[engine]["gfm_table_count"] for r in rows),
        "total_html_tables": sum(r[engine]["html_table_count"] for r in rows),
        "total_tables": sum(r[engine]["total_table_count"] for r in rows),
        "total_merged_span_cells": sum(r[engine]["merged_span_cells"] for r in rows),
        "total_cjk_space_candidates": sum(r[engine]["cjk_space_candidates"] for r in rows),
    }


def write_flat_csv(path, rows):
    fields = ["id", "category", "language", "pages", "reference_kind", "rust_vs_java_char_coverage", "rust_vs_java_seq_similarity"]
    metrics = (
        "wall_ms", "extraction_ms", "peak_job_bytes", "reference_char_coverage", "reference_md_similarity",
        "docx_cell_recall", "gfm_table_count", "html_table_count", "total_table_count",
        "total_table_rows", "total_table_cells", "merged_span_cells", "cjk_space_candidates", "empty_text",
    )
    fields += [f"{eng}_{m}" for eng in ("inspector", "java", "pdfium_rs") for m in metrics]
    with path.open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields)
        writer.writeheader()
        for row in rows:
            flat = {k: row.get(k) for k in fields if k in row}
            for eng in ("inspector", "java", "pdfium_rs"):
                for m in metrics:
                    flat[f"{eng}_{m}"] = row[eng].get(m)
            writer.writerow(flat)


def build_summary_payload(args, binary, samples, rows, reading_order, docx_results):
    vs_java_cov = [r["rust_vs_java_char_coverage"] for r in rows if r["rust_vs_java_char_coverage"] is not None]
    vs_java_sim = [r["rust_vs_java_seq_similarity"] for r in rows if r["rust_vs_java_seq_similarity"] is not None]
    scan_ids = [s["id"] for s in samples if s["category"] == "扫描和图像页"]
    return {
        "schema_version": 1,
        "date": datetime.now(timezone(timedelta(hours=8))).isoformat(),
        "platform": platform.platform(),
        "machine": platform.machine(),
        "binary": str(binary),
        "binary_bytes": binary.stat().st_size,
        "binary_sha256": sha256_file(binary),
        "git_head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "samples": len(samples),
        "pages": sum(s["pages"] for s in samples),
        "memory_method": (
            "Win32 Job Object PeakJobMemoryUsed (whole process tree commit)"
            if sys.platform == "win32"
            else "POSIX RUSAGE_CHILDREN ru_maxrss (peak RSS)"
        ),
        "engines": {eng: summarize_engine(rows, eng) for eng in ("inspector", "java", "pdfium_rs")},
        "rust_vs_java": {
            "nonempty_samples": len(vs_java_cov),
            "mean_char_coverage": round(statistics.mean(vs_java_cov), 6) if vs_java_cov else None,
            "mean_seq_similarity": round(statistics.mean(vs_java_sim), 6) if vs_java_sim else None,
        },
        "reading_order_pass": {
            eng: sum(1 for item in reading_order if item[eng]["order_correct"])
            for eng in ("inspector", "java", "pdfium_rs")
        },
        "scan_ocr_check": {
            sid: next(r["pdfium_rs"]["pages_needing_ocr"] for r in rows if r["id"] == sid)
            for sid in scan_ids
        },
        "sample_45": {
            eng: next(r[eng].get("sample_45_months") for r in rows if r["id"].startswith("45-"))
            for eng in ("inspector", "java", "pdfium_rs")
        },
        "docx_38_45": docx_results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--inputs", type=Path, default=ROOT / "target/pdf-baseline/inputs")
    parser.add_argument("--stage0", type=Path, default=STAGE0_DEFAULT)
    parser.add_argument("--jar", type=Path, help="可选：同步运行固定 Java CLI 采集同口径峰值内存")
    parser.add_argument("--java", default="java")
    parser.add_argument("--pandoc", default="pandoc")
    parser.add_argument("--timeout-seconds", type=int, default=90)
    parser.add_argument("--skip-docx", action="store_true")
    args = parser.parse_args()
    binary, out_dir, inputs_dir = args.binary.resolve(), args.output.resolve(), args.inputs.resolve()
    if out_dir.exists():
        parser.error("输出目录已存在，请指定新目录以防覆盖历史结果")
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    samples = manifest["samples"]
    verify_inputs(samples, inputs_dir)
    stage0 = load_stage0_archive(args.stage0.resolve())
    out_dir.mkdir(parents=True)
    mdspdf_runs = collect_mdspdf(binary, inputs_dir, samples, out_dir / "mdspdf", args.timeout_seconds)
    failed = [sid for sid, run in mdspdf_runs.items() if run["exit_code"] != 0]
    if failed:
        raise RuntimeError(f"部分样本提取失败：{failed}")
    java_mem = None
    if args.jar:
        java_mem = collect_java_memory(
            args.jar.resolve(), args.java, inputs_dir, samples, out_dir / "java-mem", args.timeout_seconds
        )
    rows = [evaluate_sample(s, inputs_dir, stage0, mdspdf_runs[s["id"]], java_mem, args.pandoc) for s in samples]
    reading_order = evaluate_reading_order(
        stage0["review"],
        {
            "inspector": {sid: v["markdown"] for sid, v in stage0["inspector"].items()},
            "java": {sid: v["markdown"] for sid, v in stage0["java"].items()},
            "pdfium_rs": {sid: v["markdown"] for sid, v in mdspdf_runs.items()},
        },
        args.pandoc,
    )
    docx_results = []
    if not args.skip_docx and shutil.which(args.pandoc):
        docx_results = evaluate_docx_samples(binary, inputs_dir, samples, out_dir / "docx", args.timeout_seconds)
    summary = build_summary_payload(args, binary, samples, rows, reading_order, docx_results)
    write_json(out_dir / "summary.json", summary)
    write_json(out_dir / "samples.json", rows)
    write_json(out_dir / "reading-order.json", reading_order)
    write_json(out_dir / "docx-38-45.json", docx_results)
    write_flat_csv(out_dir / "samples.csv", rows)
    print(json.dumps(summary["engines"], ensure_ascii=False, indent=2))
    print("reading_order_pass:", summary["reading_order_pass"])
    print("sample_45:", json.dumps(summary["sample_45"], ensure_ascii=False))


if __name__ == "__main__":
    main()
