"""检查三平台静态原生库、运行时依赖与系统基线。"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess

from platforms import ensure_utf8_stdio, host_platform

ROOT = Path(__file__).resolve().parents[1]
FORBIDDEN_PDFIUM_SYMBOL_RE = re.compile(
    r"(CXFA_|CJX_|FXJSE_|CFXJS_Engine|_ZN2v8|@v8@@)"
)
FORBIDDEN_BINARY_MARKERS = (
    b"v8::internal::Isolate",
    b"V8_FATAL",
    b"CXFA_Document",
    b"FXJSE_Runtime",
)
MACOS_ALLOWED_DYLIBS = frozenset({
    "/usr/lib/libSystem.B.dylib",
    "/usr/lib/libc++.1.dylib",
    "/usr/lib/libiconv.2.dylib",
})


def read(*args):
    return subprocess.run([str(arg) for arg in args], check=True, capture_output=True,
                          text=True, errors="replace").stdout


def parse_version_tuple(text):
    parts = [int(part) for part in re.findall(r"\d+", text)]
    if len(parts) < 2:
        raise RuntimeError(f"无法解析版本号：{text}")
    return tuple(parts[:2])


def check_windows_archive(path):
    directives = read("dumpbin", "/DIRECTIVES", path)
    forbidden = r'(?i)(RuntimeLibrary=(MD|MTd)|DEFAULTLIB:[" ]*(MSVCRT[D]?|LIBCMTD|LIBCPMTD|MSVCPRT))'
    if re.search(forbidden, directives):
        raise RuntimeError(f"非 /MT Release 静态 CRT：{path}")
    if "LIBCMT" not in directives.upper():
        raise RuntimeError(f"未找到静态 CRT 指令：{path}")


def check_macos_archs(lipo_output):
    archs = lipo_output.split()
    if archs != ["arm64"]:
        raise RuntimeError(f"macOS 架构不符，仅允许 arm64：{archs}")
    return archs


def check_macos_dependencies(otool_output):
    lines = otool_output.splitlines()
    libs = []
    for line in lines[1:]:
        match = re.match(r"^\s+(.+?)\s+\(compatibility version", line)
        if match:
            libs.append(match.group(1))
    if not libs:
        raise RuntimeError("未读到 Mach-O 动态依赖")
    forbidden_re = re.compile(r"(?i)(/opt/homebrew|/usr/local|@rpath|@loader_path|@executable_path|pdfium|qpdf|jpeg|libz\.)")
    for lib in libs:
        if forbidden_re.search(lib):
            raise RuntimeError(f"禁止的 macOS 动态依赖：{lib}")
        if lib not in MACOS_ALLOWED_DYLIBS and not lib.startswith("/System/Library/Frameworks/"):
            raise RuntimeError(f"未在白名单内的 macOS 动态依赖：{lib}")
    return libs


def check_macos_minos(otool_load_output, max_minos):
    versions = []
    current_cmd = None
    for line in otool_load_output.splitlines():
        cmd_match = re.match(r"^\s*cmd\s+(\S+)\s*$", line)
        if cmd_match:
            current_cmd = cmd_match.group(1)
            continue
        if current_cmd == "LC_BUILD_VERSION":
            match = re.match(r"^\s*minos\s+(\d+\.\d+(?:\.\d+)?)\s*$", line)
            if match:
                versions.append(parse_version_tuple(match.group(1)))
        elif current_cmd == "LC_VERSION_MIN_MACOSX":
            match = re.match(r"^\s*version\s+(\d+\.\d+(?:\.\d+)?)\s*$", line)
            if match:
                versions.append(parse_version_tuple(match.group(1)))
    if not versions:
        raise RuntimeError("未读到 Mach-O minos 基线信息")
    highest = max(versions)
    if highest > parse_version_tuple(max_minos):
        raise RuntimeError(f"超出 macOS {max_minos} 基线：{highest}")
    return f"{highest[0]}.{highest[1]}"


def find_rust_tool(name):
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    version = subprocess.check_output(["rustc", "-vV"], text=True)
    host = next(line.removeprefix("host: ") for line in version.splitlines() if line.startswith("host: "))
    filename = host_platform().exe_name(name)
    tool = sysroot / "lib/rustlib" / host / "bin" / filename
    if not tool.is_file():
        raise RuntimeError(f"未找到 Rust 工具链中的 {filename}，请运行 rustup component add llvm-tools")
    return tool


def parse_defined_symbols(output, strip_leading_underscore=False):
    defined = set()
    for line in output.splitlines():
        fields = line.split()
        if len(fields) >= 2 and len(fields[1]) == 1 and fields[1].isalpha():
            name = fields[0]
            if strip_leading_underscore and name.startswith("_"):
                name = name[1:]
            defined.add(name)
    return defined


def read_defined_symbols(archive, nm_output=None, strip_leading_underscore=False):
    output = nm_output
    if output is None:
        nm = find_rust_tool("llvm-nm")
        output = subprocess.check_output(
            [str(nm), "--extern-only", "--defined-only", "--format=posix", str(archive)],
            text=True,
            errors="replace",
        )
    return parse_defined_symbols(output, strip_leading_underscore=strip_leading_underscore)


def check_forbidden_pdfium_symbols(
    archive,
    nm_output=None,
    strip_leading_underscore=False,
    defined=None,
):
    symbols = (
        defined
        if defined is not None
        else read_defined_symbols(
            archive, nm_output=nm_output, strip_leading_underscore=strip_leading_underscore
        )
    )
    hits = sorted(symbol for symbol in symbols if FORBIDDEN_PDFIUM_SYMBOL_RE.search(symbol))
    if hits:
        preview = ", ".join(hits[:5])
        raise RuntimeError(f"PDFium 静态归档 {archive} 检测到禁止的 V8/XFA 符号：{preview}")


def check_binary_no_v8_xfa_markers(binary):
    data = binary.read_bytes()
    found = [marker.decode("ascii") for marker in FORBIDDEN_BINARY_MARKERS if marker in data]
    if found:
        raise RuntimeError(f"最终二进制检测到禁止的 V8/XFA 引擎特征：{', '.join(found)}")


def check_windows_binary(binary, prefix, require_pdfium):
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
    if require_pdfium or pdfium.exists():
        check_windows_archive(pdfium)
        check_forbidden_pdfium_symbols(pdfium)
    check_binary_no_v8_xfa_markers(binary)
    return {"dependencies": libs, "crt": "MT_StaticRelease", "no_v8_xfa": True}


def check_linux_binary(binary, prefix, require_pdfium):
    dynamic = read("readelf", "-d", binary)
    needed = re.findall(r"Shared library: \[(.*?)\]", dynamic)
    if not needed or any(re.search(r"pdfium|qpdf|jpeg|libz\.|libstdc\+\+|libc\+\+|libgcc_s", lib) for lib in needed):
        raise RuntimeError(f"动态依赖不符合静态要求：{needed}")
    versions = read("readelf", "-W", "--version-info", binary)
    glibc = [tuple(map(int, version.split("."))) for version in re.findall(r"GLIBC_([0-9.]+)", versions)]
    if not glibc or max(glibc) > (2, 35):
        raise RuntimeError(f"超出 glibc 2.35 基线：{sorted(set(glibc))}")
    pdfium = prefix / "pdfium/lib/libpdfium.a"
    if require_pdfium:
        for name in ("libpdfium.a", "libc++.a", "libc++abi.a"):
            if not (prefix / "pdfium/lib" / name).is_file():
                raise RuntimeError(f"缺少 PDFium 静态归档：{name}")
    if require_pdfium or pdfium.is_file():
        check_forbidden_pdfium_symbols(pdfium)
    check_binary_no_v8_xfa_markers(binary)
    return {"dependencies": needed, "glibc_max": ".".join(map(str, max(glibc))), "no_v8_xfa": True}


def check_macos_binary(binary, prefix, require_pdfium):
    lock = json.loads((ROOT / "engines.lock").read_text(encoding="utf-8"))
    max_minos = lock["pdfium"]["targets"]["aarch64-apple-darwin"]["macos_minos"]
    archs = check_macos_archs(read("lipo", "-archs", binary))
    libs = check_macos_dependencies(read("otool", "-L", binary))
    minos = check_macos_minos(read("otool", "-l", binary), max_minos)
    subprocess.run(["codesign", "--verify", "--strict", str(binary)], check=True, capture_output=True)
    pdfium = prefix / "pdfium/lib/libpdfium.a"
    if require_pdfium and not pdfium.is_file():
        raise RuntimeError("缺少 PDFium 静态归档：libpdfium.a")
    if require_pdfium or pdfium.is_file():
        check_forbidden_pdfium_symbols(pdfium, strip_leading_underscore=True)
    check_binary_no_v8_xfa_markers(binary)
    return {"archs": archs, "dependencies": libs, "minos": minos, "signed": True, "no_v8_xfa": True}


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--native-dir", type=Path)
    parser.add_argument("--require-pdfium", action="store_true")
    parser.add_argument("--report", type=Path, help="保存依赖、体积与校验结果 JSON")
    args = parser.parse_args()
    binary = args.binary.resolve()
    plat = host_platform()
    prefix = args.native_dir or Path(os.environ.get(
        "MDSPDF_NATIVE_DIR", ROOT / "target/native" / plat.triple))
    result = {"binary": str(binary), "bytes": binary.stat().st_size, "target": plat.triple}
    if plat.is_windows:
        result.update(check_windows_binary(binary, prefix, args.require_pdfium))
    elif plat.is_linux:
        result.update(check_linux_binary(binary, prefix, args.require_pdfium))
    else:
        result.update(check_macos_binary(binary, prefix, args.require_pdfium))
    result["passed"] = True
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("PASS:", json.dumps(result, ensure_ascii=False))


if __name__ == "__main__":
    main()
