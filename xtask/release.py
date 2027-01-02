"""M3 发行打包、build-info、SHA256SUMS 与产物自检。"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import zipfile

from platforms import PLATFORMS, Platform, ensure_utf8_stdio, resolve_platform
from release_version import read_workspace_version

ROOT = Path(__file__).resolve().parents[1]
REQUIRED_FILES = ("README.md", "LICENSE", "LICENSE-MPL-2.0", "THIRD_PARTY_NOTICES.md")
DEFAULT_REPO_URL = "https://github.com/zhangp365/mdspdf"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def read_git_commit(repo_root: Path | None = None) -> str:
    root = repo_root or ROOT
    commit_file = root / "BUILD_COMMIT.txt"
    if commit_file.is_file():
        return commit_file.read_text(encoding="utf-8").strip()
    return subprocess.check_output(["git", "rev-parse", "--short=12", "HEAD"], cwd=root, text=True).strip()


def package_files(binary: Path, plat: Platform) -> list[tuple[str, Path, bool]]:
    return [
        (plat.executable, binary, True),
        ("README.md", ROOT / "README.md", False),
        ("LICENSE", ROOT / "LICENSE", False),
        ("LICENSE-MPL-2.0", ROOT / "LICENSE-MPL-2.0", False),
        ("THIRD_PARTY_NOTICES.md", ROOT / "assets/licenses/THIRD_PARTY_NOTICES.md", False),
    ]


def build_archive(binary: Path, plat: Platform, version: str, out_dir: Path) -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    archive = out_dir / f"mdspdf-{version}-{plat.triple}{plat.package_ext}"
    entries = package_files(binary, plat)
    if plat.package_ext == ".zip":
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for arcname, src, _ in entries:
                zf.write(src, arcname=arcname)
    else:
        with tarfile.open(archive, "w:gz") as tf:
            for arcname, src, is_exec in entries:
                info = tf.gettarinfo(str(src), arcname=arcname)
                info.uid = 0
                info.gid = 0
                info.uname = ""
                info.gname = ""
                info.mode = 0o755 if is_exec else 0o644
                with src.open("rb") as stream:
                    tf.addfile(info, stream)
    return archive


def detect_baseline(plat: Platform, lock: dict) -> dict:
    target_lock = lock["pdfium"]["targets"][plat.triple]
    if plat.is_windows:
        return {"crt": target_lock["crt"], "minimum_msvc": target_lock["minimum_msvc"]}
    if plat.is_linux:
        return {"glibc_max": target_lock["glibc_max"]}
    info = {"macos_minos": target_lock["macos_minos"]}
    if shutil.which("xcodebuild"):
        out = subprocess.check_output(["xcodebuild", "-version"], text=True, errors="replace")
        info["xcode"] = " / ".join(line.strip() for line in out.splitlines() if line.strip())
    return info


def write_build_info(binary: Path, archive: Path, plat: Platform, version: str, out_dir: Path) -> Path:
    lock_path = ROOT / "engines.lock"
    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    rustc = subprocess.check_output(["rustc", "-vV"], text=True).splitlines()[0] if shutil.which("rustc") else "unknown"
    payload = {
        "schema_version": 1,
        "version": version,
        "target": plat.triple,
        "git_commit": read_git_commit(),
        "rustc_version": rustc,
        "engines_lock_sha256": sha256_file(lock_path),
        "binary_name": plat.executable,
        "binary_bytes": binary.stat().st_size,
        "binary_sha256": sha256_file(binary),
        "archive": archive.name,
        "archive_bytes": archive.stat().st_size,
        "archive_sha256": sha256_file(archive),
        "baseline": detect_baseline(plat, lock),
    }
    info_path = out_dir / f"build-info-{plat.triple}.json"
    info_path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return info_path


def write_sha256sums(out_dir: Path) -> Path:
    targets = sorted(
        p for p in out_dir.iterdir()
        if p.is_file() and (p.name.endswith(".zip") or p.name.endswith(".tar.gz") or p.name.endswith(".tar.xz"))
    )
    lines = [f"{sha256_file(p)}  {p.name}\n" for p in targets]
    sums_path = out_dir / "SHA256SUMS"
    sums_path.write_text("".join(lines), encoding="utf-8", newline="\n")
    return sums_path


def verify_checksums_and_build_info(out_dir: Path):
    sums_path = out_dir / "SHA256SUMS"
    if not sums_path.is_file():
        raise RuntimeError(f"缺少校验和文件：{sums_path}")
    recorded = {}
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        digest, name = line.split("  ", 1)
        target = out_dir / name
        if not target.is_file() or sha256_file(target) != digest:
            raise RuntimeError(f"SHA256SUMS 校验失败：{name}")
        recorded[name] = digest
    for info_path in sorted(out_dir.glob("build-info-*.json")):
        info = json.loads(info_path.read_text(encoding="utf-8"))
        name = info["archive"]
        if recorded.get(name) != info["archive_sha256"]:
            raise RuntimeError(f"build-info 与 SHA256SUMS 不一致：{info_path.name}")
    return recorded


def verify_archive(archive: Path, plat: Platform, version: str, run_binary: bool):
    with tempfile.TemporaryDirectory(prefix="mdspdf-release-check-") as tmp:
        dest = Path(tmp)
        if archive.name.endswith(".zip"):
            with zipfile.ZipFile(archive) as zf:
                zf.extractall(dest)
        else:
            with tarfile.open(archive) as tf:
                members = {m.name: m for m in tf.getmembers()}
                exe_member = members.get(plat.executable)
                if exe_member is None or not (exe_member.mode & 0o111):
                    raise RuntimeError(f"tar 归档缺少可执行位：{exe_member and oct(exe_member.mode)}")
                tf.extractall(dest)
        for req in (*REQUIRED_FILES, plat.executable):
            if not (dest / req).is_file():
                raise RuntimeError(f"发行包缺少必需文件：{req}")
        exe = dest / plat.executable
        if not plat.is_windows and os.name != "nt":
            mode = stat.S_IMODE(exe.stat().st_mode)
            if not (mode & stat.S_IXUSR):
                raise RuntimeError(f"发行包可执行位丢失：{oct(mode)}")
        if run_binary:
            out = subprocess.check_output(
                [str(exe), "--version"],
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=30,
            )
            if f"mdspdf {version} ({plat.triple}," not in out:
                raise RuntimeError(f"发行包 --version 输出不符：{out}")


def expected_release_assets(version: str, pdfium_version: str) -> tuple[list[str], list[str]]:
    archives = [f"mdspdf-{version}-{plat.triple}{plat.package_ext}" for plat in PLATFORMS.values()]
    archives.extend([f"mdspdf-{version}-source.tar.gz", f"pdfium-{pdfium_version}-source.tar.xz"])
    metadata = [f"build-info-{triple}.json" for triple in PLATFORMS] + ["SHA256SUMS"]
    return sorted(archives), sorted(archives + metadata)


def verify_release_bundle(out_dir: Path, version: str, pdfium_version: str) -> dict[str, str]:
    expected_archives, expected_all = expected_release_assets(version, pdfium_version)
    missing = [name for name in expected_all if not (out_dir / name).is_file()]
    if missing:
        raise RuntimeError(f"发行目录缺少必需资产：{missing}")
    for triple, plat in PLATFORMS.items():
        info = json.loads((out_dir / f"build-info-{triple}.json").read_text(encoding="utf-8"))
        if (info["version"] != version or info["target"] != triple
                or info["archive"] != f"mdspdf-{version}-{triple}{plat.package_ext}"):
            raise RuntimeError(f"build-info 版本、平台或包名不一致：{triple}")
    recorded = verify_checksums_and_build_info(out_dir)
    missing_sums = [name for name in expected_archives if name not in recorded]
    if missing_sums:
        raise RuntimeError(f"SHA256SUMS 缺少归档摘要：{missing_sums}")
    return recorded


def resolve_repo_url() -> str:
    repo = os.environ.get("GITHUB_REPOSITORY", "").strip()
    if not repo:
        return DEFAULT_REPO_URL
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com").rstrip("/")
    return f"{server}/{repo}"


def extract_changelog_section(version: str, repo_root: Path | None = None) -> str | None:
    changelog_path = (repo_root or ROOT) / "CHANGELOG.md"
    if not changelog_path.is_file():
        return None
    heading_re = re.compile(
        rf"^##\s+\[?v?{re.escape(version)}(?![0-9A-Za-z._+-])(?:\](?:\([^)]*\))?)?(?:\s|$)"
    )
    collected: list[str] = []
    capturing = False
    in_fence = False
    for line in changelog_path.read_text(encoding="utf-8").splitlines():
        if line.lstrip().startswith("```"):
            in_fence = not in_fence
        if not in_fence and not capturing and heading_re.match(line):
            capturing = True
            continue
        if capturing:
            if not in_fence and re.match(r"^#{1,2}\s+", line):
                break
            collected.append(line)
    body = "\n".join(collected).strip()
    return body or None


def write_release_notes(
    out_dir: Path,
    version: str,
    pdfium_version: str,
    notes_path: Path,
    repo_root: Path | None = None,
):
    root = repo_root or ROOT
    commit = read_git_commit(root)
    rows = []
    for triple in PLATFORMS:
        info = json.loads((out_dir / f"build-info-{triple}.json").read_text(encoding="utf-8"))
        rows.append(
            f"| `{triple}` | `{info['archive']}` | {info['binary_bytes']:,} B | `{info['archive_sha256'][:16]}...` |"
        )
    lines = [
        f"Built from commit `{commit}` as self-contained static single-file binaries with embedded qpdf, PDFium, and opendataloader-rs.",
        "",
    ]
    changelog = extract_changelog_section(version, root)
    if changelog:
        repo_url = resolve_repo_url()
        changelog_links = f"[CHANGELOG.md]({repo_url}/blob/v{version}/CHANGELOG.md)"
        if (root / "CHANGELOG_ZH.md").is_file():
            changelog_links += f" | [Chinese (CHANGELOG_ZH.md)]({repo_url}/blob/v{version}/CHANGELOG_ZH.md)"
        lines.extend([
            "## What's Changed",
            "",
            changelog,
            "",
            f"Full changelog: {changelog_links}",
            "",
        ])
    lines.extend([
        "## Supported Platforms & Signing Notes",
        "",
        "- **Windows x64** (`x86_64-pc-windows-msvc`): Windows 10/11 x64, statically linked `/MT` CRT. Binaries are currently unsigned; verify `SHA256SUMS` after download.",
        "- **Linux x86_64** (`x86_64-unknown-linux-gnu`): glibc >= 2.35 (Ubuntu 22.04+ and compatible distros). Verify `SHA256SUMS` after download.",
        "- **Linux arm64** (`aarch64-unknown-linux-gnu`): glibc >= 2.35 (Ubuntu 22.04+ and compatible ARM64 distros). Verify `SHA256SUMS` after download.",
        "- **macOS arm64** (`aarch64-apple-darwin`): Apple Silicon, macOS >= 12.0, ad-hoc signed by the linker (not notarized). Download via `curl -LO` and verify `SHA256SUMS`; if downloaded in a browser and blocked by Gatekeeper, run `xattr -d com.apple.quarantine mdspdf`.",
        "- **Pandoc (optional external dependency)**: Required only for document format conversions and PDF-to-DOCX (Pandoc >= 3.10). Pure PDF operations run standalone without Pandoc.",
        "",
        "## Binary Archives",
        "",
        "| Target | Archive | Binary Size | SHA-256 Prefix |",
        "| --- | --- | ---: | --- |",
        *rows,
        "",
        "## Source Archives & Verification",
        "",
        f"- Main source archive (includes `cargo vendor` and qpdf/zlib/libjpeg-turbo sources): `mdspdf-{version}-source.tar.gz`",
        f"- PDFium source archive: `pdfium-{pdfium_version}-source.tar.xz`",
        "- Checksums: `SHA256SUMS` (`sha256sum -c SHA256SUMS` on Linux, `shasum -a 256 -c SHA256SUMS` on macOS, or `Get-FileHash` in PowerShell)",
        "",
    ])
    notes_path.parent.mkdir(parents=True, exist_ok=True)
    notes_path.write_text("\n".join(lines), encoding="utf-8", newline="\n")


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--target", help="目标三元组，默认当前宿主平台")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--repo-root", type=Path, help="读取 Cargo.toml / engines.lock / git commit 的源码根目录")
    parser.add_argument("--check", action="store_true", help="解包并验证产物、可执行位、版本和校验和")
    parser.add_argument("--checksums-only", action="store_true", help="只重建并核对输出目录的 SHA256SUMS 与 build-info")
    parser.add_argument("--verify-release-bundle", action="store_true", help="核对三平台包、源码包、build-info 与 SHA256SUMS 共 9 项完整发行资产")
    parser.add_argument("--write-notes", type=Path, help="写入英文 GitHub Release 说明 Markdown")
    args = parser.parse_args()

    out_dir = args.output_dir.resolve()
    repo_root = args.repo_root.resolve() if args.repo_root else ROOT
    version = read_workspace_version(repo_root)
    pdfium_version = json.loads((repo_root / "engines.lock").read_text(encoding="utf-8"))["pdfium"]["version"]
    if args.checksums_only:
        write_sha256sums(out_dir)
        recorded = (
            verify_release_bundle(out_dir, version, pdfium_version)
            if args.verify_release_bundle
            else verify_checksums_and_build_info(out_dir)
        )
        if args.write_notes:
            write_release_notes(out_dir, version, pdfium_version, args.write_notes.resolve(), repo_root=repo_root)
        print("PASS:", json.dumps({"checksums": recorded}, ensure_ascii=False))
        return

    if args.binary is None:
        raise RuntimeError("请提供 --binary 或使用 --checksums-only")
    plat = resolve_platform(args.target)
    binary = args.binary.resolve()
    archive = build_archive(binary, plat, version, out_dir)
    info_path = write_build_info(binary, archive, plat, version, out_dir)
    write_sha256sums(out_dir)
    if args.check:
        verify_checksums_and_build_info(out_dir)
        verify_archive(archive, plat, version, run_binary=(args.target is None))
    print(
        "PASS:",
        json.dumps(
            {
                "archive": str(archive),
                "build_info": str(info_path),
                "sha256": sha256_file(archive),
            },
            ensure_ascii=False,
        ),
    )


if __name__ == "__main__":
    main()
