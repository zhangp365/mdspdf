"""Alternate binaries on identical PDFs; preserve every run and decoded asset hash."""
import argparse
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import time


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def assets(directory):
    from PIL import Image
    result = {}
    if directory.exists():
        for path in sorted(directory.iterdir()):
            with Image.open(path) as im:
                im.load()
                result[path.name] = {"bytes": path.stat().st_size, "size": im.size,
                    "mode": im.mode, "pixels_sha256": hashlib.sha256(im.tobytes()).hexdigest()}
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", action="append", nargs=2, metavar=("LABEL", "EXE"), required=True)
    p.add_argument("--pdf", action="append", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--rounds", type=int, default=7)
    p.add_argument("--sample-memory", action="store_true", help="separate RSS sampling run; requires psutil")
    args = p.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    binaries = [(label, Path(exe).resolve()) for label, exe in args.binary]
    records = []
    for pdf in args.pdf:
        for round in range(args.rounds):
            order = binaries[round % len(binaries):] + binaries[:round % len(binaries)]
            for label, exe in order:
                folder = args.output / pdf.stem / f"{label}-{round}"
                folder.mkdir(parents=True, exist_ok=True)
                dest = folder / "result.md"
                started = time.perf_counter()
                command = [str(exe), "convert", str(pdf.resolve()), "-t", "gfm", "-o", str(dest), "--force", "--json"]
                peak_rss = None
                if args.sample_memory:
                    import psutil
                    peak_rss = 0
                    with subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
                        observed = psutil.Process(proc.pid)
                        while True:
                            try:
                                processes = [observed] + observed.children(recursive=True)
                                rss = 0
                                for process in processes:
                                    try:
                                        rss += process.memory_info().rss
                                    except psutil.NoSuchProcess:
                                        pass
                                peak_rss = max(peak_rss, rss)
                            except psutil.NoSuchProcess:
                                pass
                            try:
                                stdout, stderr = proc.communicate(timeout=0.02)
                                break
                            except subprocess.TimeoutExpired:
                                if time.perf_counter() - started > 120:
                                    try:
                                        for child in observed.children(recursive=True):
                                            try:
                                                child.kill()
                                            except psutil.NoSuchProcess:
                                                pass
                                    except psutil.NoSuchProcess:
                                        pass
                                    proc.kill()
                                    proc.communicate()
                                    raise
                        run = subprocess.CompletedProcess(command, proc.returncode, stdout, stderr)
                else:
                    run = subprocess.run(command, capture_output=True, timeout=120)
                elapsed = time.perf_counter() - started
                if run.returncode:
                    raise RuntimeError(run.stderr.decode("utf8", errors="replace"))
                row = {"pdf": str(pdf), "binary": label, "round": round, "seconds": elapsed,
                       "sampled_process_tree_peak_rss": peak_rss, "assets": assets(folder / "result_assets")}
                records.append(row)
                print(f"{pdf.name} {label} round={round} seconds={elapsed:.4f} images={len(row['assets'])}", flush=True)
    summary = []
    for pdf in args.pdf:
        for label, _ in binaries:
            group = [r for r in records if r["pdf"] == str(pdf) and r["binary"] == label]
            times = [r["seconds"] for r in group[1:]] or [group[0]["seconds"]]
            summary.append({"pdf": str(pdf), "binary": label, "first_seconds": group[0]["seconds"],
                "median_seconds": statistics.median(times), "max_seconds": max(times),
                "asset_bytes": sum(a["bytes"] for a in group[0]["assets"].values())})
    output = {"binaries": {label: digest(exe) for label, exe in binaries},
              "inputs": {str(pdf): digest(pdf) for pdf in args.pdf}, "memory_sampling": args.sample_memory,
              "summary": summary, "runs": records}
    (args.output / "timing.json").write_text(json.dumps(output, ensure_ascii=False, indent=2), encoding="utf8")
    print(json.dumps(summary, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
