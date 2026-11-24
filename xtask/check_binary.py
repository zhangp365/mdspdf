"""检查静态原生库、运行时依赖与 glibc 2.35 基线。"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys


def read(*args):
    return subprocess.run([str(arg) for arg in args], check=True, capture_output=True,
                          text=True, errors="replace").stdout


def check_windows_archive(path):
    directives = read("dumpbin", "/DIRECTIVES", path)
    forbidden = r'(?i)(RuntimeLibrary=(MD|MTd)|DEFAULTLIB:[" ]*(MSVCRT[D]?|LIBCMTD|LIBCPMTD|MSVCPRT))'
    if re.search(forbidden, directives):
        raise RuntimeError(f"非 /MT Release 静态 CRT：{path}")
    if "LIBCMT" not in directives.upper():
        raise RuntimeError(f"未找到静态 CRT 指令：{path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--native-dir", type=Path)
    parser.add_argument("--require-pdfium", action="store_true")
    parser.add_argument("--report", type=Path, help="保存依赖、体积与校验结果 JSON")
    args = parser.parse_args()
    binary = args.binary.resolve()
    target = "x86_64-pc-windows-msvc" if sys.platform == "win32" else "x86_64-unknown-linux-gnu"
    prefix = args.native_dir or Path(os.environ.get(
        "MDSPDF_NATIVE_DIR", Path(__file__).resolve().parents[1] / "target/native" / target))
    result = {"binary": str(binary), "bytes": binary.stat().st_size}
    if sys.platform == "win32":
        output = read("dumpbin", "/DEPENDENTS", binary)
        libs = re.findall(r"(?im)^\s+([a-z0-9_.-]+\.dll)\s*$", output)
        if not libs:
            raise RuntimeError("未读到动态依赖")
        forbidden = re.compile(r"(?i)(pdfium|qpdf|jpeg|zlib|msvcp|vcruntime|msvcr\d|ucrtbase|api-ms-win-crt)")
        if any(forbidden.search(lib) for lib in libs):
            raise RuntimeError(f"禁止的动态依赖：{libs}")
        for name in ("qpdf.lib", "jpeg-static.lib", "zlibstatic.lib"):
            check_windows_archive(prefix / "lib" / name)
        pdfium = prefix / "pdfium/lib/pdfium.lib"
        if args.require_pdfium or pdfium.exists():
            check_windows_archive(pdfium)
        result.update(dependencies=libs, crt="MT_StaticRelease")
    else:
        dynamic = read("readelf", "-d", binary)
        needed = re.findall(r"Shared library: \[(.*?)\]", dynamic)
        if not needed or any(re.search(r"pdfium|qpdf|jpeg|libz\.|libstdc\+\+|libc\+\+|libgcc_s", lib) for lib in needed):
            raise RuntimeError(f"动态依赖不符合静态要求：{needed}")
        versions = read("readelf", "-W", "--version-info", binary)
        glibc = [tuple(map(int, version.split("."))) for version in re.findall(r"GLIBC_([0-9.]+)", versions)]
        if not glibc or max(glibc) > (2, 35):
            raise RuntimeError(f"超出 glibc 2.35 基线：{sorted(set(glibc))}")
        if args.require_pdfium:
            for name in ("libpdfium.a", "libc++.a", "libc++abi.a"):
                if not (prefix / "pdfium/lib" / name).is_file():
                    raise RuntimeError(f"缺少 PDFium 静态归档：{name}")
        result.update(dependencies=needed, glibc_max=".".join(map(str, max(glibc))))
    result["passed"] = True
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("PASS:", json.dumps(result, ensure_ascii=False))


if __name__ == "__main__":
    main()
