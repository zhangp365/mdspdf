"""Reproducible native-PDF subsets and the unmodified official end2end evaluator.

Run --help for subcommands. Outputs (including failed pages) are always manifested.
No local page-level similarity is labelled as an official metric.
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
from urllib.parse import quote
from urllib.request import urlopen

SCORER_COMMIT = "ae0617a6d15daadc7f80ccb26dfee7f25503bca3"
HISTORICAL_REVISION = "f5f559bddf50e36f7f9899d842d0006f13ce8afc"
HISTORICAL_GT_SHA256 = "2fafe9329dc92fc426b30036aee51c716b3fcdcc1d20cb964dc7670579533817"
CURRENT_REVISION = "aa1ee96d106dbe53d0ae59474d75c6e6d9b53fec"
CURRENT_GT_SHA256 = "a45cd84b04ad8b793e775089640e6b681209abea33ead54c1828ddca35fae496"


def read(path):
    return json.loads(Path(path).read_text(encoding="utf-8-sig"))


def write(path, data):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf8")


def sha(path):
    with Path(path).open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest() if hasattr(hashlib, "file_digest") else hashlib.sha256(f.read()).hexdigest()


def document_id(pdf):
    stem = Path(pdf).stem
    if ".pdf_" in stem:
        return stem.rsplit(".pdf_", 1)[0]
    return re.sub(r"[_-](?:page)?\d+$", "", stem, flags=re.I)


def pdf_name(item):
    return Path(item["page_info"]["image_path"]).stem + ".pdf"


def download(url, path):
    path = Path(path)
    if path.exists():
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_suffix(path.suffix + ".download")
    for attempt in range(3):
        try:
            with urlopen(url, timeout=90) as r, temp.open("wb") as f:
                while chunk := r.read(1024 * 1024):
                    f.write(chunk)
            temp.replace(path)
            return
        except Exception:
            temp.unlink(missing_ok=True)
            if attempt == 2:
                raise


def select(args):
    items = read(args.gt)
    excluded = {document_id(r["pdf"]) for r in read(args.exclude)}
    available = {Path(r["rfilename"]).name for r in read(args.hf_info)["siblings"]
                 if r["rfilename"].startswith("ori_pdfs/")}
    buckets = {}
    for item in items:
        name = pdf_name(item)
        if name not in available or document_id(name) in excluded:
            continue
        attrs = item["page_info"].get("page_attribute", {})
        has_table = any(d["category_type"] == "table" for d in item["layout_dets"])
        key = (attrs.get("language", ""), attrs.get("data_source", ""), attrs.get("layout", ""), has_table)
        row = {"pdf": name, "document_id": document_id(name), "stratum": key}
        buckets.setdefault(key, []).append(row)
    for pool in buckets.values():
        pool.sort(key=lambda r: hashlib.sha256(("mdspdf-holdout-v1:" + r["pdf"]).encode()).hexdigest())
    selected, used = [], set(excluded)
    while len(selected) < args.count:
        progress = False
        for key in sorted(buckets):
            while buckets[key]:
                row = buckets[key].pop(0)
                if row["document_id"] not in used:
                    used.add(row["document_id"])
                    selected.append(row)
                    progress = True
                    break
            if len(selected) == args.count:
                break
        if not progress:
            raise ValueError("not enough disjoint original documents")
    write(args.output, selected)


def prepare(args):
    rows = read(args.selection)
    if args.revision == HISTORICAL_REVISION and sha(args.gt) != HISTORICAL_GT_SHA256:
        raise ValueError("historical GT hash mismatch")
    if args.revision == CURRENT_REVISION and sha(args.gt) != CURRENT_GT_SHA256:
        raise ValueError("current GT hash mismatch")
    items = {pdf_name(it): it for it in read(args.gt)}
    if args.download:
        base = f"https://huggingface.co/datasets/opendatalab/OmniDocBench/resolve/{args.pdf_revision}/ori_pdfs/"
        with ThreadPoolExecutor(max_workers=4) as pool:
            list(pool.map(lambda r: download(base + quote(r["pdf"]), args.pdf_dir / r["pdf"]), rows))
    records = [{**r, "document_id": document_id(r["pdf"]),
                "pdf_sha256": sha(args.pdf_dir / r["pdf"]),
                "gt_item_sha256": hashlib.sha256(json.dumps(items[r["pdf"]], sort_keys=True, ensure_ascii=False).encode()).hexdigest()}
               for r in rows]
    args.output.mkdir(parents=True, exist_ok=True)
    write(args.output / "ground_truth.json", [items[r["pdf"]] for r in rows])
    write(args.output / "manifest.json", {"dataset_revision": args.revision,
          "scorer_commit": SCORER_COMMIT, "input_mode": "native_pdf", "pdf_revision": args.pdf_revision,
          "gt_sha256": sha(args.gt), "subset_gt_sha256": sha(args.output / "ground_truth.json"), "selection_sha256": sha(args.selection),
          "pdf_dir": str(args.pdf_dir.resolve()), "count": len(rows), "records": records})


def convert(args):
    manifest = read(args.subset / "manifest.json")
    args.output.mkdir(parents=True, exist_ok=True)
    pred = args.output / "predictions"
    pred.mkdir(exist_ok=True)
    rows = []
    for row in manifest["records"]:
        pdf = Path(manifest["pdf_dir"]) / row["pdf"]
        if sha(pdf) != row["pdf_sha256"]:
            raise ValueError(f"input changed: {pdf}")
        dest = pred / Path(row["pdf"]).with_suffix(".md")
        dest.unlink(missing_ok=True)
        started = time.perf_counter()
        try:
            p = subprocess.run([str(args.exe.resolve()), "convert", str(pdf), "-o", str(dest), "--force", "--json"],
                               capture_output=True, timeout=120)
            code, stderr = p.returncode, p.stderr.decode("utf8", errors="replace")
        except subprocess.TimeoutExpired:
            code, stderr = 124, "conversion timeout"
        if code != 0 or not dest.exists():
            # The official evaluator must see an empty prediction, not a missing page.
            dest.write_text("", encoding="utf8")
        rows.append({"pdf": row["pdf"], "exit_code": code, "seconds": time.perf_counter()-started,
                     "prediction_sha256": sha(dest), "stderr": stderr})
        print(f"{len(rows)}/{manifest['count']} exit={code}", flush=True)
    write(args.output / "conversion.json", {"binary_sha256": sha(args.exe),
          "subset_manifest_sha256": sha(args.subset / "manifest.json"), "records": rows})


def evaluate(args):
    subset = read(args.subset / "manifest.json")
    if sha(args.subset / "ground_truth.json") != subset["subset_gt_sha256"]:
        raise ValueError("subset ground truth changed")
    if args.cdm:
        if sys.platform != "linux" or not all(shutil.which(cmd) for cmd in ("pdflatex", "kpsewhich", "gs")):
            raise RuntimeError("CDM requires Linux, TeX Live and Ghostscript; it cannot be replaced with zero")
    root = args.scorer.resolve()
    commit = subprocess.check_output(["git", "-C", str(root), "rev-parse", "HEAD"], text=True).strip()
    dirty = subprocess.check_output(["git", "-C", str(root), "status", "--porcelain"], text=True).strip()
    if commit != SCORER_COMMIT or dirty:
        raise ValueError("official scorer must be a clean checkout at the pinned SHA")
    conversion = read(args.predictions / "conversion.json")
    if conversion["subset_manifest_sha256"] != sha(args.subset / "manifest.json"):
        raise ValueError("predictions belong to another subset")
    for row in conversion["records"]:
        if sha(args.predictions / "predictions" / Path(row["pdf"]).with_suffix(".md")) != row["prediction_sha256"]:
            raise ValueError("prediction changed")
    metrics = {"text_block": {"metric": ["Edit_dist"]},
               "display_formula": {"metric": ["Edit_dist"] + (["CDM"] if args.cdm else []), "cdm_workers": 2},
               "table": {"metric": ["TEDS", "Edit_dist"], "teds_workers": 2},
               "reading_order": {"metric": ["Edit_dist"]}}
    config = {"end2end_eval": {"metrics": metrics, "dataset": {
        "dataset_name": "end2end_dataset",
        "ground_truth": {"data_path": str((args.subset / "ground_truth.json").resolve())},
        "prediction": {"data_path": str((args.predictions / "predictions").resolve())},
        "match_method": "quick_match", "match_workers": 2,
        "quick_match_truncated_timeout_sec": 300, "match_timeout_sec": 420,
        "timeout_fallback_max_chunk_span": 10, "timeout_fallback_order_penalty": 0.10}}}
    # JSON is valid YAML; avoid a dependency in this wrapper.
    cfg = args.predictions / "official-config.yaml"
    write(cfg, config)
    environment = json.loads(subprocess.check_output([str(args.python), "-c",
        "import json,sys,platform,importlib.metadata as m;print(json.dumps({'python':sys.version,'platform':platform.platform(),'packages':{d.metadata['Name'].lower().replace('_','-'):d.version for d in m.distributions()}}))"], text=True))
    lock = Path(__file__).with_name("requirements-official.lock")
    for requirement in lock.read_text(encoding="utf-8-sig").splitlines():
        if "==" in requirement:
            name, version = requirement.split("==", 1)
            if environment["packages"].get(name.lower().replace("_", "-")) != version:
                raise ValueError(f"official dependency differs from lock: {name}")
    write(args.predictions / "evaluation-manifest.json", {"scorer_commit": commit,
          "config_sha256": sha(cfg), "cdm": "enabled" if args.cdm else "not_measured",
          "overall": "available_in_official_results" if args.cdm else "not_reported_without_CDM",
          "wrapper_sha256": sha(Path(__file__)), "dependency_lock_sha256": sha(lock),
          "subset_manifest_sha256": sha(args.subset / "manifest.json"),
          "environment": environment})
    subprocess.run([str(args.python.resolve()), str(root / "pdf_validation.py"), "--config", str(cfg.resolve())],
                   cwd=args.predictions, check=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    subs = p.add_subparsers(dest="command", required=True)
    s = subs.add_parser("select-holdout")
    for name in ("gt", "exclude", "hf-info", "output"):
        s.add_argument("--"+name, type=Path, required=True)
    s.add_argument("--count", type=int, default=100)
    s.set_defaults(func=select)
    s = subs.add_parser("prepare")
    for name in ("gt", "selection", "pdf-dir", "output"):
        s.add_argument("--"+name, type=Path, required=True)
    s.add_argument("--revision", required=True, choices=[HISTORICAL_REVISION, CURRENT_REVISION])
    s.add_argument("--pdf-revision", default=HISTORICAL_REVISION, choices=[HISTORICAL_REVISION])
    s.add_argument("--download", action="store_true")
    s.set_defaults(func=prepare)
    s = subs.add_parser("convert")
    for name in ("subset", "exe", "output"):
        s.add_argument("--"+name, type=Path, required=True)
    s.set_defaults(func=convert)
    s = subs.add_parser("evaluate")
    for name in ("subset", "predictions", "scorer", "python"):
        s.add_argument("--"+name, type=Path, required=True)
    s.add_argument("--cdm", action="store_true")
    s.set_defaults(func=evaluate)
    args = p.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
