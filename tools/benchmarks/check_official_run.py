"""Reject operationally failed official results without changing scores."""
import argparse
import json
from pathlib import Path


def check(path):
    summary_path = path if path.is_file() else path / "result/predictions_quick_match_run_summary.json"
    summary = json.loads(summary_path.read_text(encoding="utf-8-sig"))
    execution = summary["stage_execution"]
    tables = execution.get("metrics", {}).get("table", {}).get("TEDS", {})
    failures = {key: tables.get(key, 0) for key in
                ("timeout_case_count", "error_case_count", "exception_case_count")}
    if any(failures.values()):
        raise ValueError(f"TEDS 运行未通过：{failures}；保留原始结果，排查后重跑，不能引用该轮均分")
    return {"summary": str(summary_path), "teds_runtime_failures": failures,
            "matching_fallbacks": execution.get("page_match", {}).get("fallbacks", {})}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+")
    args = parser.parse_args()
    failed = False
    for path in args.runs:
        try:
            print(json.dumps(check(path), ensure_ascii=False))
        except (OSError, ValueError, KeyError) as error:
            failed = True
            print(json.dumps({"run": str(path), "error": str(error)}, ensure_ascii=False))
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
