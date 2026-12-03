"""下载并校验 engines.lock 中的完整 PDFium 静态归档。"""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tarfile
import tempfile
import urllib.request

from check_binary import check_windows_archive
from platforms import host_platform, resolve_platform

REQUIRED_PDFIUM_SYMBOLS = (
    "FPDF_InitLibrary",
    "FPDF_LoadDocument",
    "FPDF_LoadMemDocument64",
    "FPDF_LoadCustomDocument",
    "FPDF_GetLastError",
    "FPDF_GetPageCount",
    "FPDF_CloseDocument",
    "FPDF_LoadPage",
    "FPDF_ClosePage",
    "FPDF_GetPageWidthF",
    "FPDF_GetPageHeightF",
    "FPDF_GetPageBoundingBox",
    "FPDFPage_GetMediaBox",
    "FPDFPage_GetCropBox",
    "FPDFPage_GetRotation",
    "FPDFText_LoadPage",
    "FPDFText_ClosePage",
    "FPDFText_CountChars",
    "FPDFText_GetUnicode",
    "FPDFText_GetText",
    "FPDFText_GetTextObject",
    "FPDFText_IsGenerated",
    "FPDFText_IsHyphen",
    "FPDFText_HasUnicodeMapError",
    "FPDFText_GetFontSize",
    "FPDFText_GetMatrix",
    "FPDFText_GetFontInfo",
    "FPDFText_GetFontWeight",
    "FPDFText_GetCharAngle",
    "FPDFText_GetCharBox",
    "FPDFText_GetLooseCharBox",
    "FPDFText_GetCharOrigin",
    "FPDFText_GetFillColor",
    "FPDFText_GetStrokeColor",
    "FPDFTextObj_GetTextRenderMode",
    "FPDFPage_CountObjects",
    "FPDFPage_GetObject",
    "FPDFPageObj_GetType",
    "FPDFPageObj_GetIsActive",
    "FPDFPageObj_GetBounds",
    "FPDFPageObj_GetMatrix",
    "FPDFPageObj_GetClipPath",
    "FPDFClipPath_CountPaths",
    "FPDFClipPath_CountPathSegments",
    "FPDFClipPath_GetPathSegment",
    "FPDFPageObj_HasTransparency",
    "FPDFPageObj_GetFillColor",
    "FPDFPageObj_GetStrokeColor",
    "FPDFPageObj_GetStrokeWidth",
    "FPDFPageObj_GetDashCount",
    "FPDFPath_CountSegments",
    "FPDFPath_GetPathSegment",
    "FPDFPathSegment_GetPoint",
    "FPDFPathSegment_GetType",
    "FPDFPathSegment_GetClose",
    "FPDFPath_GetDrawMode",
    "FPDFImageObj_GetImagePixelSize",
    "FPDFFormObj_CountObjects",
    "FPDFFormObj_GetObject",
    "FPDFLink_Enumerate",
    "FPDFLink_GetAnnotRect",
    "FPDFLink_GetAction",
    "FPDFAction_GetType",
    "FPDFAction_GetURIPath",
    "FPDFBitmap_Create",
    "FPDFBitmap_Destroy",
    "FPDFBitmap_GetBuffer",
    "FPDFBitmap_GetStride",
    "FPDFBitmap_FillRect",
    "FPDF_RenderPageBitmap",
)


def parse_version(text):
    parts = [int(part) for part in re.findall(r"\d+", text)]
    if len(parts) < 2:
        raise RuntimeError(f"无法解析版本号：{text}")
    return tuple(parts[:2])


def detect_msvc_toolset_version(env=None, cl_output=None):
    environ = os.environ if env is None else env
    candidates = []
    vc_tools = environ.get("VCToolsVersion")
    if vc_tools:
        candidates.append(parse_version(vc_tools))
    for key in ("LIB", "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS", "RUSTFLAGS", "PATH"):
        for match in re.finditer(r"MSVC[/\\](\d+)\.(\d+)", environ.get(key, ""), re.IGNORECASE):
            candidates.append((int(match.group(1)), int(match.group(2))))
    banner = cl_output
    if banner is None and not candidates and shutil.which("cl.exe"):
        result = subprocess.run(["cl.exe"], capture_output=True, text=True, errors="replace")
        banner = result.stdout + "\n" + result.stderr
    if banner:
        match = re.search(r"Version\s+(\d+)\.(\d+)", banner, re.IGNORECASE)
        if match:
            major, minor = int(match.group(1)), int(match.group(2))
            if major >= 19:
                candidates.append((major - 5, minor))
    return max(candidates) if candidates else None


