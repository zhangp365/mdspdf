"""冻结或校验 Stage 0 证据；完整存档包含原始输出/图片及既有八份 Word 对照。"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import zipfile

from fetch_baseline import ROOT
from layout_metrics import compact


def digest(data):
    return hashlib.sha256(data).hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def verify(output):
    index = json.loads((output / "archive-index.json").read_text(encoding="utf-8"))
    archive = output / "baselines.zip"
    assert digest(archive.read_bytes()) == index["archive_sha256"], "ZIP 摘要不符"
    with zipfile.ZipFile(archive) as z:
        assert z.testzip() is None
        expected = {row["path"] for row in index["files"]}
        assert len(expected) == len(index["files"]) == len(z.namelist()) and set(z.namelist()) == expected
        for row in index["files"]:
            data = z.read(row["path"])
            assert len(data) == row["bytes"] and digest(data) == row["sha256"], row["path"]
    for row in index["sidecars"]:
        assert digest((output / row["path"]).read_bytes()) == row["sha256"], row["path"]
    assert index["counts"]["inspector_markdown"] == index["counts"]["java_markdown"] == 45
    assert index["counts"]["reviewed_word"] == 16
    print(f"Stage 0 存档校验通过：{len(expected)} 个成员、90 份 Markdown、16 份 Word、所有 SHA-256 一致。")


def freeze(source, output):
    if (output / "baselines.zip").exists():
        raise ValueError("存档已冻结，不覆盖；重采集请使用新的 --output")
    run = json.loads((source / "stage0-run.json").read_text(encoding="utf-8"))
    assert all(r["completed"] == 45 and not r["failed"] for r in run["results"].values())
    assert len(run["previous_eight_markdown_byte_equal"]) == 8 and all(run["previous_eight_markdown_byte_equal"].values())
    review = json.loads((output / "review.json").read_text(encoding="utf-8"))
    anchors = []
    for case in review["reading_order_anchors"]:
        row = {"id": case["id"], "criterion": case["criterion"], "anchors": case["anchors"]}
        for engine, folder in [("inspector", "inspector-1.26.1"), ("java", "odl-java-ref")]:
            text = compact((source / folder / (case["id"] + ".md")).read_text(encoding="utf-8")).replace("’", "'")
            positions = [text.find(compact(a).replace("’", "'")) for a in case["anchors"]]
            row[engine] = {"positions": positions, "all_present": min(positions) >= 0,
                           "order_correct": min(positions) >= 0 and positions == sorted(positions) and len(set(positions)) == len(positions)}
        anchors.append(row)
    write_json(output / "reading-order.json", anchors)
    for name, file in [("run.json", source / "stage0-run.json"), ("metrics.json", source / "stage0-comparison/summary.json"),
                       ("metrics.csv", source / "stage0-comparison/summary.csv"), ("downstream-probes.json", source / "stage0-probes/results.json"),
                       ("controls.json", source / "stage0-controls/results.json")]:
        shutil.copyfile(file, output / name)
    shutil.copyfile(ROOT / "tests/pdf-baseline.json", output / "sample-manifest.json")
    archive = output / "baselines.zip"
    files = []
    members = []
    for folder in ["inspector-1.26.1", "odl-java-ref", "stage0-comparison", "stage0-controls", "stage0-probes", "stage0-review",
                   "stage0-markdown-reference-inspector", "stage0-markdown-reference-java"]:
        members.extend((p, p.relative_to(source).as_posix()) for p in sorted((source / folder).rglob("*")) if p.is_file())
    for engine, folder in [("inspector", ROOT / "target/m2/windows-final"), ("java", ROOT / "target/m2/opendataloader-2.5.24/word")]:
        manifest = json.loads((ROOT / "tests/pdf-baseline.json").read_text(encoding="utf-8"))
        paths = [folder / (sample["id"] + ".docx") for sample in manifest["samples"] if "docx" in sample]
        assert len(paths) == 8
        members.extend((p, f"word-review/{engine}/{p.name}") for p in paths)
    for filename in ["UPSTREAM.toml", "THIRD_PARTY_NOTICES.md"]:
        members.append((ROOT / "ports/opendataloader-rs" / filename, f"provenance/{filename}"))
    for filename in ["README.md", "LICENSE", "NOTICE", "THIRD_PARTY/THIRD_PARTY_LICENSES.md", "THIRD_PARTY/THIRD_PARTY_NOTICES.md"]:
        members.append((ROOT / "target/tools/opendataloader-2.5.24" / filename, f"provenance/cli/{filename}"))
    for path in sorted((ROOT / "target/tools/opendataloader-2.5.24/THIRD_PARTY/licenses").rglob("*")):
        if path.is_file():
            members.append((path, "provenance/cli/THIRD_PARTY/licenses/" + path.name))
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for path, name in sorted(members, key=lambda x: x[1]):
            contents = path.read_bytes()
            z.writestr(name, contents)
            files.append({"path": name, "bytes": len(contents), "sha256": digest(contents)})
    sidecars = [{"path": p.name, "sha256": digest(p.read_bytes())} for p in sorted(output.iterdir()) if p.suffix in (".csv", ".json") and p.name != "archive-index.json"]
    counts = {"inspector_markdown": sum(r["path"].startswith("inspector-1.26.1/") and r["path"].endswith(".md") for r in files),
              "java_markdown": sum(r["path"].startswith("odl-java-ref/") and r["path"].endswith(".md") for r in files),
              "java_images": sum(r["path"].startswith("odl-java-ref/") and r["path"].endswith(".png") for r in files),
              "reviewed_word": sum(r["path"].startswith("word-review/") for r in files)}
    index = {"schema_version": 1, "archive_sha256": digest(archive.read_bytes()), "archive_bytes": archive.stat().st_size,
             "counts": counts, "files": files, "sidecars": sidecars,
             "inputs": "Original PDFs/reference MD/DOCX are reproducible with xtask/fetch_baseline.py and sample-manifest.json; CLI JAR/ZIP and native EXE are identified by run.json hashes."}
    write_json(output / "archive-index.json", index)
    (output / "baselines.zip.sha256").write_text(index["archive_sha256"] + "  baselines.zip\n", encoding="ascii")
    verify(output)
    print(f"存档 {archive.stat().st_size:,} bytes；ODL 原始图片 {counts['java_images']} 张。")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=ROOT / "target/pdf-baseline")
    parser.add_argument("--output", type=Path, default=ROOT / "tests/pdfium-stage0/2026-11-24")
    parser.add_argument("--verify", action="store_true")
    args = parser.parse_args()
    if args.verify:
        verify(args.output)
    else:
        freeze(args.source, args.output)


if __name__ == "__main__":
    main()
