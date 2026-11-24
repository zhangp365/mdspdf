"""采集固定版本的 Inspector / OpenDataLoader 本地规则基线，不调用 OCR 或 Hybrid。"""
import argparse
import csv
from datetime import datetime, timedelta, timezone
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import time
import tomllib
import zipfile

from fetch_baseline import MANIFEST, ROOT


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def execute(command, timeout):
    start = time.perf_counter()
    try:
        result = subprocess.run(command, capture_output=True, timeout=timeout)
        return result.returncode, result.stdout, result.stderr, round((time.perf_counter() - start) * 1000)
    except subprocess.TimeoutExpired as exc:
        return 124, exc.stdout or b"", (exc.stderr or b"") + b"\nStage 0 process timeout\n", round((time.perf_counter() - start) * 1000)


def collect_inspector(source, directory, key, binary, timeout):
    command = [str(binary), "baseline", str(source), "-o", str(directory / f"{key}.json"), "--timeout-seconds", str(timeout)]
    code, stdout, stderr, wall_ms = execute(command, timeout + 5)
    data = json.loads((directory / f"{key}.json").read_text(encoding="utf-8")) if code == 0 else {}
    if code == 0 and data["engine"] != "pdf-inspector 1.26.1":
        raise ValueError(f"Inspector 引擎版本不符：{data['engine']}")
    return command, code, stdout, stderr, wall_ms, data


