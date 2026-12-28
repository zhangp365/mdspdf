"""从 GitHub Release 下载四平台产物，组装并通过 OIDC 提交到 npm 暂存或直接发布。"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import subprocess
import sys

from npm_pack import MAIN_PACKAGE_NAME, NPM_PLATFORMS, pack_npm_packages, verify_npm_packages
from platforms import ensure_utf8_stdio
from release import sha256_file
from release_version import version_from_tag

ROOT = Path(__file__).resolve().parents[1]
NPM_REGISTRY = "https://registry.npmjs.org/"


class NpmAuthenticationError(RuntimeError):
    """npm 未能通过 Trusted Publisher 或 token 认证。"""


@dataclass(frozen=True)
class ReleaseInfo:
    tag: str
    version: str
    is_prerelease: bool


def _run_gh(*args: str) -> str:
    return subprocess.check_output(
        ["gh", *args],
        text=True,
        encoding="utf-8",
        errors="replace",
    )


def resolve_release(repo: str, explicit_tag: str) -> ReleaseInfo:
    cleaned = explicit_tag.strip()
    if cleaned:
        version = version_from_tag(cleaned)
        tag = cleaned if cleaned.startswith("v") else f"v{version}"
        raw = _run_gh("release", "view", tag, "-R", repo, "--json", "tagName,isDraft,isPrerelease")
    else:
        raw = _run_gh("release", "view", "-R", repo, "--json", "tagName,isDraft,isPrerelease")
    data = json.loads(raw)
    if data.get("isDraft"):
        raise RuntimeError(f"Release {data.get('tagName')} 仍处于草稿状态，禁止发布到 npm")
    tag = data["tagName"]
    version = version_from_tag(tag)
    return ReleaseInfo(tag=tag, version=version, is_prerelease=bool(data.get("isPrerelease")))


def expected_platform_archives(version: str) -> list[str]:
    return [f"mdspdf-{version}-{spec.platform.triple}{spec.platform.package_ext}" for spec in NPM_PLATFORMS]


def download_release_archives(repo: str, tag: str, version: str, dist_dir: Path) -> None:
    dist_dir.mkdir(parents=True, exist_ok=True)
    patterns = ["SHA256SUMS", *expected_platform_archives(version)]
    cmd = ["gh", "release", "download", tag, "-R", repo, "-D", str(dist_dir), "--clobber"]
    for pattern in patterns:
        cmd.extend(["-p", pattern])
    subprocess.run(cmd, check=True)


def verify_downloaded_archives(dist_dir: Path, version: str) -> None:
    sums_path = dist_dir / "SHA256SUMS"
    if not sums_path.is_file():
        raise RuntimeError(f"缺少 SHA256SUMS 文件：{sums_path}")
    recorded: dict[str, str] = {}
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        if line.strip():
            digest, name = line.split("  ", 1)
            recorded[name] = digest
    for archive_name in expected_platform_archives(version):
        archive = dist_dir / archive_name
        if not archive.is_file():
            raise RuntimeError(f"缺少平台发行归档：{archive}")
        expected = recorded.get(archive_name)
        if not expected:
            raise RuntimeError(f"SHA256SUMS 缺少条目：{archive_name}")
        actual = sha256_file(archive)
        if actual != expected:
            raise RuntimeError(f"SHA-256 校验失败：{archive_name} ({actual} != {expected})")


def resolve_dist_tag(version: str, is_prerelease: bool, explicit_dist_tag: str) -> str:
    cleaned = explicit_dist_tag.strip()
    if cleaned:
        return cleaned
    if is_prerelease or "-" in version.partition("+")[0]:
        return "next"
    return "latest"


def publish_order() -> list[str]:
    return [spec.package_name for spec in NPM_PLATFORMS] + [MAIN_PACKAGE_NAME]


def is_version_published(package_name: str, version: str, registry: str = NPM_REGISTRY) -> bool:
    proc = subprocess.run(
        ["npm", "view", f"{package_name}@{version}", "version", f"--registry={registry}"],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return proc.returncode == 0 and proc.stdout.strip() == version


def run_npm_publish(cmd: list[str], pkg_dir: Path, pkg_name: str) -> None:
    proc = subprocess.run(
        cmd,
        cwd=pkg_dir,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if proc.stdout:
        print(proc.stdout, end="", flush=True)
    if proc.stderr:
        print(proc.stderr, end="", file=sys.stderr, flush=True)
    if proc.returncode != 0 and "ENEEDAUTH" in (proc.stdout + proc.stderr):
        raise NpmAuthenticationError(
            f"{pkg_name} 的 npm 认证失败（ENEEDAUTH）。\n"
            "请检查此包的 Trusted Publisher 状态；若 npm 显示 Status: Expired，"
            "必须删除过期连接并重新创建，重跑 CI 无法续期。"
            "新连接须在创建后 2 天内完成首次成功发布。\n"
            "全部 5 个 npm 包都需要分别配置 Trusted Publisher："
            "GitHub 仓库 zhangp365/mdspdf，Workflow filename 为 ci.yml，"
            "Environment 为 npm-release，并允许 npm stage publish。"
            "若仍绑定旧文件 publish-npm.yml，请删除旧连接并按当前配置重新创建。\n"
            "重建后可在 CI 的 Run workflow 中勾选 publish_npm_only，直接重试 NPM 暂存。\n"
            "配置步骤见 docs/npm发布.md；不要在 GitHub Actions 中运行交互式 npm login。"
        )
    proc.check_returncode()


def publish_packages(
    created: dict[str, Path],
    version: str,
    dist_tag: str,
    mode: str = "stage",
    dry_run: bool = False,
    registry: str = NPM_REGISTRY,
    provenance: bool = True,
) -> list[tuple[str, str]]:
    if mode not in ("stage", "direct"):
        raise RuntimeError(f"不支持的发布模式：{mode}")
    results: list[tuple[str, str]] = []
    for pkg_name in publish_order():
        pkg_dir = created[pkg_name]
        if is_version_published(pkg_name, version, registry=registry):
            print(f"SKIP {pkg_name}@{version} (already published)", flush=True)
            results.append((pkg_name, "skipped"))
            continue
        subcmd = ["stage", "publish"] if mode == "stage" else ["publish"]
        cmd = ["npm", *subcmd, "--access", "public", "--tag", dist_tag, f"--registry={registry}"]
        if provenance:
            cmd.append("--provenance")
        if dry_run:
            cmd.append("--dry-run")
        print(f"{mode.upper()} {pkg_name}@{version} (tag={dist_tag}, dry_run={dry_run})", flush=True)
        run_npm_publish(cmd, pkg_dir, pkg_name)
        status = "dry-run" if dry_run else ("staged" if mode == "stage" else "published")
        results.append((pkg_name, status))
    return results


def write_step_summary(
    release: ReleaseInfo,
    dist_tag: str,
    mode: str,
    results: list[tuple[str, str]],
) -> None:
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary_path:
        return
    lines = [
        f"## npm Publish `{release.version}` (from `{release.tag}`)",
        "",
        f"- Mode: `{mode}`",
        f"- Dist-tag: `{dist_tag}`",
        "",
        "| Package | Version | Status |",
        "| --- | --- | --- |",
        *[f"| `{name}` | `{release.version}` | `{status}` |" for name, status in results],
        "",
    ]
    if any(status == "staged" for _, status in results):
        lines.extend(
            [
                "> Next step: approve the staged versions on npmjs.com (approve the 4 platform packages first, then `@mdspdf/cli`).",
                "",
            ]
        )
    with Path(summary_path).open("a", encoding="utf-8", newline="\n") as stream:
        stream.write("\n".join(lines))


def main() -> None:
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""))
    parser.add_argument("--tag", default="")
    parser.add_argument("--dist-tag", default="")
    parser.add_argument("--mode", choices=("stage", "direct"), default="stage")
    parser.add_argument("--work-dir", type=Path, default=ROOT / "target/npm-publish")
    parser.add_argument("--repo-root", type=Path, default=ROOT)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--no-provenance", action="store_true")
    args = parser.parse_args()

    if not args.repo:
        raise RuntimeError("缺少仓库名 --repo 或 GITHUB_REPOSITORY")
    release = resolve_release(args.repo, args.tag)
    dist_tag = resolve_dist_tag(release.version, release.is_prerelease, args.dist_tag)
    dist_dir = args.work_dir.resolve() / "release-dist"
    npm_dir = args.work_dir.resolve() / "npm-dist"

    download_release_archives(args.repo, release.tag, release.version, dist_dir)
    verify_downloaded_archives(dist_dir, release.version)
    created = pack_npm_packages(dist_dir, npm_dir, repo_root=args.repo_root.resolve(), version=release.version)
    verify_npm_packages(npm_dir, release.version)
    results = publish_packages(
        created,
        release.version,
        dist_tag=dist_tag,
        mode=args.mode,
        dry_run=args.dry_run,
        provenance=not args.no_provenance,
    )
    write_step_summary(release, dist_tag, args.mode, results)
    print(
        "PASS:",
        json.dumps({"tag": release.tag, "version": release.version, "mode": args.mode, "results": results}, ensure_ascii=False),
    )


if __name__ == "__main__":
    try:
        main()
    except NpmAuthenticationError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        sys.exit(1)