def check_windows_msvc_version(minimum, env=None, cl_output=None):
    required = parse_version(minimum)
    actual = detect_msvc_toolset_version(env=env, cl_output=cl_output)
    if actual is None:
        raise RuntimeError(f"未检测到 MSVC 工具集版本，静态 PDFium 需要 MSVC >= {minimum}")
    if actual < required:
        found = f"{actual[0]}.{actual[1]}"
        raise RuntimeError(
            f"MSVC 工具集版本过低：检测到 {found}，静态 PDFium 要求 >= {minimum}；"
            "请升级 Visual Studio 2022 (>=17.14) / windows-2025，或在 LIB / RUSTFLAGS 中指向隔离的 14.44+ 静态库"
        )
    return actual


def find_rust_tool(name):
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    version = subprocess.check_output(["rustc", "-vV"], text=True)
    host = next(line.removeprefix("host: ") for line in version.splitlines() if line.startswith("host: "))
    filename = host_platform().exe_name(name)
    tool = sysroot / "lib/rustlib" / host / "bin" / filename
    if not tool.is_file():
        raise RuntimeError(f"未找到 Rust 工具链中的 {filename}，请运行 rustup component add llvm-tools")
    return tool


def check_required_symbols(
    archive,
    symbols=REQUIRED_PDFIUM_SYMBOLS,
    nm_output=None,
    strip_leading_underscore=False,
):
    output = nm_output
    if output is None:
        nm = find_rust_tool("llvm-nm")
        output = subprocess.check_output(
            [str(nm), "--extern-only", "--defined-only", "--format=posix", str(archive)],
            text=True,
            errors="replace",
        )
    defined = set()
    for line in output.splitlines():
        fields = line.split()
        if len(fields) >= 2 and len(fields[1]) == 1 and fields[1].isalpha():
            name = fields[0]
            if strip_leading_underscore and name.startswith("_"):
                name = name[1:]
            defined.add(name)
    missing = [symbol for symbol in symbols if symbol not in defined]
    if missing:
        raise RuntimeError(f"PDFium 静态归档 {archive} 缺少必需 FFI 符号：{', '.join(missing)}")


def max_macho_archive_minos(archive_path):
    data = archive_path.read_bytes()
    if data[:8] != b"!<arch>\n":
        raise RuntimeError(f"不是静态归档：{archive_path}")
    pos = 8
    versions = []
    while pos + 60 <= len(data):
        header = data[pos : pos + 60]
        name = header[:16].decode("ascii", errors="replace").strip()
        size = int(header[48:58].decode("ascii").strip())
        obj_start = pos + 60
        obj_size = size
        if name.startswith("#1/"):
            name_len = int(name[3:])
            obj_start += name_len
            obj_size -= name_len
        obj = data[obj_start : obj_start + obj_size]
        if len(obj) >= 32 and struct.unpack("<I", obj[:4])[0] == 0xFEEDFACF:
            ncmds = struct.unpack("<I", obj[16:20])[0]
            offset = 32
            for _ in range(ncmds):
                if offset + 8 > len(obj):
                    break
                cmd, cmdsize = struct.unpack("<II", obj[offset : offset + 8])
                if cmd == 0x32 and offset + 20 <= len(obj):
                    _, minos, _ = struct.unpack("<III", obj[offset + 8 : offset + 20])
                    versions.append((minos >> 16, (minos >> 8) & 0xFF))
                elif cmd == 0x24 and offset + 16 <= len(obj):
                    minos, _ = struct.unpack("<II", obj[offset + 8 : offset + 16])
                    versions.append((minos >> 16, (minos >> 8) & 0xFF))
                offset += cmdsize
        pos += 60 + size + (size % 2)
    if not versions:
        raise RuntimeError(f"未在 Mach-O 静态归档中读到 minos：{archive_path}")
    return max(versions)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def extract_static(archive, destination):
    """拒绝链接、设备及路径穿越，只接受普通文件和目录。"""
    with tarfile.open(archive) as tar:
        members = tar.getmembers()
        for member in members:
            path = (destination / member.name).resolve()
            if (not path.is_relative_to(destination.resolve())
                    or not (member.isfile() or member.isdir())):
                raise RuntimeError(f"不安全的归档成员：{member.name}")
            if path.suffix.lower() in (".dll", ".so", ".dylib") or ".so." in path.name:
                raise RuntimeError(f"静态归档混入动态库：{member.name}")
        tar.extractall(destination, members=members)


