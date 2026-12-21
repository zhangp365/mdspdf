"""构建固定版本原生静态库；仅用于开发环境，不是运行时依赖。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request

from pdfium_native import check_windows_msvc_version, install_pdfium
from platforms import Platform, ensure_utf8_stdio, host_platform

ROOT = Path(__file__).resolve().parents[1]


def run(*args):
    subprocess.run([str(a) for a in args], check=True)


def ensure_msvc_env():
    if shutil.which("rc.exe"):
        return
    vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    install = subprocess.check_output(
        [
            str(vswhere),
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationPath",
        ],
        text=True,
    ).strip()
    devcmd = Path(install) / "Common7/Tools/VsDevCmd.bat"
    result = subprocess.check_output(f'call "{devcmd}" -arch=x64 >nul && set', shell=True, text=True)
    for line in result.splitlines():
        key, sep, value = line.partition("=")
        if sep and key:
            os.environ[key] = value


def fetch_source(name, dep, cache):
    archive = cache / dep["url"].rsplit("/", 1)[1]
    if not archive.exists():
        print(f"下载 {name} {dep['version']}", flush=True)
        partial = archive.with_suffix(archive.suffix + ".part")
        urllib.request.urlretrieve(dep["url"], partial)
        partial.replace(archive)
    if hashlib.sha256(archive.read_bytes()).hexdigest() != dep["sha256"]:
        raise RuntimeError(f"{archive} SHA-256 不匹配，请移走该缓存后重试")
    sources = ROOT / "target/sources"
    source_root = sources / f"{name}-{dep['version']}"
    if (source_root / "CMakeLists.txt").is_file():
        return source_root

    sources.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=f"unpack-{name}-", dir=sources) as temporary:
        staging = Path(temporary).resolve()
        unpack = staging / "archive"
        unpack.mkdir()
        with tarfile.open(archive) as tar:
            members = tar.getmembers()
            for member in members:
                dest = (unpack / member.name).resolve()
                if not dest.is_relative_to(unpack) or not (member.isfile() or member.isdir()):
                    raise RuntimeError(f"不安全的归档成员：{member.name}")
            tar.extractall(unpack, members=members)

        project_roots = [path for path in unpack.iterdir() if (path / "CMakeLists.txt").is_file()]
        if len(project_roots) != 1:
            raise RuntimeError(f"{archive} 应包含一个带 CMakeLists.txt 的源码目录")

        if (source_root / "CMakeLists.txt").is_file():
            return source_root
        if source_root.exists():
            source_root.rename(staging / "incomplete-source")
        project_roots[0].rename(source_root)
    return source_root


def cmake_options(name, dep, prefix, plat: Platform, macos_minos=None):
    options = [
        "-DCMAKE_BUILD_TYPE=Release",
        f"-DCMAKE_INSTALL_PREFIX={prefix}",
        "-DCMAKE_INSTALL_LIBDIR=lib",
        "-DCMAKE_POSITION_INDEPENDENT_CODE=ON",
        "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
    ]
    if plat.is_windows:
        options += [
            "-DCMAKE_C_COMPILER=cl",
            "-DCMAKE_CXX_COMPILER=cl",
            "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded",
            "-DCMAKE_C_FLAGS_RELEASE=/O2 /DNDEBUG /MT /Gy /Gw",
            "-DCMAKE_CXX_FLAGS_RELEASE=/O2 /DNDEBUG /MT /Gy /Gw",
        ]
    else:
        unix_flags = "-fPIC -ffunction-sections -fdata-sections"
        options += [f"-DCMAKE_C_FLAGS={unix_flags}", f"-DCMAKE_CXX_FLAGS={unix_flags}"]
    if plat.is_macos:
        options += [
            "-DCMAKE_OSX_ARCHITECTURES=arm64",
            f"-DCMAKE_OSX_DEPLOYMENT_TARGET={macos_minos}",
            "-DCMAKE_IGNORE_PREFIX_PATH=/opt/homebrew;/usr/local",
        ]
    if name == "jpeg":
        options += [
            "-DENABLE_SHARED=OFF",
            "-DENABLE_STATIC=ON",
            "-DWITH_TURBOJPEG=OFF",
            "-DWITH_SIMD=OFF",
            "-DWITH_CRT_DLL=OFF",
        ]
        defines = [f"-D{old}={new}" for old, new in dep["symbol_renames"].items()]
        c_flags = ([] if plat.is_windows else ["-fPIC", "-ffunction-sections", "-fdata-sections"]) + defines
        options += ["-DCMAKE_C_FLAGS=" + " ".join(c_flags)]
    if name == "qpdf":
        options += [f"-D{option}" for option in dep["options"]]
        options += [
            f"-DCMAKE_PREFIX_PATH={prefix}",
            "-DBUILD_DOC=OFF",
            "-DINSTALL_EXAMPLES=OFF",
            f"-DZLIB_LIB_PATH={prefix / 'lib' / plat.zlib_lib()}",
            f"-DZLIB_H_PATH={prefix / 'include'}",
            f"-DLIBJPEG_LIB_PATH={prefix / 'lib' / plat.jpeg_lib()}",
            f"-DLIBJPEG_H_PATH={prefix / 'include'}",
            "-DSTATIC_JPEG=ON",
            "-DPKG_CONFIG_EXECUTABLE=PKG_CONFIG_EXECUTABLE-NOTFOUND",
        ]
    return options


def collect_notices(prefix, lock):
    notices = prefix / "licenses"
    notices.mkdir(exist_ok=True)
    for name in ("qpdf", "zlib", "jpeg"):
        source = ROOT / "target/sources" / f"{name}-{lock[name]['version']}"
        for pattern in ("LICENSE*", "NOTICE*", "README.ijg", "README"):
            for path in source.glob(pattern):
                if path.is_file():
                    shutil.copy2(path, notices / f"{name}-{path.name}")


def native_fingerprint(plat: Platform, with_qpdf_cli: bool) -> str:
    digest = hashlib.sha256()
    digest.update(f"{plat.triple}:{int(with_qpdf_cli)}\n".encode("utf-8"))
    for rel in ("engines.lock", "xtask/native.py", "xtask/pdfium_native.py"):
        digest.update((ROOT / rel).read_bytes())
    return digest.hexdigest()


def is_native_ready(prefix: Path, plat: Platform, with_qpdf_cli: bool, fingerprint: str) -> bool:
    stamp = prefix / ".mdspdf-native.sha256"
    if not stamp.is_file() or stamp.read_text(encoding="utf-8").strip() != fingerprint:
        return False
    required = [
        prefix / "pdfium/lib" / plat.pdfium_primary,
        prefix / "pdfium/args.gn",
        prefix / "pdfium/licenses",
        prefix / "lib" / plat.qpdf_lib(),
        prefix / "lib" / plat.zlib_lib(),
        prefix / "lib" / plat.jpeg_lib(),
        prefix / "licenses",
    ]
    if with_qpdf_cli:
        required.append(ROOT / "target/native-build" / plat.triple / "qpdf/qpdf" / plat.exe_name("qpdf"))
    return all(path.exists() for path in required)


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 2, 8))
    parser.add_argument("--with-qpdf-cli", action="store_true", help="同时构建同版本 qpdf CLI，仅用于检查入口对照验收")
    parser.add_argument("--only-pdfium", action="store_true", help="只下载校验静态 PDFium，复用已构建的 qpdf")
    parser.add_argument("--force", action="store_true", help="忽略就绪指纹强制重编原生库")
    args = parser.parse_args()
    plat = host_platform()
    prefix = Path(os.environ.get("MDSPDF_NATIVE_DIR", ROOT / "target/native" / plat.triple)).resolve()
    fingerprint = native_fingerprint(plat, args.with_qpdf_cli)
    if not args.force and not args.only_pdfium and is_native_ready(prefix, plat, args.with_qpdf_cli, fingerprint):
        print(f"复用已就绪原生库：{prefix}", flush=True)
        return
    if plat.is_windows:
        ensure_msvc_env()
    cache = ROOT / "target/downloads"
    cache.mkdir(parents=True, exist_ok=True)
    lock = json.loads((ROOT / "engines.lock").read_text(encoding="utf-8"))
    if plat.is_windows:
        check_windows_msvc_version(lock["pdfium"]["targets"][plat.triple]["minimum_msvc"])
    install_pdfium(ROOT, prefix, plat.triple, lock["pdfium"])
    if args.only_pdfium:
        return
    macos_minos = lock["pdfium"]["targets"][plat.triple].get("macos_minos")
    for name in ("zlib", "jpeg", "qpdf"):
        dep = lock[name]
        source_root = fetch_source(name, dep, cache)
        build = ROOT / "target/native-build" / plat.triple / name
        options = cmake_options(name, dep, prefix, plat, macos_minos=macos_minos)
        run("cmake", "--fresh", "-S", source_root, "-B", build, "-G", "Ninja", *options)
        targets = ["--target", "libqpdf"] if name == "qpdf" else []
        if name == "qpdf" and args.with_qpdf_cli:
            targets.append("qpdf")
        run("cmake", "--build", build, "--parallel", args.jobs, *targets)
        component = ["--component", "dev"] if name == "qpdf" else []
        run("cmake", "--install", build, *component)
    collect_notices(prefix, lock)
    (prefix / ".mdspdf-native.sha256").write_text(fingerprint + "\n", encoding="utf-8")
    print(f"原生库就绪：{prefix}")


if __name__ == "__main__":
    main()
