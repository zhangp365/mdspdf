"""从四平台发行归档生成 @mdspdf/cli 主包与平台可选依赖 npm 包。"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import shutil
import stat
import tarfile
import zipfile

from platforms import LINUX_ARM64, LINUX_X64, MACOS_ARM64, Platform, WINDOWS_X64, ensure_utf8_stdio
from release_version import read_workspace_version

ROOT = Path(__file__).resolve().parents[1]
REPO_URL = "https://github.com/zhangp365/mdspdf"
MAIN_PACKAGE_NAME = "@mdspdf/cli"
NOTICE_FILES: tuple[str, ...] = ("README.md", "LICENSE", "LICENSE-MPL-2.0", "THIRD_PARTY_NOTICES.md")


@dataclass(frozen=True)
class NpmPlatformSpec:
    platform: Platform
    package_name: str
    npm_os: str
    npm_cpu: str
    npm_libc: str | None = None


NPM_PLATFORMS: tuple[NpmPlatformSpec, ...] = (
    NpmPlatformSpec(WINDOWS_X64, "@mdspdf/cli-win32-x64", "win32", "x64"),
    NpmPlatformSpec(LINUX_X64, "@mdspdf/cli-linux-x64-gnu", "linux", "x64", "glibc"),
    NpmPlatformSpec(LINUX_ARM64, "@mdspdf/cli-linux-arm64-gnu", "linux", "arm64", "glibc"),
    NpmPlatformSpec(MACOS_ARM64, "@mdspdf/cli-darwin-arm64", "darwin", "arm64"),
)

INDEX_JS = """'use strict';

const fs = require('node:fs');
const path = require('node:path');

const PLATFORM_PACKAGES = {
  'win32:x64': { pkg: '@mdspdf/cli-win32-x64', bin: 'bin/mdspdf.exe' },
  'linux:x64': { pkg: '@mdspdf/cli-linux-x64-gnu', bin: 'bin/mdspdf' },
  'linux:arm64': { pkg: '@mdspdf/cli-linux-arm64-gnu', bin: 'bin/mdspdf' },
  'darwin:arm64': { pkg: '@mdspdf/cli-darwin-arm64', bin: 'bin/mdspdf' },
};

function getBinaryPath() {
  if (process.env.MDSPDF_BIN) {
    return process.env.MDSPDF_BIN;
  }
  const key = `${process.platform}:${process.arch}`;
  const target = PLATFORM_PACKAGES[key];
  if (!target) {
    throw new Error(
      `Unsupported platform for @mdspdf/cli: ${key}. Supported: ${Object.keys(PLATFORM_PACKAGES).join(', ')}`
    );
  }
  let pkgJsonPath;
  try {
    pkgJsonPath = require.resolve(`${target.pkg}/package.json`);
  } catch (err) {
    throw new Error(
      `Missing platform package ${target.pkg} for ${key}. Reinstall without --no-optional or download from ${'https://github.com/zhangp365/mdspdf/releases'}.`
    );
  }
  const binaryPath = path.join(path.dirname(pkgJsonPath), target.bin);
  if (!fs.existsSync(binaryPath)) {
    throw new Error(`mdspdf binary not found at ${binaryPath}`);
  }
  return binaryPath;
}

module.exports = { getBinaryPath, PLATFORM_PACKAGES };
"""

INDEX_DTS = """export declare function getBinaryPath(): string;
export declare const PLATFORM_PACKAGES: Readonly<Record<string, { pkg: string; bin: string }>>;
"""

BIN_JS = """#!/usr/bin/env node
'use strict';

const { spawnSync } = require('node:child_process');
const { getBinaryPath } = require('../lib/index.js');

let binary;
try {
  binary = getBinaryPath();
} catch (err) {
  process.stderr.write(`${err.message}\\n`);
  process.exit(1);
}

const result = spawnSync(binary, process.argv.slice(2), {
  stdio: 'inherit',
  windowsHide: false,
});