def validate_package(directory, dep, target):
    plat = resolve_platform(target)
    artifact = dep["targets"][target]
    options = dict(line.replace(" ", "").split("=", 1)
                   for line in (directory / "args.gn").read_text().splitlines()
                   if "=" in line)
    for option in dep["options"]:
        key, value = option.split("=", 1)
        if options.get(key) != value:
            raise RuntimeError(f"PDFium 构建参数不匹配：{option}")
    if options.get("target_os") != f'"{plat.os}"' or options.get("target_cpu") != f'"{plat.cpu}"':
        raise RuntimeError(f"PDFium 目标平台不匹配：{target}")
    if plat.is_macos and not artifact.get("isolate_cxx_runtime"):
        if options.get("use_custom_libcxx") != "false":
            raise RuntimeError("macOS PDFium 归档必须满足 use_custom_libcxx=false")
    version = dict(line.split("=", 1) for line in (directory / "VERSION").read_text().splitlines())
    actual = ".".join(version[key] for key in ("MAJOR", "MINOR", "BUILD", "PATCH"))
    if actual != dep["version"]:
        raise RuntimeError(f"PDFium 版本不匹配：{actual}")
    for name in artifact["archives"]:
        path = directory / "lib" / name
        with path.open("rb") as stream:
            if stream.read(8) != b"!<arch>\n":
                raise RuntimeError(f"不是完整静态归档：{path}")
        if plat.is_windows:
            check_windows_archive(path)
        if plat.is_macos and "macos_minos" in artifact:
            actual_minos = max_macho_archive_minos(path)
            if actual_minos > parse_version(artifact["macos_minos"]):
                raise RuntimeError(
                    f"PDFium 归档 minos {actual_minos} 高于锁定基线 {artifact['macos_minos']}"
                )
    check_required_symbols(
        directory / "lib" / plat.pdfium_primary,
        strip_leading_underscore=plat.is_macos,
    )
    if not (directory / "licenses").is_dir():
        raise RuntimeError("PDFium 归档缺少第三方许可证目录")


def install_pdfium(root, prefix, target, dep):
    artifact = dep["targets"][target]
    cache = root / "target/downloads"
    cache.mkdir(parents=True, exist_ok=True)
    url = os.environ.get("MDSPDF_PDFIUM_URL") or artifact["url"]
    archive = cache / artifact["url"].rsplit("/", 1)[1]
    if not archive.exists():
        print(f"下载静态 PDFium {dep['version']} ({target})", flush=True)
        partial = archive.with_suffix(archive.suffix + ".part")
        urllib.request.urlretrieve(url, partial)
        if sha256(partial) != artifact["sha256"]:
            raise RuntimeError(f"{partial} SHA-256 不匹配")
        partial.replace(archive)
    if sha256(archive) != artifact["sha256"]:
        raise RuntimeError(f"{archive} SHA-256 不匹配，请移走该缓存后重试")
    prefix.mkdir(parents=True, exist_ok=True)
    # 临时目录明确位于指定原生库目录内，自动清理只作用于该目录。
    with tempfile.TemporaryDirectory(prefix="pdfium-", dir=prefix) as temporary:
        staging = Path(temporary)
        assert staging.resolve().is_relative_to(prefix.resolve())
        extract_static(archive, staging)
        validate_package(staging, dep, target)
        isolate_symbols(staging, dep, target)
        destination = prefix / "pdfium"
        if destination.exists():
            if not destination.resolve().is_relative_to(prefix.resolve()):
                raise RuntimeError(f"拒绝清理原生库目录以外的路径：{destination}")
            shutil.rmtree(destination)
        shutil.copytree(staging, destination)
    print(f"静态 PDFium 就绪：{prefix / 'pdfium'}", flush=True)


def isolate_symbols(directory, dep, target):
    if not dep["targets"][target].get("isolate_cxx_runtime"):
        return
    objcopy = find_rust_tool("rust-objcopy")
    nm = find_rust_tool("llvm-nm")
    renames = {}
    for name in ("libc++.a", "libc++abi.a"):
        symbols = subprocess.check_output(
            [str(nm), "--extern-only", "--defined-only", "--format=posix",
             str(directory / "lib" / name)], text=True)
        for line in symbols.splitlines():
            fields = line.split()
            if len(fields) >= 2 and len(fields[1]) == 1 and fields[1].isalpha():
                renames[fields[0]] = f"mdspdf_pdfium_{fields[0]}"
    if not renames:
        raise RuntimeError("未读到 PDFium C++ 运行库符号，拒绝安装未隔离的归档")
    mapping = directory / "symbol-renames.txt"
    mapping.write_text("".join(f"{old} {new}\n" for old, new in sorted(renames.items())), encoding="utf-8")
    for name in dep["targets"][target]["archives"]:
        archive = directory / "lib" / name
        subprocess.run([str(objcopy), f"--redefine-syms={mapping}", str(archive)], check=True)
    (directory / "mdspdf-patches.json").write_text(
        json.dumps({"source_sha256": dep["targets"][target]["sha256"],
                    "symbol_renames": renames}, indent=2) + "\n", encoding="utf-8")
