"""下载并校验 engines.lock 中的完整 PDFium 静态归档。"""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

from check_binary import check_windows_archive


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
    options = dict(line.replace(" ", "").split("=", 1)
                   for line in (directory / "args.gn").read_text().splitlines()
                   if "=" in line)
    for option in dep["options"]:
        key, value = option.split("=", 1)
        if options.get(key) != value:
            raise RuntimeError(f"PDFium 构建参数不匹配：{option}")
    expected_os = '"win"' if "windows" in target else '"linux"'
    if options.get("target_os") != expected_os or options.get("target_cpu") != '"x64"':
        raise RuntimeError(f"PDFium 目标平台不匹配：{target}")
    version = dict(line.split("=", 1) for line in (directory / "VERSION").read_text().splitlines())
    actual = ".".join(version[key] for key in ("MAJOR", "MINOR", "BUILD", "PATCH"))
    if actual != dep["version"]:
        raise RuntimeError(f"PDFium 版本不匹配：{actual}")
    for name in dep["targets"][target]["archives"]:
        path = directory / "lib" / name
        with path.open("rb") as stream:
            if stream.read(8) != b"!<arch>\n":
                raise RuntimeError(f"不是完整静态归档：{path}")
        if "windows" in target:
            check_windows_archive(path)
    if not (directory / "licenses").is_dir():
        raise RuntimeError("PDFium 归档缺少第三方许可证目录")


def install_pdfium(root, prefix, target, dep):
    artifact = dep["targets"][target]
    cache = root / "target/downloads"
    cache.mkdir(parents=True, exist_ok=True)
    archive = cache / artifact["url"].rsplit("/", 1)[1]
    if not archive.exists():
        print(f"下载静态 PDFium {dep['version']} ({target})", flush=True)
        partial = archive.with_suffix(archive.suffix + ".part")
        urllib.request.urlretrieve(artifact["url"], partial)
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
    # Windows 保留原始 COFF/NASM 成员；JPEG 碰撞在本项目 libjpeg 的源码构建侧隔离。
    if not dep["targets"][target].get("isolate_cxx_runtime"):
        return
    # Linux 将 Chromium 自带的 C++ ABI 与 qpdf 使用的 libstdc++ 完整隔离。
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    version = subprocess.check_output(["rustc", "-vV"], text=True)
    host = next(line.removeprefix("host: ") for line in version.splitlines() if line.startswith("host: "))
    objcopy = sysroot / "lib/rustlib" / host / "bin" / ("rust-objcopy.exe" if sys.platform == "win32" else "rust-objcopy")
    if not objcopy.is_file():
        raise RuntimeError("未找到 Rust 自带的 rust-objcopy，请按 rust-toolchain.toml 安装完整工具链")
    renames = {}
    nm = objcopy.with_name("llvm-nm")
    if not nm.is_file():
        raise RuntimeError("请运行 rustup component add llvm-tools")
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
