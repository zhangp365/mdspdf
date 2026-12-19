"""M3 GPLv3 对应源码包（主源码包 + PDFium 对应源码包）与断网重建验证。"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import time
import urllib.request

from platforms import ensure_utf8_stdio
from release import read_git_commit, read_workspace_version, sha256_file, write_sha256sums
from release_version import set_workspace_version

ROOT = Path(__file__).resolve().parents[1]


def fetch_cached(url: str, expected_sha256: str | None, cache: Path, filename: str | None = None) -> Path:
    cache.mkdir(parents=True, exist_ok=True)
    name = filename or url.rsplit("/", 1)[1]
    dest = cache / name
    if dest.exists():
        if not expected_sha256 or sha256_file(dest) == expected_sha256:
            return dest
        dest.unlink(missing_ok=True)
    print(f"下载源码归档：{name}", flush=True)
    part = dest.with_suffix(dest.suffix + ".part")
    last_err = None
    for attempt in range(3):
        try:
            urllib.request.urlretrieve(url, part)
            if expected_sha256:
                actual = sha256_file(part)
                if actual != expected_sha256:
                    size = part.stat().st_size
                    raise RuntimeError(
                        f"{dest} SHA-256 不匹配：期望 {expected_sha256}，实际 {actual}（{size} bytes）"
                    )
            part.replace(dest)
            last_err = None
            break
        except (OSError, RuntimeError) as err:
            last_err = err
            part.unlink(missing_ok=True)
            if attempt < 2:
                time.sleep(2 * (attempt + 1))
    if last_err is not None:
        raise last_err
    return dest


def write_offline_cargo_config(repo_dir: Path, vendor_toml: str):
    config_path = repo_dir / ".cargo/config.toml"
    existing = config_path.read_text(encoding="utf-8")
    merged = existing.rstrip() + "\n\n" + vendor_toml.strip() + "\n"
    config_path.write_text(merged, encoding="utf-8", newline="\n")


def build_main_source_bundle(out_dir: Path, repo_root: Path | None = None) -> Path:
    root = repo_root or ROOT
    version = read_workspace_version(root)
    commit = read_git_commit(root)
    lock = json.loads((root / "engines.lock").read_text(encoding="utf-8"))
    cache = root / "target/downloads"
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle_name = f"mdspdf-{version}-source"
    archive = out_dir / f"{bundle_name}.tar.gz"

    with tempfile.TemporaryDirectory(prefix="mdspdf-src-bundle-") as tmp:
        stage_root = Path(tmp) / bundle_name
        stage_root.mkdir()
        git_tar = Path(tmp) / "git-tree.tar"
        subprocess.run(["git", "archive", "--format=tar", "-o", str(git_tar), "HEAD"], cwd=root, check=True)
        with tarfile.open(git_tar) as tf:
            tf.extractall(stage_root)
        set_workspace_version(stage_root, version)
        (stage_root / "BUILD_COMMIT.txt").write_text(f"{commit}\n", encoding="utf-8", newline="\n")

        vendor_cfg = subprocess.check_output(
            ["cargo", "vendor", "--locked", str(stage_root / "vendor")],
            cwd=stage_root,
            text=True,
        )
        normalized_cfg = vendor_cfg.replace(str(stage_root / "vendor").replace("\\", "/"), "vendor")
        normalized_cfg = normalized_cfg.replace(str(stage_root / "vendor"), "vendor")
        write_offline_cargo_config(stage_root, normalized_cfg)

        vendor_src = stage_root / "vendor-sources"
        vendor_src.mkdir()
        for name in ("qpdf", "zlib", "jpeg"):
            dep = lock[name]
            tarball = fetch_cached(dep["url"], dep["sha256"], cache)
            shutil.copy2(tarball, vendor_src / tarball.name)

        with tarfile.open(archive, "w:gz") as tf:
            tf.add(stage_root, arcname=bundle_name)

    write_sha256sums(out_dir)
    print(f"PASS: 主对应源码包 -> {archive} ({archive.stat().st_size} bytes)")
    return archive


def collect_args_gn(pdfium: dict, cache: Path, args_dir: Path, args_gn_dir: Path | None) -> dict[str, str]:
    args_hashes = {}
    for triple, target_meta in pdfium["targets"].items():
        content = None
        if args_gn_dir is not None:
            candidate = args_gn_dir / f"{triple}.args.gn"
            if candidate.is_file():
                content = candidate.read_bytes()
        if content is None:
            tgz = cache / target_meta["url"].rsplit("/", 1)[1]
            if tgz.is_file():
                with tarfile.open(tgz) as tf:
                    content = tf.extractfile("args.gn").read()
        if content is not None:
            dst = args_dir / f"{triple}.args.gn"
            dst.write_bytes(content)
            args_hashes[triple] = hashlib.sha256(content).hexdigest()
    return args_hashes


def build_pdfium_source_bundle(out_dir: Path, args_gn_dir: Path | None = None, repo_root: Path | None = None) -> Path:
    root = repo_root or ROOT
    lock = json.loads((root / "engines.lock").read_text(encoding="utf-8"))
    pdfium = lock["pdfium"]
    version = pdfium["version"]
    cache = root / "target/downloads"
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle_name = f"pdfium-{version}-source"
    archive = out_dir / f"{bundle_name}.tar.xz"

    pdfium_src_url = f"{pdfium['source'].rstrip('/')}/+archive/{pdfium['source_commit']}.tar.gz"
    pdfium_src = fetch_cached(pdfium_src_url, None, cache, f"pdfium-src-{pdfium['source_commit'][:12]}.tar.gz")
    static_url = f"{pdfium['build_repository'].rstrip('/')}/archive/{pdfium['build_commit']}.tar.gz"
    static_src = fetch_cached(static_url, None, cache, f"pdfium-static-{pdfium['build_commit'][:12]}.tar.gz")

    with tempfile.TemporaryDirectory(prefix="mdspdf-pdfium-src-") as tmp:
        stage = Path(tmp) / bundle_name
        stage.mkdir()
        shutil.copy2(pdfium_src, stage / pdfium_src.name)
        shutil.copy2(static_src, stage / static_src.name)

        args_dir = stage / "args-gn"
        args_dir.mkdir()
        args_hashes = collect_args_gn(pdfium, cache, args_dir, args_gn_dir)

        manifest = {
            "schema_version": 1,
            "pdfium_version": version,
            "branch": pdfium["branch"],
            "source_repository": pdfium["source"],
            "source_commit": pdfium["source_commit"],
            "source_archive": pdfium_src.name,
            "source_archive_sha256": sha256_file(pdfium_src),
            "build_repository": pdfium["build_repository"],
            "build_commit": pdfium["build_commit"],
            "build_archive": static_src.name,
            "build_archive_sha256": sha256_file(static_src),
            "args_gn_sha256": args_hashes,
            "deps_note": "PDFium DEPS 文件已包含于 source_archive 根目录，可按 build_archive 中的构建脚本与 args-gn 离线/可控重建",
        }
        (stage / "PDFIUM_SOURCE_MANIFEST.json").write_text(
            json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        with tarfile.open(archive, "w:xz") as tf:
            tf.add(stage, arcname=bundle_name)

    write_sha256sums(out_dir)
    print(f"PASS: PDFium 对应源码包 -> {archive} ({archive.stat().st_size} bytes)")
    return archive


def verify_offline_rebuild(source_archive: Path, native_dir: Path):
    with tempfile.TemporaryDirectory(prefix="mdspdf-offline-rebuild-") as tmp:
        root = Path(tmp)
        with tarfile.open(source_archive) as tf:
            tf.extractall(root)
        src_dir = next(p for p in root.iterdir() if p.is_dir())
        version = read_workspace_version(src_dir)
        if (src_dir / ".git").exists():
            raise RuntimeError("源码包不应包含 .git 目录")
        env = dict(os.environ)
        env["MDSPDF_NATIVE_DIR"] = str(native_dir.resolve())
        env["CARGO_NET_OFFLINE"] = "true"
        subprocess.run(
            ["cargo", "build", "--offline", "--locked", "--release", "-p", "mdspdf-cli"],
            cwd=src_dir,
            env=env,
            check=True,
        )
        exe_name = "mdspdf.exe" if os.name == "nt" else "mdspdf"
        target_dir = Path(env["CARGO_TARGET_DIR"]) if "CARGO_TARGET_DIR" in env else src_dir / "target"
        built = target_dir / "release" / exe_name
        out = subprocess.check_output(
            [str(built), "--version"],
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=30,
        )
        if f"mdspdf {version} (" not in out:
            raise RuntimeError(f"离线重建版本不符：{out}")
        print(f"PASS: 离线源码包重建验证通过 -> {out.splitlines()[0]}")


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--repo-root", type=Path, default=ROOT, help="对应 CI 提交的源码根目录")
    parser.add_argument("--pdfium-source", action="store_true", help="同时生成 pdfium-149.0.7809.0-source.tar.xz")
    parser.add_argument("--args-gn-dir", type=Path, help="包含 <target>.args.gn 的目录，优先于下载缓存")
    parser.add_argument("--verify-offline", type=Path, help="验证指定源码包离线构建，需配合 --native-dir")
    parser.add_argument("--native-dir", type=Path, help="离线重建验证使用的原生静态库目录")
    args = parser.parse_args()

    if args.verify_offline:
        if not args.native_dir:
            raise RuntimeError("--verify-offline 需要 --native-dir")
        verify_offline_rebuild(args.verify_offline.resolve(), args.native_dir.resolve())
        return

    out_dir = args.output_dir.resolve()
    build_main_source_bundle(out_dir, repo_root=args.repo_root.resolve())
    if args.pdfium_source:
        args_gn_dir = args.args_gn_dir.resolve() if args.args_gn_dir else None
        build_pdfium_source_bundle(out_dir, args_gn_dir=args_gn_dir, repo_root=args.repo_root.resolve())


if __name__ == "__main__":
    main()
