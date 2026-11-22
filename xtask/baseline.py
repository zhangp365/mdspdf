"""批量采集真实 PDF 基线，原始内容和人工评分表只写入指定本地目录。"""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path, nargs="+")
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--timeout-seconds", type=int, default=60)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    files = sorted({path.resolve() for source in args.inputs for path in (source.rglob("*") if source.is_dir() else [source]) if path.is_file() and path.suffix.lower() == ".pdf"})
    with (args.output / "summary.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        fields = ["id", "input", "sha256", "bytes", "exit_code", "wall_ms", "pages", "extraction_ms", "ocr_pages", "markdown_chars", "text_completeness", "reading_order", "table_cells", "layout_notes"]
        writer = csv.DictWriter(stream, fieldnames=fields)
        writer.writeheader()
        for index, source in enumerate(files, 1):
            key = f"{index:03}"
            output = args.output / f"{key}.json"
            started = time.perf_counter()
            result = subprocess.run([str(args.binary.resolve()), "baseline", str(source), "-o", str(output), "--timeout-seconds", str(args.timeout_seconds)], capture_output=True)
            wall_ms = round((time.perf_counter() - started) * 1000)
            (args.output / f"{key}.log").write_bytes(result.stderr)
            data = json.loads(output.read_text(encoding="utf-8")) if result.returncode == 0 else {}
            with source.open("rb") as file:
                digest = hashlib.sha256()
                for block in iter(lambda: file.read(1024 * 1024), b""):
                    digest.update(block)
            row = dict(id=key, input=str(source), sha256=digest.hexdigest(), bytes=source.stat().st_size, exit_code=result.returncode,
                       wall_ms=wall_ms, pages=data.get("pages", ""), extraction_ms=data.get("elapsed_ms", ""),
                       ocr_pages=json.dumps(data.get("pages_needing_ocr", [])), markdown_chars=len(data.get("markdown") or ""))
            writer.writerow(row)
            stream.flush()
            print(f"{key}: exit={result.returncode} pages={row['pages']} chars={row['markdown_chars']}", flush=True)
    print("人工对照原件填写 text_completeness、reading_order、table_cells 和 layout_notes；空白表示尚未评分。")


if __name__ == "__main__":
    main()
