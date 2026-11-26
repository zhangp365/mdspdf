"""对指定材料集运行当前 Rust 版面探针与固定 Java 规则基线，保留逐份证据。"""

import argparse
from collections import Counter
import csv
from datetime import datetime, timezone, timedelta
from difflib import SequenceMatcher, unified_diff
import json
from pathlib import Path
import platform
import shutil
import subprocess
import tomllib
import sys

from fetch_baseline import ROOT
from layout_metrics import compact, coverage, docx_reference
from stage0_baseline import collect_java, execute, sha256, write_json


def walk(value):
    if isinstance(value, dict):
        yield value
        for v in value.values():
            if isinstance(v, (dict, list)):
                yield from walk(v)
    elif isinstance(value, list):
        for item in value:
            yield from walk(item)


def java_text(value):
    if isinstance(value, list):
        return "\n".join(java_text(x) for x in value)
    if not isinstance(value, dict):
        return ""
    own = value.get("content", "")
    return "\n".join(([own] if isinstance(own, str) else []) + [
        java_text(value[k]) for k in ("kids", "list items", "rows", "cells") if k in value
    ])


def source_paths():
    """仅记录本轮依赖摘要，不复制已有源码或回归测试。"""
    return sorted(set((ROOT / "ports/opendataloader-rs/src").rglob("*.rs")) |
                  set((ROOT / "xtask/layout_probe/src").rglob("*.rs")) |
                  {ROOT / p for p in ["ports/opendataloader-rs/Cargo.toml",
                   "ports/opendataloader-rs/build.rs", "ports/opendataloader-rs/UPSTREAM.toml",
                   "xtask/layout_probe/Cargo.toml", "xtask/layout_probe/Cargo.lock",
                   "xtask/expansion_baseline.py", "xtask/stage0_baseline.py",
                   "xtask/layout_metrics.py", "xtask/fetch_baseline.py", "engines.lock"]})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, default=ROOT / "tests/pdf-expansion-50.json")
    parser.add_argument("--inputs", type=Path, default=ROOT / "target/pdf-expansion-50/inputs")
    parser.add_argument("--probe", type=Path, default=ROOT / ("target/layout-probe-build/release/layout-probe.exe" if sys.platform == "win32" else "target/layout-probe-build/release/layout-probe"))
    parser.add_argument("--jar", type=Path, default=ROOT / "target/tools/opendataloader-2.5.24/opendataloader-pdf-cli-2.5.24.jar")
    parser.add_argument("--java", default="java")
    parser.add_argument("--pandoc", default="pandoc")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--timeout-seconds", type=int, default=90)
    args = parser.parse_args()
    out, inputs, probe, jar = (p.resolve() for p in (args.output, args.inputs, args.probe, args.jar))
    m = json.loads(args.manifest.read_text(encoding="utf-8"))
    samples = m["samples"]
    ids = [s["id"] for s in samples]
    if not ids or len(set(ids)) != len(ids) or any(Path(s).name != s or "/" in s or "\\" in s or s in (".", "..") for s in ids):
        parser.error("清单必须包含唯一且不带目录的样本编号")
    if args.timeout_seconds <= 0:
        parser.error("超时必须大于0秒")
    if not probe.is_file() or not shutil.which(args.java):
        parser.error("请先构建Rust探针，并提供可用的Java命令")
    if any("markdown" in s for s in samples) and not shutil.which(args.pandoc):
        parser.error("含参考Markdown的样本需要Pandoc")
    lock = tomllib.loads((ROOT / "ports/opendataloader-rs/UPSTREAM.toml").read_text(encoding="utf-8"))
    if sha256(jar) != lock["opendataloader"]["cli_jar_sha256"]:
        parser.error("Java JAR 摘要与固定基线不符")
    for s in m["samples"]:
        for a, ext in [(s, ".pdf")] + [(s[k], ext) for k, ext in [("docx", ".docx"), ("markdown", ".md")] if k in s]:
            if sha256(inputs / (s["id"] + ext)) != a["sha256"]:
                parser.error(f"输入或参考文件摘要不符：{s['id']}{ext}")
    if out.exists():
        parser.error("输出目录已存在，请指定新目录，保留原有结果")
    out.mkdir(parents=True)
    (out / "rust").mkdir(); (out / "java").mkdir(); (out / "diff").mkdir()
    write_json(out / "sample-manifest.json", m)
    snapshots = {str(p.relative_to(ROOT)).replace("\\", "/"): sha256(p) for p in source_paths()}
    write_json(out / "source-sha256.json", snapshots)
    run = dict(date=datetime.now(timezone(timedelta(hours=8))).isoformat(), platform=platform.platform(),
               git_head=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
               git_status=subprocess.check_output(["git", "status", "--short"], cwd=ROOT, text=True),
               sample_manifest_sha256=sha256(args.manifest), probe_sha256=sha256(probe), jar_sha256=sha256(jar),
               java_version=subprocess.run([args.java, "-version"], capture_output=True).stderr.decode(errors="replace"),
               upstream_lock=lock, samples=len(m["samples"]), pages=sum(s["pages"] for s in m["samples"]),
               rust_config={"threads": 1, "table_method": "Default", "merge_continuation_tables": True,
                            "determinism_check": "second analysis with automatic parallel workers"},
               timing_note="串行逐PDF冷启动。Rust墙钟含单线程布局、并行一致性复跑与诊断JSON序列化；Java墙钟含JVM启动、JSON/Markdown及图片导出。两者不可当作纯算法性能比。",
               timeout_seconds=args.timeout_seconds)
    write_json(out / "run.json", run)
    results = []
    for index, s in enumerate(m["samples"], 1):
        sid = s["id"]; source = inputs / (sid + ".pdf"); dest = out / "rust" / sid
        dest.mkdir()
        command = [str(probe), str(source), str(dest)]
        code, stdout, stderr, elapsed = execute(command, args.timeout_seconds)
        (dest / "stdout.log").write_bytes(stdout); (dest / "stderr.log").write_bytes(stderr)
        write_json(dest / "command.json", command)
        row = dict(id=sid, category=s["category"], language=s["language"], pages=s["pages"],
                   rust_exit_code=code, rust_wall_ms=elapsed)
        print(f"[{index}/{len(samples)}] {sid} Rust exit={code} wall={elapsed}ms", flush=True)
        command, jcode, stdout, stderr, elapsed, _ = collect_java(source, out / "java", f"{index:03}", args.java, jar, args.timeout_seconds)
        for suffix, content in [("stdout.log", stdout), ("stderr.log", stderr)]:
            (out / "java" / f"{index:03}.{suffix}").write_bytes(content)
        write_json(out / "java" / f"{index:03}.command.json", command)
        row.update(java_exit_code=jcode, java_wall_ms=elapsed)
        print(f"[{index}/{len(samples)}] {sid} Java exit={jcode} wall={elapsed}ms", flush=True)
        if code == 0 and jcode == 0:
            r = json.loads((dest / "result.json").read_text(encoding="utf-8"))
            j = json.loads((out / "java" / (sid + ".json")).read_text(encoding="utf-8"))
            rt = "\n".join(n["text"] for p in r["pages"] for n in p["nodes"])
            jt = java_text(j["kids"])
            (dest / "java-text.txt").write_text(jt, encoding="utf-8")
            (dest / "body-text.txt").write_text(rt, encoding="utf-8")
            rn = [n for p in r["pages"] for n in walk(p["nodes"]) if "kind" in n and "bbox" in n]
            jn = list(walk(j["kids"]))
            rtable = [n for n in rn if n["kind"] == "table"]
            jtable = [n for n in jn if n.get("type") == "table"]
            row.update(rust_pages=r["page_count"], java_pages=j["number of pages"],
                       page_count_matches=r["page_count"] == j["number of pages"] == s["pages"],
                       deterministic=r["deterministic"], rust_extract_ms=r["extract_ms"], rust_layout_ms=r["layout_ms"],
                       rust_chars=len(compact(rt)), java_chars=len(compact(jt)),
                       java_character_coverage=coverage(jt, rt),
                       order_similarity=round(SequenceMatcher(None, compact(jt), compact(rt), autojunk=False).ratio(), 6) if compact(jt) or compact(rt) else None,
                       rust_tables=len(rtable), java_tables=len(jtable),
                       rust_table_cells=sum(len(n["cells"]) for n in rtable),
                       java_table_cells=sum(len(r["cells"]) for t in jtable for r in t["rows"]),
                       rust_table_topology_valid=all(n["topology_valid"] for n in rtable),
                       rust_ocr_pages=[p["page"] for p in r["pages"] if p["needs_ocr"]])
            for name, nodes, key in [("rust", rn, "kind"), ("java", jn, "type")]:
                counts = Counter(n.get(key) for n in nodes)
                for kind in ["heading", "paragraph", "list", "caption", "image"]:
                    row[f"{name}_{kind}s"] = counts[kind]
            if "docx" in s:
                expected, tables = docx_reference(inputs / (sid + ".docx"))
                row.update(reference_kind="docx", reference_tables=len(tables),
                           rust_reference_character_coverage=coverage(expected, rt),
                           java_reference_character_coverage=coverage(expected, jt))
            elif "markdown" in s:
                from layout_metrics import ast_metrics
                reference = (inputs / (sid + ".md")).read_text(encoding="utf-8")
                expected = ast_metrics(reference, args.pandoc)["visible_text"]
                row.update(reference_kind="markdown", rust_reference_character_coverage=coverage(expected, rt),
                           java_reference_character_coverage=coverage(expected, jt))
            diff = unified_diff(rt.splitlines(), jt.splitlines(), fromfile="rust/" + sid, tofile="java/" + sid, lineterm="")
            (out / "diff" / (sid + ".diff")).write_text("\n".join(diff) + "\n", encoding="utf-8")
        results.append(row)
        write_json(out / "results.json", results)
    fields = list(dict.fromkeys(k for r in results for k in r))
    with (out / "results.csv").open("w", encoding="utf-8-sig", newline="") as f:
        w = csv.DictWriter(f, fieldnames=fields); w.writeheader(); w.writerows(results)
    run["source_unchanged_during_run"] = all(sha256(ROOT / p) == h for p, h in snapshots.items())
    run["results"] = {engine: {"completed": len(results), "failed": [r["id"] for r in results if r[f"{engine}_exit_code"]],
                               "total_wall_ms": sum(r[f"{engine}_wall_ms"] for r in results)} for engine in ["rust", "java"]}
    run["all_page_counts_match"] = all(r.get("page_count_matches", False) for r in results)
    run["all_deterministic"] = all(r.get("deterministic", False) for r in results)
    run["invalid_table_topology"] = [r["id"] for r in results if r.get("rust_table_topology_valid") is False]
    write_json(out / "run.json", run)
    print(json.dumps(run["results"], ensure_ascii=False), flush=True)
    if (any(r[f"{e}_exit_code"] for r in results for e in ["rust", "java"])
            or not run["all_page_counts_match"] or not run["all_deterministic"]
            or run["invalid_table_topology"] or not run["source_unchanged_during_run"]):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
