"""查找最近成功的 CI 产物并创建或更新 GitHub Release。"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from urllib.parse import quote

from platforms import ensure_utf8_stdio
from release import expected_release_assets, read_workspace_version, verify_release_bundle
from release_version import require_matching_version, version_from_tag

ROOT = Path(__file__).resolve().parents[1]
REQUIRED_ARTIFACTS = (
    "ci-reports-windows-x64",
    "ci-reports-linux-x64",
    "ci-reports-linux-arm64",
    "ci-reports-macos-arm64",
)
PUBLISHABLE_CI_EVENTS = ("push", "workflow_dispatch")
NON_PRODUCT_PREFIXES = (".github/", "xtask/", "docs/")


def gh_json(*args: str):
    out = subprocess.check_output(
        ["gh", *args],
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return json.loads(out)


def gh_api_optional(endpoint: str):
    proc = subprocess.run(
        ["gh", "api", endpoint],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if proc.returncode != 0:
        return None
    return json.loads(proc.stdout)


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
        if run.get("event") not in PUBLISHABLE_CI_EVENTS:
            raise RuntimeError(f"CI run {run_id} 不能用于发布（event={run.get('event')}）")
        if run.get("conclusion") != "success":
            raise RuntimeError(f"CI run {run_id} 未成功（conclusion={run.get('conclusion')}）")
        if not has_required_artifacts(repo, run_id):
            raise RuntimeError(f"CI run {run_id} 缺少三平台完整未过期产物：{REQUIRED_ARTIFACTS}")
        return run_id, run["head_sha"]

    runs = []
    for event in PUBLISHABLE_CI_EVENTS:
        payload = gh_json(
            "api",
            f"repos/{repo}/actions/workflows/{workflow}/runs?event={event}&status=success&per_page=20",
        )
        runs.extend(payload.get("workflow_runs", []))
    for run in sorted(runs, key=lambda run: (run["created_at"], int(run["id"])), reverse=True):
        if run.get("conclusion") != "success":
            continue
        run_id = int(run["id"])
        if has_required_artifacts(repo, run_id):
            return run_id, run["head_sha"]
    raise RuntimeError(f"未在工作流 {workflow} 中找到含三平台完整产物的成功运行")


def validate_tag(tag: str) -> str:
    cleaned = tag.strip()
    version_from_tag(cleaned)
    return cleaned


def collect_release_assets(dist_dir: Path, version: str, pdfium_version: str) -> list[Path]:
    verify_release_bundle(dist_dir, version, pdfium_version)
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


def remote_ref_object(repo: str, ref_path: str) -> dict | None:
    payload = gh_api_optional(f"repos/{repo}/git/ref/{quote(ref_path, safe='/')}")
    expected = f"refs/{ref_path}"
    if isinstance(payload, dict) and payload.get("ref") == expected:
        return payload
    if isinstance(payload, list):
        for item in payload:
            if isinstance(item, dict) and item.get("ref") == expected:
                return item
    return None


def commit_touches_workflows(repo: str, sha: str) -> bool:
    payload = gh_api_optional(f"repos/{repo}/commits/{sha}")
    if not isinstance(payload, dict):
        return False
    return any(
        item.get("filename", "").startswith(".github/workflows/")
        for item in payload.get("files", [])
    )


def default_fallback_ref() -> str:
    if os.environ.get("GITHUB_REF_TYPE") == "tag":
        return ""
    return os.environ.get("GITHUB_REF_NAME", "").strip()


def resolve_release_target(
    repo: str,
    tag: str,
    target_sha: str,
    draft: bool,
    fallback_ref: str | None,
) -> tuple[str | None, str | None]:
    if remote_ref_object(repo, f"tags/{tag}") is not None:
        return None, None
    if draft or not fallback_ref:
        return target_sha, None
    branch_ref = remote_ref_object(repo, f"heads/{fallback_ref}")
    if branch_ref is None:
        return target_sha, None
    branch_sha = branch_ref.get("object", {}).get("sha")
    if branch_sha == target_sha:
        return fallback_ref, None
    compare = gh_api_optional(f"repos/{repo}/compare/{target_sha}...{quote(fallback_ref, safe='/')}")
    if not isinstance(compare, dict) or compare.get("status") != "ahead":
        return target_sha, None
    changed = [item.get("filename", "") for item in compare.get("files", [])]
    if not changed or len(changed) >= 300:
        return target_sha, None
    touches_workflow = any(f.startswith(".github/workflows/") for f in changed) or commit_touches_workflows(
        repo, target_sha
    )
    if touches_workflow and all(f.startswith(NON_PRODUCT_PREFIXES) for f in changed):
        note = (
            f"Target commit {target_sha[:12]} has workflow changes without an existing ref; "
            f"creating tag {tag} on branch '{fallback_ref}' (no product source changes since CI commit)."
        )
        return fallback_ref, note
    return target_sha, None


def run_gh_release(cmd: list[str], tag: str, target_sha: str):
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if proc.stdout:
        print(proc.stdout, end="" if proc.stdout.endswith("\n") else "\n", flush=True)
    if proc.stderr:
        print(proc.stderr, end="" if proc.stderr.endswith("\n") else "\n", file=sys.stderr, flush=True)
    if proc.returncode == 0:
        return
    if "Resource not accessible by integration" in proc.stderr:
        raise RuntimeError(
            f"GitHub rejected release publication for {tag} (HTTP 403). "
            f"Target commit {target_sha[:12]} likely modifies .github/workflows/ without an existing ref; "
            f"push the tag first: git tag {tag} {target_sha} && git push origin {tag}"
        )
    raise RuntimeError(f"Command failed (rc={proc.returncode}): {' '.join(cmd)}")


def publish_github_release(
    repo: str,
    tag: str,
    version: str,
    target_sha: str,
    assets: list[Path],
    notes_file: Path,
    draft: bool,
    prerelease: bool,
    fallback_ref: str | None = None,
) -> dict:
    require_matching_version(tag, version)
    existing = find_existing_release(repo, tag)
    target, note = resolve_release_target(repo, tag, target_sha, draft, fallback_ref)
    if note:
        print(note, flush=True)
    asset_args = [str(p) for p in assets]
    title = f"mdspdf {version}"
    if existing is not None:
        subprocess.run(
            ["gh", "release", "upload", tag, *asset_args, "--clobber", "-R", repo],
            check=True,
        )
        edit_cmd = ["gh", "release", "edit", tag, "-R", repo]
        if target:
            edit_cmd.extend(["--target", target])
        edit_cmd.extend(
            [
                "--title",
                title,
                "--notes-file",
                str(notes_file),
                f"--draft={'true' if draft else 'false'}",
                f"--prerelease={'true' if prerelease else 'false'}",
            ]
        )
        run_gh_release(edit_cmd, tag, target_sha)
    else:
        create_cmd = ["gh", "release", "create", tag, *asset_args, "-R", repo]
        if target:
            create_cmd.extend(["--target", target])
        create_cmd.extend(["--title", title, "--notes-file", str(notes_file)])
        if draft:
            create_cmd.append("--draft")
        if prerelease:
            create_cmd.append("--prerelease")
        run_gh_release(create_cmd, tag, target_sha)
    updated = find_existing_release(repo, tag)
    if updated is None:
        raise RuntimeError(f"Release {tag} 发布后未在列表中找到")
    return updated


def write_step_summary(release_info: dict, assets: list[Path], run_id: str | None):
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    status = "Draft (publish in GitHub Releases page)" if release_info.get("draft") else "Published"
    lines = [
        f"## GitHub Release `{release_info.get('tag_name')}`",
        "",
        f"- Status: {status}",
        f"- URL: {release_info.get('html_url')}",
    ]
    if run_id:
        lines.append(f"- Source CI Run: `{run_id}`")
    lines.append(f"- Assets: {len(assets)}")
    lines.extend(["", "### Uploaded Assets", ""])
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


def cmd_publish(args):
    repo_root = args.repo_root.resolve() if args.repo_root else ROOT
    version = args.version or read_workspace_version(repo_root)
    lock_path = repo_root / "engines.lock"
    pdfium_version = json.loads(lock_path.read_text(encoding="utf-8"))["pdfium"]["version"]
    tag = validate_tag(args.tag or f"v{version}")
    require_matching_version(tag, version)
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
        fallback_ref=args.fallback_ref or None,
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
    p_pub.add_argument("--fallback-ref", default=default_fallback_ref())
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
