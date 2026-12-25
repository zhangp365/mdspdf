"""三平台目标描述的唯一来源。"""
from __future__ import annotations

from dataclasses import dataclass
import platform
import sys
from typing import Callable


def _windows_archive(name: str) -> str:
    return f"{name}.lib"


def _unix_archive(name: str) -> str:
    return f"lib{name}.a"


@dataclass(frozen=True)
class Platform:
    triple: str
    os: str
    cpu: str
    archive: Callable[[str], str]
    pdfium_primary: str
    executable: str
    package_ext: str

    @property
    def is_windows(self) -> bool:
        return self.os == "win"

    @property
    def is_linux(self) -> bool:
        return self.os == "linux"

    @property
    def is_macos(self) -> bool:
        return self.os == "mac"

    def exe_name(self, name: str) -> str:
        return f"{name}.exe" if self.is_windows else name

    def qpdf_lib(self) -> str:
        return self.archive("qpdf")

    def zlib_lib(self) -> str:
        return self.archive("zlibstatic" if self.is_windows else "z")

    def jpeg_lib(self) -> str:
        return self.archive("jpeg-static" if self.is_windows else "jpeg")


WINDOWS_X64 = Platform(
    triple="x86_64-pc-windows-msvc",
    os="win",
    cpu="x64",
    archive=_windows_archive,
    pdfium_primary="pdfium.lib",
    executable="mdspdf.exe",
    package_ext=".zip",
)
LINUX_X64 = Platform(
    triple="x86_64-unknown-linux-gnu",
    os="linux",
    cpu="x64",
    archive=_unix_archive,
    pdfium_primary="libpdfium.a",
    executable="mdspdf",
    package_ext=".tar.gz",
)
LINUX_ARM64 = Platform(
    triple="aarch64-unknown-linux-gnu",
    os="linux",
    cpu="arm64",
    archive=_unix_archive,
    pdfium_primary="libpdfium.a",
    executable="mdspdf",
    package_ext=".tar.gz",
)
MACOS_ARM64 = Platform(
    triple="aarch64-apple-darwin",
    os="mac",
    cpu="arm64",
    archive=_unix_archive,
    pdfium_primary="libpdfium.a",
    executable="mdspdf",
    package_ext=".tar.gz",
)

PLATFORMS = {p.triple: p for p in (WINDOWS_X64, LINUX_X64, LINUX_ARM64, MACOS_ARM64)}


def host_platform(system: str | None = None, machine: str | None = None) -> Platform:
    plat = sys.platform if system is None else system
    arch = (platform.machine() if machine is None else machine).lower()
    if plat == "win32" and arch in ("amd64", "x86_64"):
        return WINDOWS_X64
    if plat.startswith("linux") and arch in ("x86_64", "amd64"):
        return LINUX_X64
    if plat.startswith("linux") and arch in ("aarch64", "arm64"):
        return LINUX_ARM64
    if plat == "darwin" and arch in ("arm64", "aarch64"):
        return MACOS_ARM64
    raise RuntimeError(f"不支持的宿主平台：{plat} ({arch})")


def resolve_platform(triple: str | None = None) -> Platform:
    if triple is None:
        return host_platform()
    if triple not in PLATFORMS:
        raise RuntimeError(f"不支持的目标平台：{triple}")
    return PLATFORMS[triple]


def ensure_utf8_stdio() -> None:
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8", errors="replace")