def collect_java(source, directory, key, java, jar, timeout):
    command = [java, "-Dfile.encoding=UTF-8", "-Xmx2g", "-jar", str(jar),
               "--format", "markdown,json", "--hybrid", "off", "--threads", "1",
               "--reading-order", "xycut", "--table-method", "default", "--image-output", "external",
               "--output-dir", str(directory), str(source)]
    code, stdout, stderr, wall_ms = execute(command, timeout)
    raw = directory / (source.stem + ".json")
    md = directory / (source.stem + ".md")
    # CLI 的零退出码仍须核验逐份文件，而不是假设整批成功。
    if code == 0 and (not raw.is_file() or not md.is_file()):
        code = 125
        stderr += b"\nStage 0: expected Markdown/JSON missing\n"
    data = {}
    if code == 0:
        parsed = json.loads(raw.read_text(encoding="utf-8"))
        data = {"engine": "opendataloader-pdf 2.5.24 local-rules", "pages": parsed["number of pages"],
                "elapsed_ms": None, "pages_needing_ocr": None, "has_encoding_issues": None,
                "markdown": md.read_text(encoding="utf-8"), "raw_json": raw.name}
        write_json(directory / f"{key}.json", data)
    return command, code, stdout, stderr, wall_ms, data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--jar", required=True, type=Path)
    parser.add_argument("--java", default="java")
    parser.add_argument("--inputs", type=Path, default=ROOT / "target/pdf-baseline/inputs")
    parser.add_argument("--output", type=Path, default=ROOT / "target/pdf-baseline")
    parser.add_argument("--timeout-seconds", type=int, default=90)
    args = parser.parse_args()
    binary, jar, inputs = args.binary.resolve(), args.jar.resolve(), args.inputs.resolve()
    lock = tomllib.loads((ROOT / "ports/opendataloader-rs/UPSTREAM.toml").read_text(encoding="utf-8"))
    if sha256(jar) != lock["opendataloader"]["cli_jar_sha256"]:
        parser.error("CLI JAR SHA-256 与 UPSTREAM.toml 不一致")
    with zipfile.ZipFile(jar) as z:
        props = z.read("META-INF/maven/org.opendataloader/opendataloader-pdf-cli/pom.properties").decode()
        if "version=2.5.24" not in props.splitlines():
            parser.error("CLI JAR 版本不是 2.5.24")
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    for sample in manifest["samples"]:
        for kind, suffix in [(None, ".pdf"), ("markdown", ".md"), ("docx", ".docx")]:
            if kind is None or kind in sample:
                expected = sample if kind is None else sample[kind]
                path = inputs / (sample["id"] + suffix)
                if sha256(path) != expected["sha256"]:
                    parser.error(f"输入/参考文件 SHA-256 不一致：{path.name}")
    directories = {"inspector": args.output.resolve() / "inspector-1.26.1",
                   "java": args.output.resolve() / "odl-java-ref"}
    if any(path.exists() for path in directories.values()):
        parser.error("输出基线目录已存在；请用 --output 指定新目录，避免覆盖冻结基线")
    for directory in directories.values():
        directory.mkdir(parents=True)
    rows = {engine: [] for engine in directories}
    for index, sample in enumerate(manifest["samples"], 1):
        source, key = inputs / (sample["id"] + ".pdf"), f"{index:03}"
        for engine, directory in directories.items():
            if engine == "inspector":
                result = collect_inspector(source, directory, key, binary, args.timeout_seconds)
            else:
                result = collect_java(source, directory, key, args.java, jar, args.timeout_seconds)
            command, code, stdout, stderr, wall_ms, data = result
            (directory / f"{key}.stdout.log").write_bytes(stdout)
            (directory / f"{key}.log").write_bytes(stderr)
            write_json(directory / f"{key}.command.json", command)
            if code == 0:
                # Java 原稿须字节保留；Inspector 的 baseline JSON 是原始提取结果。
                if engine == "inspector":
                    (directory / (sample["id"] + ".md")).write_text(data["markdown"] or "", encoding="utf-8", newline="\n")
                if data["pages"] != sample["pages"]:
                    raise ValueError(f"{engine}/{sample['id']} 页数与清单不符")
            row = {"id": key, "sample_id": sample["id"], "input": str(source), "sha256": sample["sha256"],
                   "bytes": source.stat().st_size, "exit_code": code, "wall_ms": wall_ms,
                   "pages": data.get("pages", ""), "extraction_ms": data.get("elapsed_ms"),
                   "ocr_pages": json.dumps(data.get("pages_needing_ocr")), "markdown_chars": len(data.get("markdown") or "")}
            rows[engine].append(row)
            print(f"{sample['id']} {engine}: exit={code} wall={wall_ms}ms", flush=True)
    for engine, directory in directories.items():
        with (directory / "summary.csv").open("w", encoding="utf-8-sig", newline="") as stream:
            writer = csv.DictWriter(stream, fieldnames=list(rows[engine][0]))
            writer.writeheader()
            writer.writerows(rows[engine])
    reviewed = ROOT / "target/m2/opendataloader-2.5.24/markdown"
    previous = {sample["id"]: sha256(directories["java"] / (sample["id"] + ".md")) == sha256(reviewed / (sample["id"] + ".md"))
                for sample in manifest["samples"] if "docx" in sample and (reviewed / (sample["id"] + ".md")).exists()}
    write_json(args.output / "stage0-run.json", {
        "schema_version": 1, "date": datetime.now(timezone(timedelta(hours=8))).date().isoformat(), "platform": platform.platform(),
        "host_architecture": platform.machine(), "sample_count": len(manifest["samples"]),
        "page_count": sum(sample["pages"] for sample in manifest["samples"]),
        "sample_manifest_sha256": sha256(MANIFEST), "upstream_lock": lock,
        "binary_sha256": sha256(binary), "jar_sha256": sha256(jar),
        "java_version": subprocess.run([args.java, "-version"], capture_output=True).stderr.decode(errors="replace"),
        "python_version": platform.python_version(), "git_head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "timing_method": "One cold CLI process per PDF, serial; wall time includes process/JVM startup and output. Not an in-process algorithm benchmark.",
        "inspector_ocr_pages_are_one_based": True, "java_ocr_signal": "not provided; null is not a negative OCR decision",
        "previous_eight_markdown_byte_equal": previous,
        "results": {engine: {"completed": len(items), "failed": [r["sample_id"] for r in items if r["exit_code"] != 0],
                             "total_wall_ms": sum(r["wall_ms"] for r in items)} for engine, items in rows.items()},
    })
    if any(r["exit_code"] for items in rows.values() for r in items):
        parser.exit(1, "部分样本失败，已保留日志与 summary.csv；须核对后再冻结基线。\n")


if __name__ == "__main__":
    main()
