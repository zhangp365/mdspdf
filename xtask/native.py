"""构建固定版本原生静态库；仅用于开发环境，不是运行时依赖。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import urllib.request

from pdfium_native import check_windows_msvc_version, install_pdfium

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = sys.platform == "win32"
TARGET = "x86_64-pc-windows-msvc" if WINDOWS else "x86_64-unknown-linux-gnu"


def run(*args):
    subprocess.run([str(a) for a in args], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 2, 8))
    parser.add_argument("--with-qpdf-cli", action="store_true", help="同时构建同版本 qpdf CLI，仅用于检查入口对照验收")
    parser.add_argument("--only-pdfium", action="store_true", help="只下载校验静态 PDFium，复用已构建的 qpdf")
    args = parser.parse_args()
    if WINDOWS and not shutil.which("rc.exe"):
        vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
        install = subprocess.check_output([str(vswhere), "-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"], text=True).strip()
        devcmd = Path(install) / "Common7/Tools/VsDevCmd.bat"
        result = subprocess.check_output(f'call "{devcmd}" -arch=x64 >nul && set', shell=True, text=True)
        for line in result.splitlines():
            key, sep, value = line.partition("=")
            if sep and key:
                os.environ[key] = value
    prefix = Path(os.environ.get("MDSPDF_NATIVE_DIR", ROOT / "target/native" / TARGET)).resolve()
    cache = ROOT / "target/downloads"
    cache.mkdir(parents=True, exist_ok=True)
    lock = json.loads((ROOT / "engines.lock").read_text(encoding="utf-8"))
    if WINDOWS:
        check_windows_msvc_version(lock["pdfium"]["targets"][TARGET]["minimum_msvc"])
    install_pdfium(ROOT, prefix, TARGET, lock["pdfium"])
    if args.only_pdfium:
        return
    for name in ("zlib", "jpeg", "qpdf"):
        dep = lock[name]
        archive = cache / dep["url"].rsplit("/", 1)[1]
        if not archive.exists():
            print(f"下载 {name} {dep['version']}", flush=True)
            partial = archive.with_suffix(archive.suffix + ".part")
            urllib.request.urlretrieve(dep["url"], partial)
            partial.replace(archive)
        if hashlib.sha256(archive.read_bytes()).hexdigest() != dep["sha256"]:
            raise RuntimeError(f"{archive} SHA-256 不匹配，请移走该缓存后重试")
        source_root = ROOT / "target/sources" / f"{name}-{dep['version']}"
        # Python 3.10 也可运行：自行限制所有归档路径并拒绝链接。
        if not source_root.exists():
            with tarfile.open(archive) as tar:
                members = tar.getmembers()
                top = members[0].name.split("/")[0]
                unpack = ROOT / "target/sources" / f"unpack-{name}"
                unpack.mkdir(parents=True, exist_ok=True)
                for member in members:
                    dest = (unpack / member.name).resolve()
                    if not dest.is_relative_to(unpack.resolve()) or member.issym() or member.islnk():
                        raise RuntimeError(f"不安全的归档成员：{member.name}")
                tar.extractall(unpack, members=members)
                (unpack / top).rename(source_root)
        build = ROOT / "target/native-build" / TARGET / name
        options = [
            "-DCMAKE_BUILD_TYPE=Release", f"-DCMAKE_INSTALL_PREFIX={prefix}",
            "-DCMAKE_INSTALL_LIBDIR=lib", "-DCMAKE_POSITION_INDEPENDENT_CODE=ON",
            "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
        ]
        if WINDOWS:
            options += ["-DCMAKE_C_COMPILER=cl", "-DCMAKE_CXX_COMPILER=cl", "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded", "-DCMAKE_C_FLAGS_RELEASE=/O2 /DNDEBUG /MT", "-DCMAKE_CXX_FLAGS_RELEASE=/O2 /DNDEBUG /MT"]
        else:
            # qpdf 的静态 object target 会主动关闭 PIC；显式旗标保证可链接 Rust PIE。
            options += ["-DCMAKE_C_FLAGS=-fPIC", "-DCMAKE_CXX_FLAGS=-fPIC"]
        if name == "jpeg":
            options += ["-DENABLE_SHARED=OFF", "-DENABLE_STATIC=ON", "-DWITH_TURBOJPEG=OFF", "-DWITH_SIMD=OFF", "-DWITH_CRT_DLL=OFF"]
            # PDFium 的 Chromium JPEG 遗漏了这两个内部数据表的前缀。
            # 从本项目源码构建侧隔离，避免修改上游 COFF/NASM 归档。
            defines = [f"-D{old}={new}" for old, new in dep["symbol_renames"].items()]
            options += ["-DCMAKE_C_FLAGS=" + " ".join(([] if WINDOWS else ["-fPIC"]) + defines)]
        if name == "qpdf":
            options += [f"-D{option}" for option in dep["options"]]
            options += [
                f"-DCMAKE_PREFIX_PATH={prefix}", "-DBUILD_DOC=OFF", "-DINSTALL_EXAMPLES=OFF",
                f"-DZLIB_LIB_PATH={prefix / 'lib' / ('zlibstatic.lib' if WINDOWS else 'libz.a')}",
                f"-DZLIB_H_PATH={prefix / 'include'}",
                f"-DLIBJPEG_LIB_PATH={prefix / 'lib' / ('jpeg-static.lib' if WINDOWS else 'libjpeg.a')}",
                f"-DLIBJPEG_H_PATH={prefix / 'include'}", "-DSTATIC_JPEG=ON",
                # 不让 pkg-config 意外选择宿主的动态依赖。
                "-DPKG_CONFIG_EXECUTABLE=PKG_CONFIG_EXECUTABLE-NOTFOUND",
            ]
        run("cmake", "--fresh", "-S", source_root, "-B", build, "-G", "Ninja", *options)
        targets = ["--target", "libqpdf"] if name == "qpdf" else []
        if name == "qpdf" and args.with_qpdf_cli:
            targets.append("qpdf")
        run("cmake", "--build", build, "--parallel", args.jobs, *targets)
        component = ["--component", "dev"] if name == "qpdf" else []
        run("cmake", "--install", build, *component)
    # 与构建使用的源码一起保留许可证，便于后续发行材料收集。
    notices = prefix / "licenses"
    notices.mkdir(exist_ok=True)
    for name in ("qpdf", "zlib", "jpeg"):
        source = ROOT / "target/sources" / f"{name}-{lock[name]['version']}"
        for pattern in ("LICENSE*", "NOTICE*", "README.ijg", "README"):
            for path in source.glob(pattern):
                if path.is_file():
                    shutil.copy2(path, notices / f"{name}-{path.name}")
    print(f"原生库就绪：{prefix}")


if __name__ == "__main__":
    main()
