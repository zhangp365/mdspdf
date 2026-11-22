"""检查 M0 产物的运行时依赖；Windows 同时检查原生库 CRT 指令。"""
import argparse
from pathlib import Path
import re
import subprocess
import sys


def read(*args):
    return subprocess.check_output([str(arg) for arg in args], text=True, errors="replace")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    if sys.platform == "win32":
        output = read("dumpbin", "/DEPENDENTS", binary)
        libs = re.findall(r"(?im)^\s+([a-z0-9_.-]+\.dll)\s*$", output)
        assert libs, "未读到动态依赖"
        forbidden = re.compile(r"(?i)(qpdf|jpeg|zlib|msvcp|vcruntime|msvcr\d|ucrtbase|api-ms-win-crt)")
        assert not any(forbidden.search(lib) for lib in libs), libs
        prefix = Path(__file__).resolve().parents[1] / "target/native/x86_64-pc-windows-msvc/lib"
        for name in ("qpdf.lib", "jpeg-static.lib", "zlibstatic.lib"):
            directives = read("dumpbin", "/DIRECTIVES", prefix / name)
            assert not re.search(r"(?i)(RuntimeLibrary=MD|DEFAULTLIB:[\" ]*(MSVCRT|MSVCRTD|LIBCMTD))", directives), name
            assert "LIBCMT" in directives.upper(), name
        print("PASS: 静态 CRT，无 qpdf/JPEG/zlib/VC 运行时 DLL", ", ".join(libs))
    else:
        dynamic = read("readelf", "-d", binary)
        needed = re.findall(r"Shared library: \[(.*?)\]", dynamic)
        assert needed
        assert not any(re.search(r"qpdf|jpeg|libz\.|libstdc\+\+|libgcc_s", lib) for lib in needed), needed
        versions = read("readelf", "--version-info", binary)
        glibc = [tuple(map(int, version.split("."))) for version in re.findall(r"GLIBC_([0-9.]+)", versions)]
        assert glibc and max(glibc) <= (2, 28), sorted(set(glibc))
        print("PASS: glibc <= 2.28，静态 C++/GCC 运行时", ", ".join(needed))
    print(f"bytes={binary.stat().st_size}")


if __name__ == "__main__":
    main()
