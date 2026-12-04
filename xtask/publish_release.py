"""查找最近成功的 CI 产物并创建或更新 GitHub Release。"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess

from platforms import ensure_utf8_stdio
from release import expected_release_assets, read_workspace_version

ROOT = Path(__file__).resolve().parents[1]
REQUIRED_ARTIFACTS = (
    "ci-reports-windows-x64",
    "ci-reports-linux-x64",
    "ci-reports-macos-arm64",
)
TAG_PATTERN = re.compile(r"^v?[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$")


def gh_json(*args: str):
    out = subprocess.check_output(
        ["gh", *args],
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return json.loads(out)


def has_required_artifacts(repo: str, run_id: int) -> bool:
    payload = gh_json("api", f"repos/{repo}/actions/runs/{run_id}/artifacts?per_page=100")
    active = {
        item["name"]
        for item in payload.get("artifacts", [])
        if not item.get("expired", False)
    }
    return all(name in active for name in REQUIRED_ARTIFACTS)


def resolve_ci_run(repo: str, workflow: str, explicit_run_id: str | None) -> tuple[int, str]:
    if explicit_run_id:
        run_id = int(explicit_run_id)
        run = gh_json("api", f"repos/{repo}/actions/runs/{run_id}")
        if run.get("conclusion") != "success":
            raise RuntimeError(f"CI run {run_id} 未成功（conclusion={run.get('conclusion')}）")
        if not has_required_artifacts(repo, run_id):
            raise RuntimeError(f"CI run {run_id} 缺少三平台完整未过期产物：{REQUIRED_ARTIFACTS}")
        return run_id, run["head_sha"]

    payload = gh_json(
        "api",
        f"repos/{repo}/actions/workflows/{workflow}/runs?status=success&per_page=20",
    )
    for run in payload.get("workflow_runs", []):
        if run.get("conclusion") != "success":
            continue
        run_id = int(run["id"])
        if has_required_artifacts(repo, run_id):
            return run_id, run["head_sha"]
    raise RuntimeError(f"未在工作流 {workflow} 中找到含三平台完整产物的成功运行")


def validate_tag(tag: str) -> str:
    cleaned = tag.strip()
    if not TAG_PATTERN.match(cleaned):
        raise RuntimeError(f"非法 Release tag：{cleaned}")
    return cleaned


def collect_release_assets(dist_dir: Path, version: str, pdfium_version: str) -> list[Path]:
    _, expected_all = expected_release_assets(version, pdfium_version)
    assets = [dist_dir / name for name in expected_all]
    missing = [p.name for p in assets if not p.is_file()]
    if missing:
        raise RuntimeError(f"发行目录缺少必需资产：{missing}")
    return assets


def find_existing_release(repo: str, tag: str) -> dict | None:
    releases = gh_json("api", f"repos/{repo}/releases?per_page=100")
    for rel in releases:
        if rel.get("tag_name") == tag:
            return rel
    return None


def publish_github_release(
    repo: str,
    tag: str,
    version: str,
    target_sha: str,
    assets: list[Path],
    notes_file: Path,
    draft: bool,
    prerelease: bool,
) -> dict:
    existing = find_existing_release(repo, tag)
    asset_args = [str(p) for p in assets]
    title = f"mdspdf {version}"
    if existing is not None:
        subprocess.run(
            ["gh", "release", "upload", tag, *asset_args, "--clobber", "-R", repo],
            check=True,
        )
        edit_cmd = [
            "gh",
            "release",
            "edit",
            tag,
            "-R",
            repo,
            "--target",
            target_sha,
            "--title",
            title,
            "--notes-file",
            str(notes_file),
            f"--draft={'true' if draft else 'false'}",
            f"--prerelease={'true' if prerelease else 'false'}",
        ]
        subprocess.run(edit_cmd, check=True)
    else:
        create_cmd = [
            "gh",
            "release",
            "create",
            tag,
            *asset_args,
            "-R",
            repo,
            "--target",
            target_sha,
            "--title",
            title,
            "--notes-file",
            str(notes_file),
        ]
        if draft:
            create_cmd.append("--draft")
        if prerelease:
            create_cmd.append("--prerelease")
        subprocess.run(create_cmd, check=True)
    updated = find_existing_release(repo, tag)
    if updated is None:
        raise RuntimeError(f"Release {tag} 发布后未在列表中找到")
    return updated


def write_step_summary(release_info: dict, assets: list[Path], run_id: str | None):
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    status = "Draft（草稿，需在 Releases 页点击 Publish release）" if release_info.get("draft") else "已正式发布"
    lines = [
        f"## GitHub Release `{release_info.get('tag_name')}`",
        "",
        f"- 状态：{status}",
        f"- 链接：{release_info.get('html_url')}",
    ]
    if run_id:
        lines.append(f"- 来源 CI Run：`{run_id}`")
    lines.append(f"- 资产数量：{len(assets)}")
    lines.extend(["", "### 资产清单", ""])
    lines.extend(f"- `{p.name}` ({p.stat().st_size:,} B)" for p in assets)
    with Path(summary_path).open("a", encoding="utf-8", newline="\n") as stream:
        stream.write("\n".join(lines) + "\n")


def cmd_find_ci_run(args):
    run_id, head_sha = resolve_ci_run(args.repo, args.workflow, args.run_id or None)
    github_output = os.environ.get("GITHUB_OUTPUT")
    if github_output:
        with Path(github_output).open("a", encoding="utf-8", newline="\n") as stream:
            stream.write(f"run_id={run_id}\nhead_sha={head_sha}\n")
    print(json.dumps({"run_id": run_id, "head_sha": head_sha}, ensure_ascii=False))


def read_version_from_root(repo_root: Path) -> str:
    text = (repo_root / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'(?m)^version\s*=\s*"([^"]+)"\s*$', text)
    if not match:
        raise RuntimeError(f"无法在 {repo_root / 'Cargo.toml'} 读取版本号")
    return match.group(1)


def cmd_publish(args):
    repo_root = args.repo_root.resolve() if args.repo_root else ROOT
    version = args.version or (
        read_version_from_root(repo_root) if args.repo_root else read_workspace_version()
    )
    lock_path = repo_root / "engines.lock"
    pdfium_version = json.loads(lock_path.read_text(encoding="utf-8"))["pdfium"]["version"]
    tag = validate_tag(args.tag or f"v{version}")
    assets = collect_release_assets(args.dist_dir.resolve(), version, pdfium_version)
    info = publish_github_release(
        repo=args.repo,
        tag=tag,
        version=version,
        target_sha=args.target_sha,
        assets=assets,
        notes_file=args.notes.resolve(),
        draft=args.draft,
        prerelease=args.prerelease,
    )
    write_step_summary(info, assets, args.source_run_id)
    print(
        "PASS:",
        json.dumps(
            {"tag": info.get("tag_name"), "draft": info.get("draft"), "url": info.get("html_url")},
            ensure_ascii=False,
        ),
    )


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_find = sub.add_parser("find-ci-run", help="查找最近含三平台完整产物的成功 CI run")
    p_find.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""))
    p_find.add_argument("--workflow", default="ci.yml")
    p_find.add_argument("--run-id", default="")

    p_pub = sub.add_parser("publish", help="创建或更新 GitHub Release")
    p_pub.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""))
    p_pub.add_argument("--dist-dir", type=Path, required=True)
    p_pub.add_argument("--notes", type=Path, required=True)
    p_pub.add_argument("--target-sha", required=True)
    p_pub.add_argument("--tag", default="")
    p_pub.add_argument("--version", default="")
    p_pub.add_argument("--repo-root", type=Path)
    p_pub.add_argument("--source-run-id", default="")
    p_pub.add_argument("--draft", action="store_true")
    p_pub.add_argument("--prerelease", action="store_true")

    args = parser.parse_args()
    if not args.repo:
        raise RuntimeError("缺少仓库名 --repo 或 GITHUB_REPOSITORY")
    if args.command == "find-ci-run":
        cmd_find_ci_run(args)
    else:
        cmd_publish(args)


if __name__ == "__main__":
    main()
