"""统一 tag、构建版本与 CI 发行产物版本（兼容 Python 3.10）。"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess

from platforms import PLATFORMS, ensure_utf8_stdio

ROOT = Path(__file__).resolve().parents[1]
_NUMBER = r"(?:0|[1-9][0-9]*)"
_PRE_ID = rf"(?:{_NUMBER}|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
TAG_PATTERN = re.compile(
    rf"v?(?P<version>{_NUMBER}\.{_NUMBER}\.{_NUMBER}"
    rf"(?:-{_PRE_ID}(?:\.{_PRE_ID})*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?)"
)


def version_from_tag(tag: str) -> str:
    match = TAG_PATTERN.fullmatch(tag.strip())
    if match is None:
        raise RuntimeError(f"非法 Release tag：{tag}；请使用 v0.9.1 或 0.9.1 等版本号")
    return match.group("version")


def _section(text: str, name: str) -> re.Match:
    match = re.search(rf"(?ms)^\[{re.escape(name)}\][^\n]*\n(?P<body>.*?)(?=^\[|\Z)", text)
    if match is None:
        raise RuntimeError(f"Cargo.toml 缺少 [{name}]")
    return match


def read_workspace_version(repo_root: Path | None = None, revision: str | None = None) -> str:
    root = repo_root or ROOT
    if revision is None:
        text = (root / "Cargo.toml").read_text(encoding="utf-8")
    else:
        text = subprocess.check_output(
            ["git", "show", f"{revision}:Cargo.toml"], cwd=root, text=True, encoding="utf-8"
        )
    section = _section(text, "workspace.package")
    match = re.search(r'(?m)^version\s*=\s*"([^"]+)"', section.group("body"))
    if match is None:
        raise RuntimeError(f"无法在 {root / 'Cargo.toml'} 读取 workspace 版本号")
    return match.group(1)


def should_release(repo_root: Path, before: str, version: str) -> bool:
    """比较整个 push 前后的版本；已存在的版本 tag 不重复构建或发布。"""
    if not before or before == "0" * 40:
        print("Skip automatic release: no previous push commit")
        return False
    if re.fullmatch(r"[0-9a-fA-F]{40}", before) is None:
        raise RuntimeError(f"非法 push 前置提交：{before}")
    previous = read_workspace_version(repo_root, revision=before)
    if previous == version:
        print(f"Skip automatic release: workspace version is still {version}")
        return False
    tag = f"v{version}"
    result = subprocess.run(
        ["git", "show-ref", "--verify", "--quiet", f"refs/tags/{tag}"], cwd=repo_root
    )
    if result.returncode == 0:
        print(f"Skip automatic release: tag {tag} already exists")
        return False
    if result.returncode != 1:
        raise RuntimeError(f"无法检查已有 Release tag：{tag}")
    print(f"Workspace version changed: {previous} -> {version}")
    return True


def set_workspace_version(repo_root: Path, version: str):
    """只同步继承 workspace 版本的本地包，保留上游 port 与第三方依赖版本。"""
    if version_from_tag(version) != version:
        raise RuntimeError(f"Cargo 版本号不能带 v 前缀：{version}")
    manifest = repo_root / "Cargo.toml"
    text = manifest.read_text(encoding="utf-8")
    workspace = _section(text, "workspace").group("body")
    members = re.search(r"(?ms)^members\s*=\s*\[(.*?)\]", workspace)
    if members is None:
        raise RuntimeError("Cargo.toml 缺少 workspace members")
    names = set()
    for pattern in re.findall(r'"([^"]+)"', members.group(1)):
        for member in repo_root.glob(pattern):
            package = _section((member / "Cargo.toml").read_text(encoding="utf-8"), "package").group("body")
            if re.search(r"(?m)^version\.workspace\s*=\s*true\s*$", package):
                names.add(re.search(r'(?m)^name\s*=\s*"([^"]+)"', package).group(1))
    if not names:
        raise RuntimeError("没有找到继承 workspace 版本的包")
    section = _section(text, "workspace.package")
    body, count = re.subn(r'(?m)^(version\s*=\s*)"[^"]+"', rf'\g<1>"{version}"', section.group("body"))
    if count != 1:
        raise RuntimeError("workspace.package.version 应恰好出现一次")
    updated_manifest = text[:section.start("body")] + body + text[section.end("body"):]

    lock_path = repo_root / "Cargo.lock"
    blocks = re.split(r"(?m)(?=^\[\[package\]\]\s*$)", lock_path.read_text(encoding="utf-8"))
    found = set()
    for i, block in enumerate(blocks):
        name = re.search(r'(?m)^name\s*=\s*"([^"]+)"', block)
        if name is None or name.group(1) not in names or re.search(r"(?m)^source\s*=", block):
            continue
        blocks[i], count = re.subn(r'(?m)^(version\s*=\s*)"[^"]+"', rf'\g<1>"{version}"', block, count=1)
        if count != 1 or name.group(1) in found:
            raise RuntimeError(f"Cargo.lock 本地包记录不唯一：{name.group(1)}")
        found.add(name.group(1))
    if found != names:
        raise RuntimeError(f"Cargo.lock 缺少本地包：{sorted(names - found)}")
    if updated_manifest != text:
        manifest.write_text(updated_manifest, encoding="utf-8", newline="\n")
    updated_lock = "".join(blocks)
    if updated_lock != lock_path.read_text(encoding="utf-8"):
        lock_path.write_text(updated_lock, encoding="utf-8", newline="\n")


def read_artifact_version(dist_dir: Path) -> str:
    versions = set()
    for triple in PLATFORMS:
        paths = list(dist_dir.rglob(f"build-info-{triple}.json"))
        if len(paths) != 1:
            raise RuntimeError(f"CI 产物应恰好包含一份 build-info-{triple}.json")
        info = json.loads(paths[0].read_text(encoding="utf-8"))
        version = info["version"]
        expected_archive = f"mdspdf-{version}-{triple}{PLATFORMS[triple].package_ext}"
        if info["target"] != triple or info["archive"] != expected_archive:
            raise RuntimeError(f"CI 产物元数据与版本不一致：{paths[0]}")
        versions.add(version)
    if len(versions) != 1:
        raise RuntimeError(f"三平台 CI 产物版本不一致：{sorted(versions)}")
    return versions.pop()


def require_matching_version(tag: str, version: str):
    if version_from_tag(tag) != version:
        raise RuntimeError(
            f"Release tag {tag} 与构建版本 {version} 不一致；"
            f"请使用该 tag 重新运行 CI 构建，不能直接修改旧产物的版本号"
        )


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=ROOT)
    parser.add_argument("--tag", default=os.environ.get("MDSPDF_RELEASE_TAG", ""))
    parser.add_argument("--from-artifacts", type=Path, help="复用 CI 时以三平台 build-info 的版本为准")
    parser.add_argument("--check-release", action="store_true", help="检测 Cargo 版本变化，输出自动发布条件")
    parser.add_argument("--before", default="", help="本次 push 之前的提交 SHA；需包含历史与 tag 的 checkout")
    args = parser.parse_args()
    tag = args.tag.strip()
    if args.check_release and (tag or args.from_artifacts):
        parser.error("--check-release 只允许使用 Cargo.toml 中的版本")
    if args.from_artifacts:
        version = read_artifact_version(args.from_artifacts)
        if tag:
            require_matching_version(tag, version)
    else:
        version = version_from_tag(tag) if tag else read_workspace_version(args.repo_root)
    set_workspace_version(args.repo_root, version)
    tag = tag or f"v{version}"
    outputs = f"version={version}\ntag={tag}\n"
    if args.check_release:
        release = should_release(args.repo_root, args.before, version)
        prerelease = "-" in version.partition("+")[0]
        outputs += f"should_release={str(release).lower()}\nprerelease={str(prerelease).lower()}\n"
    if os.environ.get("GITHUB_OUTPUT"):
        with Path(os.environ["GITHUB_OUTPUT"]).open("a", encoding="utf-8", newline="\n") as stream:
            stream.write(outputs)
    print(f"Release version: {version} (tag: {tag})")


if __name__ == "__main__":
    main()
