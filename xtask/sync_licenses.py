"""同步并校验项目发行材料目录 assets/licenses 中的第三方许可与声明。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re

from platforms import ensure_utf8_stdio, host_platform

ROOT = Path(__file__).resolve().parents[1]
ASSETS_LICENSES = ROOT / "assets/licenses"
MANIFEST_PATH = ASSETS_LICENSES / "manifest.json"

PDFIUM_LICENSE_METADATA = (
    ("abseil.txt", "Abseil", "Apache-2.0"),
    ("agg23.txt", "Anti-Grain Geometry 2.3", "Permissive"),
    ("fast_float.txt", "fast_float", "MIT"),
    ("freetype.txt", "FreeType", "FTL"),
    ("icu.txt", "ICU (Unicode)", "Unicode-3.0"),
    ("lcms.txt", "Little CMS", "MIT"),
    ("libjpeg_turbo.ijg", "libjpeg-turbo (PDFium bundled, IJG)", "IJG"),
    ("libjpeg_turbo.md", "libjpeg-turbo (PDFium bundled)", "IJG AND BSD-3-Clause"),
    ("libopenjpeg.txt", "OpenJPEG", "BSD-2-Clause"),
    ("libpng.txt", "libpng", "libpng-2.0"),
    ("libtiff.txt", "libtiff", "libtiff"),
    ("llvm-libc.txt", "LLVM libc / libc++ / libc++abi", "Apache-2.0 WITH LLVM-exception"),
    ("pdfium.txt", "PDFium", "BSD-3-Clause AND Apache-2.0"),
    ("simdutf.txt", "simdutf", "MIT OR Apache-2.0"),
    ("zlib.txt", "zlib (PDFium bundled)", "Zlib"),
)

NATIVE_LICENSE_FILES = (
    "qpdf-LICENSE.txt",
    "qpdf-NOTICE.md",
    "zlib-LICENSE",
    "zlib-README",
    "jpeg-LICENSE.md",
    "jpeg-README.ijg",
)


def normalize_lf(data):
    return data.replace(b"\r\n", b"\n").replace(b"\r", b"\n")


def sha256_lf(path):
    return hashlib.sha256(normalize_lf(path.read_bytes())).hexdigest()


def sha256_pdfium_notice(filename, path):
    data = normalize_lf(path.read_bytes())
    if filename == "pdfium.txt":
        lines = []
        for line in data.decode("utf-8").split("\n"):
            if line.startswith("// "):
                lines.append(line[3:])
            elif line == "//":
                lines.append("")
            else:
                lines.append(line)
        data = "\n".join(lines).encode("utf-8")
    return hashlib.sha256(data).hexdigest()


def copy_normalized(source, destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(normalize_lf(source.read_bytes()))


def parse_upstream_versions(path):
    section = None
    values = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1].strip()
            values.setdefault(section, {})
            continue
        match = re.match(r'^([A-Za-z0-9_.-]+)\s*=\s*"([^"]*)"$', line)
        if section and match:
            values[section][match.group(1)] = match.group(2)
    return values


def resolve_native_dir(explicit):
    if explicit is not None:
        return explicit.resolve()
    env_dir = os.environ.get("MDSPDF_NATIVE_DIR")
    if env_dir:
        return Path(env_dir).resolve()
    return (ROOT / "target/native" / host_platform().triple).resolve()


def file_entry(rel_path):
    full = ASSETS_LICENSES / rel_path
    data = normalize_lf(full.read_bytes())
    return {
        "path": rel_path,
        "bytes": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
    }


def pdfium_components(pdfium):
    return [
        {
            "id": "pdfium",
            "name": "PDFium",
            "version": pdfium["version"],
            "license": "BSD-3-Clause AND Apache-2.0",
            "source": pdfium["source"],
            "commit": pdfium["source_commit"],
            "notices": ["pdfium/licenses/pdfium.txt", "pdfium/LICENSE"],
        },
        {
            "id": "pdfium-static",
            "name": "kognitos/pdfium-static",
            "version": pdfium["branch"],
            "license": "MIT",
            "source": pdfium["build_repository"],
            "commit": pdfium["build_commit"],
            "notices": ["pdfium/LICENSE"],
        },
        {
            "id": "pdfium-bundled",
            "name": "PDFium bundled third-party components",
            "version": pdfium["version"],
            "license": "Multiple (see individual files)",
            "source": pdfium["source"],
            "notices": [f"pdfium/licenses/{name}" for name, _, _ in PDFIUM_LICENSE_METADATA],
            "items": [
                {"name": name, "license": spdx, "file": f"pdfium/licenses/{filename}"}
                for filename, name, spdx in PDFIUM_LICENSE_METADATA
            ],
        },
    ]


def native_and_upstream_components(lock, upstream):
    odl = upstream["opendataloader"]
    vera = upstream["verapdf_wcag_algorithms"]
    return [
        {
            "id": "qpdf",
            "name": "qpdf",
            "version": lock["qpdf"]["version"],
            "license": "Apache-2.0",
            "source": lock["qpdf"]["url"],
            "notices": ["native/qpdf-LICENSE.txt", "native/qpdf-NOTICE.md"],
        },
        {
            "id": "zlib",
            "name": "zlib",
            "version": lock["zlib"]["version"],
            "license": "Zlib",
            "source": lock["zlib"]["url"],
            "notices": ["native/zlib-LICENSE", "native/zlib-README"],
        },
        {
            "id": "libjpeg-turbo",
            "name": "libjpeg-turbo",
            "version": lock["jpeg"]["version"],
            "license": "IJG AND BSD-3-Clause",
            "source": lock["jpeg"]["url"],
            "notices": ["native/jpeg-LICENSE.md", "native/jpeg-README.ijg"],
            "patches": lock["jpeg"].get("symbol_renames", {}),
        },
        {
            "id": "opendataloader-pdf",
            "name": "opendataloader-pdf (algorithm & test port upstream)",
            "version": odl["version"],
            "license": "Apache-2.0",
            "source": odl["repository"],
            "commit": odl["commit"],
            "notices": [
                "upstream/opendataloader-pdf-LICENSE.txt",
                "upstream/opendataloader-pdf-NOTICE.txt",
            ],
        },
        {
            "id": "verapdf-wcag-algs",
            "name": "veraPDF-wcag-algs (algorithm port upstream)",
            "version": vera["version"],
            "license": "GPL-3.0-or-later OR MPL-2.0",
            "source": vera["repository"],
            "commit": vera["commit"],
            "notices": ["upstream/veraPDF-wcag-algs-LICENSE.MPL.txt"],
        },
        {
            "id": "pandoc-docx-templates",
            "name": "Pandoc default reference.docx (template base)",
            "version": lock["pandoc"]["minimum_version"],
            "license": "GPL-2.0-or-later",
            "source": lock["docx_templates"]["url"],
            "notices": ["THIRD_PARTY_NOTICES.md"],
        },
    ]


def build_manifest(lock, upstream):
    odl = upstream["opendataloader"]
    vera = upstream["verapdf_wcag_algorithms"]
    pdfium = lock["pdfium"]
    components = pdfium_components(pdfium) + native_and_upstream_components(lock, upstream)
    tracked = sorted(
        p.relative_to(ASSETS_LICENSES).as_posix()
        for p in ASSETS_LICENSES.rglob("*")
        if p.is_file() and p.name != "manifest.json"
    )
    return {
        "schema_version": 1,
        "project_license": "GPL-3.0-or-later",
        "ready_for_m3_licenses_command": True,
        "summary_notice": "THIRD_PARTY_NOTICES.md",
        "port_notice": "ports/opendataloader-rs/THIRD_PARTY_NOTICES.md",
        "locked_versions": {
            "pdfium": pdfium["version"],
            "qpdf": lock["qpdf"]["version"],
            "zlib": lock["zlib"]["version"],
            "jpeg": lock["jpeg"]["version"],
            "opendataloader_pdf": odl["version"],
            "verapdf_wcag_algs": vera["version"],
        },
        "components": components,
        "files": [file_entry(rel) for rel in tracked],
    }


def sync_licenses(native_dir, odl_dir, verapdf_dir):
    pdfium_root = native_dir / "pdfium"
    if not (pdfium_root / "licenses").is_dir():
        raise RuntimeError(f"缺少 PDFium 许可证目录：{pdfium_root / 'licenses'}")
    copy_normalized(pdfium_root / "LICENSE", ASSETS_LICENSES / "pdfium/LICENSE")
    for filename, _, _ in PDFIUM_LICENSE_METADATA:
        copy_normalized(
            pdfium_root / "licenses" / filename,
            ASSETS_LICENSES / "pdfium/licenses" / filename,
        )
    native_licenses = native_dir / "licenses"
    for filename in NATIVE_LICENSE_FILES:
        copy_normalized(native_licenses / filename, ASSETS_LICENSES / "native" / filename)
    copy_normalized(
        odl_dir / "LICENSE",
        ASSETS_LICENSES / "upstream/opendataloader-pdf-LICENSE.txt",
    )
    copy_normalized(
        odl_dir / "NOTICE",
        ASSETS_LICENSES / "upstream/opendataloader-pdf-NOTICE.txt",
    )
    copy_normalized(
        verapdf_dir / "LICENSE.MPL",
        ASSETS_LICENSES / "upstream/veraPDF-wcag-algs-LICENSE.MPL.txt",
    )
    lock = json.loads((ROOT / "engines.lock").read_text(encoding="utf-8"))
    upstream = parse_upstream_versions(ROOT / "ports/opendataloader-rs/UPSTREAM.toml")
    manifest = build_manifest(lock, upstream)
    MANIFEST_PATH.write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    print(f"已同步发行许可材料：{len(manifest['files'])} 个文件 -> {ASSETS_LICENSES}")


def check_native_parity(native_dir):
    pdfium_root = native_dir / "pdfium"
    if (pdfium_root / "licenses").is_dir():
        if sha256_lf(pdfium_root / "LICENSE") != sha256_lf(ASSETS_LICENSES / "pdfium/LICENSE"):
            raise RuntimeError("assets/licenses/pdfium/LICENSE 与已安装 PDFium 归档不一致")
        actual_names = sorted(p.name for p in (pdfium_root / "licenses").iterdir() if p.is_file())
        expected_names = sorted(name for name, _, _ in PDFIUM_LICENSE_METADATA)
        if actual_names != expected_names:
            raise RuntimeError(f"PDFium 许可证文件集合变化：{actual_names} != {expected_names}")
        for filename in expected_names:
            src = pdfium_root / "licenses" / filename
            dst = ASSETS_LICENSES / "pdfium/licenses" / filename
            if sha256_pdfium_notice(filename, src) != sha256_pdfium_notice(filename, dst):
                raise RuntimeError(f"PDFium 许可证内容不一致：{filename}")
    native_licenses = native_dir / "licenses"
    if native_licenses.is_dir():
        for filename in NATIVE_LICENSE_FILES:
            src = native_licenses / filename
            dst = ASSETS_LICENSES / "native" / filename
            if src.is_file() and sha256_lf(src) != sha256_lf(dst):
                raise RuntimeError(f"原生库许可证内容不一致：{filename}")


def check_licenses(native_dir=None, require_native=False):
    if not MANIFEST_PATH.is_file():
        raise RuntimeError(f"缺少许可清单：{MANIFEST_PATH}")
    manifest = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    lock = json.loads((ROOT / "engines.lock").read_text(encoding="utf-8"))
    upstream = parse_upstream_versions(ROOT / "ports/opendataloader-rs/UPSTREAM.toml")
    expected_versions = {
        "pdfium": lock["pdfium"]["version"],
        "qpdf": lock["qpdf"]["version"],
        "zlib": lock["zlib"]["version"],
        "jpeg": lock["jpeg"]["version"],
        "opendataloader_pdf": upstream["opendataloader"]["version"],
        "verapdf_wcag_algs": upstream["verapdf_wcag_algorithms"]["version"],
    }
    if manifest.get("locked_versions") != expected_versions:
        raise RuntimeError(f"许可清单版本与锁定文件不一致：{manifest.get('locked_versions')} != {expected_versions}")
    actual_files = sorted(
        p.relative_to(ASSETS_LICENSES).as_posix()
        for p in ASSETS_LICENSES.rglob("*")
        if p.is_file() and p.name != "manifest.json"
    )
    recorded_files = [entry["path"] for entry in manifest["files"]]
    if actual_files != sorted(recorded_files):
        raise RuntimeError(f"许可文件集合与 manifest.json 不一致：{actual_files}")
    for entry in manifest["files"]:
        full = ASSETS_LICENSES / entry["path"]
        data = normalize_lf(full.read_bytes())
        if len(data) != entry["bytes"] or hashlib.sha256(data).hexdigest() != entry["sha256"]:
            raise RuntimeError(f"许可文件校验失败：{entry['path']}")
    port_notice = ROOT / manifest["port_notice"]
    if not port_notice.is_file() or "尚未移植" in port_notice.read_text(encoding="utf-8"):
        raise RuntimeError(f"移植目录第三方声明缺失或未更新：{port_notice}")
    resolved = resolve_native_dir(native_dir)
    if require_native and not (resolved / "pdfium/licenses").is_dir():
        raise RuntimeError(f"未找到原生 PDFium 许可证目录：{resolved / 'pdfium/licenses'}")
    if resolved.is_dir():
        check_native_parity(resolved)
    print(f"PASS: 发行许可材料校验通过（{len(actual_files)} 个文件，{len(manifest['components'])} 组组件）")


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--sync", action="store_true", help="从本地原生构建与上游缓存同步发行许可材料")
    group.add_argument("--check", action="store_true", help="校验发行许可材料完整性、版本与哈希")
    parser.add_argument("--native-dir", type=Path, help="指定 target/native/<target> 目录")
    parser.add_argument("--require-native", action="store_true", help="要求原生目录存在并执行逐文件比对")
    parser.add_argument("--odl-dir", type=Path, default=ROOT / "target/tools/opendataloader-2.5.24")
    parser.add_argument("--verapdf-dir", type=Path, default=ROOT / "target/upstream-cache/veraPDF-wcag-algs")
    args = parser.parse_args()
    if args.sync:
        sync_licenses(resolve_native_dir(args.native_dir), args.odl_dir.resolve(), args.verapdf_dir.resolve())
    else:
        check_licenses(args.native_dir, require_native=args.require_native)


if __name__ == "__main__":
    main()
