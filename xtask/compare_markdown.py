"""将基线采集中的 Markdown 与上游参考稿逐份比对。"""

import argparse
import csv
from difflib import SequenceMatcher, unified_diff
import hashlib
import json
from pathlib import Path
from unicodedata import normalize

from fetch_baseline import MANIFEST, ROOT


def compact(markdown: str) -> str:
    return "".join(normalize("NFC", markdown).split())


def compare(baseline: Path, references: Path, output: Path) -> bool:
    samples = json.loads(MANIFEST.read_text(encoding="utf-8"))["samples"]
    pairs = [sample for sample in samples if "markdown" in sample]
    with (baseline / "summary.csv").open(encoding="utf-8-sig", newline="") as stream:
        runs = {row["sha256"]: row for row in csv.DictReader(stream)}

    expected = {}
    for sample in pairs:
        path = references / f"{sample['id']}.md"
        contents = path.read_bytes()
        if hashlib.sha256(contents).hexdigest() != sample["markdown"]["sha256"]:
            raise ValueError(f"{path} 的 SHA-256 与样本清单不一致")
        expected[sample["id"]] = contents.decode("utf-8")

    output.mkdir(parents=True, exist_ok=False)
    compared = 0
    with (output / "summary.csv").open("w", encoding="utf-8-sig", newline="") as stream:
        fields = ["id", "status", "reference_chars", "actual_chars", "markdown_similarity"]
        writer = csv.DictWriter(stream, fieldnames=fields)
        writer.writeheader()
        for sample in pairs:
            case = sample["id"]
            row = runs.get(sample["sha256"])
            if row is None:
                writer.writerow(dict(id=case, status="missing_baseline"))
                continue
            if row["exit_code"] != "0":
                writer.writerow(dict(id=case, status="extraction_failed"))
                continue

            data = json.loads((baseline / f"{row['id']}.json").read_text(encoding="utf-8"))
            actual = data["markdown"] or ""
            reference = expected[case]
            before, after = compact(reference), compact(actual)
            similarity = SequenceMatcher(None, before, after, autojunk=False).ratio()

            actual_path = output / f"{case}.actual.md"
            actual_path.write_text(actual, encoding="utf-8", newline="\n")
            diff = unified_diff(
                reference.splitlines(), actual.splitlines(),
                fromfile=f"reference/{case}.md", tofile=actual_path.name, lineterm="",
            )
            with (output / f"{case}.diff").open("w", encoding="utf-8", newline="\n") as patch:
                for line in diff:
                    patch.write(line + "\n")

            writer.writerow(dict(
                id=case, status="compared", reference_chars=len(before),
                actual_chars=len(after), markdown_similarity=f"{similarity:.6f}",
            ))
            compared += 1

    print(f"已比对 {compared}/{len(pairs)} 份参考稿：{output / 'summary.csv'}")
    return compared == len(pairs)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="包含 summary.csv 和逐份 JSON 的采集结果目录")
    parser.add_argument(
        "--references", type=Path, default=ROOT / "target" / "pdf-baseline" / "inputs",
        help="存放参考 .md 文件的目录",
    )
    parser.add_argument("--output", type=Path, required=True, help="比对结果目录，须为新目录")
    parser.add_argument("--candidate", type=Path, help="Stage 0：另一引擎的 baseline 兼容目录；按 PDF SHA 比对全部样本")
    parser.add_argument("--pandoc", default="pandoc", help="Stage 0 内容/表格结构解析使用的 Pandoc")
    args = parser.parse_args()

    try:
        if args.candidate:
            from layout_metrics import compare_engines
            complete = compare_engines(args.baseline, args.candidate, args.references, args.output, MANIFEST, args.pandoc)
        else:
            complete = compare(args.baseline, args.references, args.output)
    except (OSError, ValueError, KeyError) as exc:
        parser.exit(1, f"比对失败：{exc}\n")
    if not complete:
        parser.exit(1, "部分样本未完成采集，请查看报告中的 status 列。\n")


if __name__ == "__main__":
    main()