if (result.error) {
  process.stderr.write(`Failed to execute mdspdf: ${result.error.message}\\n`);
  process.exit(1);
}
if (result.signal) {
  process.kill(process.pid, result.signal);
}
process.exit(result.status === null ? 1 : result.status);
"""


def _extract_binary(archive: Path, executable: str, dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as zf:
            with zf.open(executable) as src, dest.open("wb") as out:
                shutil.copyfileobj(src, out)
    else:
        with tarfile.open(archive) as tf:
            member = tf.getmember(executable)
            extracted = tf.extractfile(member)
            if extracted is None:
                raise RuntimeError(f"无法从归档读取可执行文件：{archive} -> {executable}")
            with extracted, dest.open("wb") as out:
                shutil.copyfileobj(extracted, out)
    if not executable.endswith(".exe"):
        os.chmod(dest, 0o755)


MAIN_KEYWORDS: tuple[str, ...] = (
    "pdf",
    "pdf-to-markdown",
    "markdown",
    "cli",
    "ai-agent",
    "llm",
    "rag",
    "pdf-parser",
    "pdf-search",
    "pdf-render",
    "pdf-merge",
    "pdf-split",
    "pdfium",
    "qpdf",
    "rust",
)


def _common_metadata(version: str) -> dict:
    return {
        "version": version,
        "author": "zhangp365",
        "license": "Apache-2.0 AND MPL-2.0",
        "homepage": REPO_URL,
        "repository": {"type": "git", "url": f"git+{REPO_URL}.git"},
        "bugs": {"url": f"{REPO_URL}/issues"},
        "publishConfig": {"access": "public"},
    }


def _write_json(path: Path, payload: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")


def _build_main_readme(version: str) -> str:
    return (
        "# @mdspdf/cli\n\n"
        "A fast, single-binary PDF CLI for everyday workflows and AI Agents — built with native Rust, PDFium, and qpdf "
        "(no Python, JVM, or model downloads).\n\n"
        "## Features\n\n"
        "- **High-fidelity PDF extraction**: Convert PDFs to Markdown (GFM), plain text, DOCX, and HTML with multi-column "
        "reading order, headings, complex tables, forms, annotations, and inline images/charts.\n"
        "- **Full-text search & document exploration**: Inspect outlines (`--outline`), token estimates (`--deep`), and "
        "search across PDFs or directories (`search` / `grep` / `find`) with regex and context lines.\n"
        "- **Page rendering & image export**: Render full pages or cropped regions (`--crop`) to PNG, JPEG, or WebP, or "
        "extract embedded images losslessly.\n"
        "- **PDF editing & security**: Merge, split, select/reorder pages, rotate, validate, optimize, and AES-256 "
        "encrypt/decrypt.\n"
        "- **Built for AI Agents**: Deterministic `--json` output, `--max-tokens` / `--max-chars` context budgets, "
        "`--visual-hints`, and accurate `needs_ocr` detection for scanned pages.\n\n"
        "## Install\n\n"
        "```bash\n"
        "# Global install\n"
        "npm install -g @mdspdf/cli\n"
        "mdspdf --version\n\n"
        "# Or run without installing\n"
        "npx @mdspdf/cli info report.pdf --json\n"
        "```\n\n"
        "## Quick Start\n\n"
        "```bash\n"
        "mdspdf info report.pdf --outline\n"
        "mdspdf search \"revenue\" report.pdf -C 2 -i\n"
        "mdspdf report.pdf -o report.md --max-tokens 8000\n"
        "mdspdf render report.pdf --pages 1-3 --dpi 150 -o pages/\n"
        "mdspdf merge a.pdf b.pdf -o merged.pdf\n"
        "```\n\n"
        "## Programmatic Usage (Node / Bun / TypeScript)\n\n"
        "```ts\n"
        "import { execFileSync } from 'node:child_process';\n"
        "import { getBinaryPath } from '@mdspdf/cli';\n\n"
        "const output = execFileSync(getBinaryPath(), ['info', 'report.pdf', '--json'], { encoding: 'utf8' });\n"
        "```\n\n"
        "## Supported Platforms\n\n"
        "Platform binaries are installed automatically via `optionalDependencies` with no `postinstall` script:\n\n"
        "- Windows x64 (`@mdspdf/cli-win32-x64`)\n"
        "- Linux x86_64 glibc 2.35+ (`@mdspdf/cli-linux-x64-gnu`)\n"
        "- Linux arm64 glibc 2.35+ (`@mdspdf/cli-linux-arm64-gnu`)\n"
        "- macOS arm64 Apple Silicon (`@mdspdf/cli-darwin-arm64`)\n\n"
        "## Documentation & License\n\n"
        f"- Full documentation & command reference: {REPO_URL}\n"
        "- Licensed under **Apache-2.0** (with file-level **MPL-2.0** for `veraPDF-wcag-algs` derivatives in "
        "`ports/opendataloader-rs`; combined SPDX: `Apache-2.0 AND MPL-2.0`). Release source archives "
        f"(`mdspdf-{version}-source.tar.gz` and PDFium source) are published alongside GitHub Release `v{version}` at "
        f"{REPO_URL}/releases/tag/v{version}.\n"
    )


def _build_platform_readme(spec: NpmPlatformSpec, version: str) -> str:
    return (
        f"# {spec.package_name}\n\n"
        f"Prebuilt static `mdspdf` binary for `{spec.platform.triple}`.\n\n"
        "This package is an internal platform `optionalDependency` of `@mdspdf/cli`. "
        "Install the main package instead:\n\n"
        "```bash\n"
        "npm install -g @mdspdf/cli\n"
        "```\n\n"
        f"Documentation and release source archives for `v{version}`: {REPO_URL}/releases/tag/v{version}\n"
    )


def _copy_notices(repo_root: Path, pkg_dir: Path) -> None:
    shutil.copy2(repo_root / "LICENSE", pkg_dir / "LICENSE")
    shutil.copy2(repo_root / "LICENSE-MPL-2.0", pkg_dir / "LICENSE-MPL-2.0")
    shutil.copy2(repo_root / "assets/licenses/THIRD_PARTY_NOTICES.md", pkg_dir / "THIRD_PARTY_NOTICES.md")


def pack_npm_packages(
    dist_dir: Path,
    out_dir: Path,
    repo_root: Path = ROOT,
    version: str | None = None,
) -> dict[str, Path]:
    version = version or read_workspace_version(repo_root)
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    created: dict[str, Path] = {}

    for spec in NPM_PLATFORMS:
        plat = spec.platform
        archive = dist_dir / f"mdspdf-{version}-{plat.triple}{plat.package_ext}"
        if not archive.is_file():
            raise RuntimeError(f"缺少平台发行归档，无法构建 npm 包：{archive}")
        pkg_dir = out_dir / spec.package_name.removeprefix("@mdspdf/")
        pkg_dir.mkdir(parents=True, exist_ok=True)
        _extract_binary(archive, plat.executable, pkg_dir / "bin" / plat.executable)
        (pkg_dir / "README.md").write_text(_build_platform_readme(spec, version), encoding="utf-8", newline="\n")
        _copy_notices(repo_root, pkg_dir)
        pkg_json = {
            "name": spec.package_name,
            "description": f"Prebuilt mdspdf static binary for {plat.triple}",
            **_common_metadata(version),
            "keywords": ["mdspdf", "pdf", "cli", "binary", spec.npm_os, spec.npm_cpu],
            "os": [spec.npm_os],
            "cpu": [spec.npm_cpu],
            "files": ["bin/", *NOTICE_FILES],
        }
        if spec.npm_libc is not None:
            pkg_json["libc"] = [spec.npm_libc]
        _write_json(pkg_dir / "package.json", pkg_json)
        created[spec.package_name] = pkg_dir

    main_dir = out_dir / "cli"
    (main_dir / "bin").mkdir(parents=True, exist_ok=True)
    (main_dir / "lib").mkdir(parents=True, exist_ok=True)
    bin_path = main_dir / "bin/mdspdf.js"
    bin_path.write_text(BIN_JS, encoding="utf-8", newline="\n")
    os.chmod(bin_path, 0o755)
    (main_dir / "lib/index.js").write_text(INDEX_JS, encoding="utf-8", newline="\n")
    (main_dir / "lib/index.d.ts").write_text(INDEX_DTS, encoding="utf-8", newline="\n")
    (main_dir / "README.md").write_text(_build_main_readme(version), encoding="utf-8", newline="\n")
    _copy_notices(repo_root, main_dir)
    main_json = {
        "name": MAIN_PACKAGE_NAME,
        "description": "Fast, safe-by-default PDF navigation and reading CLI for AI Agents",
        **_common_metadata(version),
        "keywords": list(MAIN_KEYWORDS),
        "engines": {"node": ">=18"},
        "bin": {"mdspdf": "./bin/mdspdf.js"},
        "main": "./lib/index.js",
        "types": "./lib/index.d.ts",
        "files": ["bin/", "lib/", *NOTICE_FILES],
        "optionalDependencies": {spec.package_name: version for spec in NPM_PLATFORMS},
    }
    _write_json(main_dir / "package.json", main_json)
    created[MAIN_PACKAGE_NAME] = main_dir
    return created


def verify_npm_packages(out_dir: Path, expected_version: str) -> None:
    main_dir = out_dir / "cli"
    main_pkg = json.loads((main_dir / "package.json").read_text(encoding="utf-8"))
    if main_pkg["name"] != MAIN_PACKAGE_NAME or main_pkg["version"] != expected_version:
        raise RuntimeError(f"主包元数据异常：{main_pkg['name']}@{main_pkg['version']}")
    if "scripts" in main_pkg:
        raise RuntimeError("主包不应包含 postinstall 等安装期脚本")
    if not main_pkg.get("keywords"):
        raise RuntimeError("主包缺少 keywords")
    for rel in ("bin/mdspdf.js", "lib/index.js", "lib/index.d.ts", *NOTICE_FILES):
        if not (main_dir / rel).is_file():
            raise RuntimeError(f"主包缺少文件：{rel}")
    for notice in NOTICE_FILES:
        if notice not in main_pkg.get("files", []):
            raise RuntimeError(f"主包 package.json files 缺少：{notice}")
    opt_deps = main_pkg.get("optionalDependencies", {})
    for spec in NPM_PLATFORMS:
        if opt_deps.get(spec.package_name) != expected_version:
            raise RuntimeError(f"主包 optionalDependencies 缺少或版本不符：{spec.package_name}")
        pkg_dir = out_dir / spec.package_name.removeprefix("@mdspdf/")
        pkg = json.loads((pkg_dir / "package.json").read_text(encoding="utf-8"))
        if pkg["version"] != expected_version or pkg["os"] != [spec.npm_os] or pkg["cpu"] != [spec.npm_cpu]:
            raise RuntimeError(f"平台包元数据不符：{spec.package_name}")
        if spec.npm_libc is not None and pkg.get("libc") != [spec.npm_libc]:
            raise RuntimeError(f"平台包 libc 声明不符：{spec.package_name}")
        bin_file = pkg_dir / "bin" / spec.platform.executable
        if not bin_file.is_file() or bin_file.stat().st_size == 0:
            raise RuntimeError(f"平台包缺少有效二进制：{bin_file}")
        if not spec.platform.is_windows and os.name != "nt":
            mode = stat.S_IMODE(bin_file.stat().st_mode)
            if not (mode & stat.S_IXUSR):
                raise RuntimeError(f"平台包二进制缺少可执行位：{bin_file}")
        if not pkg.get("keywords"):
            raise RuntimeError(f"平台包缺少 keywords：{spec.package_name}")
        for notice in NOTICE_FILES:
            if not (pkg_dir / notice).is_file():
                raise RuntimeError(f"平台包缺少许可文件：{spec.package_name}/{notice}")
            if notice not in pkg.get("files", []):
                raise RuntimeError(f"平台包 package.json files 缺少：{spec.package_name}/{notice}")


def main() -> None:
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist-dir", type=Path, default=ROOT / "target/dist")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "target/npm")
    parser.add_argument("--repo-root", type=Path, default=ROOT)
    parser.add_argument("--check", action="store_true", help="生成后校验全部 npm 包结构与元数据")
    args = parser.parse_args()

    repo_root = args.repo_root.resolve()
    out_dir = args.output_dir.resolve()
    created = pack_npm_packages(args.dist_dir.resolve(), out_dir, repo_root=repo_root)
    if args.check:
        verify_npm_packages(out_dir, read_workspace_version(repo_root))
    print("PASS:", json.dumps({k: str(v) for k, v in created.items()}, ensure_ascii=False))


if __name__ == "__main__":
    main()
