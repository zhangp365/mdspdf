"""Windows 控制台代码页 936 与 65001 下的中文显示实测（真实控制台句柄 + 管道重定向）。"""
from __future__ import annotations

import argparse
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
STD_OUTPUT_HANDLE = -11
STD_ERROR_HANDLE = -12


class _Coord(ctypes.Structure):
    _fields_ = [("X", ctypes.c_short), ("Y", ctypes.c_short)]


class _SmallRect(ctypes.Structure):
    _fields_ = [
        ("Left", ctypes.c_short),
        ("Top", ctypes.c_short),
        ("Right", ctypes.c_short),
        ("Bottom", ctypes.c_short),
    ]


class _ConsoleScreenBufferInfo(ctypes.Structure):
    _fields_ = [
        ("dwSize", _Coord),
        ("dwCursorPosition", _Coord),
        ("wAttributes", wintypes.WORD),
        ("srWindow", _SmallRect),
        ("dwMaximumWindowSize", _Coord),
    ]


def verify_pipe_mode(binary: Path, sample_pdf: Path, cp: int, tmp_dir: Path) -> dict:
    checks = [
        ("help", ["--help"], "Agent-oriented PDF CLI", 0),
        ("version", ["--version"], "uses system binary on demand", 0),
        ("info", ["info", str(sample_pdf)], "Pages needing OCR", 0),
        ("info_json", ["info", str(sample_pdf), "--json"], '"status":"ok"', 0),
        ("unicode_error", ["info", "--unknown_中文"], "--unknown_中文", 2),
    ]
    results = []
    for name, cli_args, needle, expected_exit in checks:
        bat = tmp_dir / f"pipe-{cp}-{name}.cmd"
        quoted = " ".join(f'"{a}"' for a in cli_args)
        encoding = "gbk" if cp == 936 else "utf-8"
        bat.write_text(f'@echo off\r\nchcp {cp} >nul\r\n"{binary}" {quoted}\r\n', encoding=encoding)
        proc = subprocess.run(["cmd", "/c", str(bat)], capture_output=True, timeout=30)
        text = (proc.stdout + proc.stderr).decode("utf-8")
        ok = proc.returncode == expected_exit and "\ufffd" not in text and needle in text
        if not ok:
            raise RuntimeError(f"CP{cp} 管道模式失败 {name}: rc={proc.returncode} text={text[:200]!r} err={proc.stderr!r}")
        results.append({"case": name, "passed": True})
    return {"codepage": cp, "mode": "pipe_utf8", "cases": results, "passed": True}


def read_console_buffer(kernel32, handle) -> str:
    info = _ConsoleScreenBufferInfo()
    if not kernel32.GetConsoleScreenBufferInfo(handle, ctypes.byref(info)):
        raise RuntimeError(f"GetConsoleScreenBufferInfo 失败：{ctypes.get_last_error()}")
    width = int(info.dwSize.X)
    lines = max(1, int(info.dwCursorPosition.Y) + 1)
    total = width * min(lines, 120)
    buf = ctypes.create_unicode_buffer(total)
    read = wintypes.DWORD(0)
    origin = _Coord(0, 0)
    if not kernel32.ReadConsoleOutputCharacterW(handle, buf, total, origin, ctypes.byref(read)):
        raise RuntimeError(f"ReadConsoleOutputCharacterW 失败：{ctypes.get_last_error()}")
    return buf.value[: read.value]


def run_console_worker(binary: Path, sample_pdf: Path, cp: int, out_json: Path):
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.FreeConsole()
    if not kernel32.AllocConsole():
        raise RuntimeError(f"AllocConsole 失败：{ctypes.get_last_error()}")
    if not kernel32.SetConsoleOutputCP(cp) or not kernel32.SetConsoleCP(cp):
        raise RuntimeError(f"SetConsoleCP({cp}) 失败：{ctypes.get_last_error()}")
    actual_cp = int(kernel32.GetConsoleOutputCP())
    out_handle = kernel32.GetStdHandle(STD_OUTPUT_HANDLE)
    err_handle = kernel32.GetStdHandle(STD_ERROR_HANDLE)
    res_info = subprocess.run([str(binary), "info", str(sample_pdf)], timeout=30)
    res_help = subprocess.run([str(binary), "--version"], timeout=30)
    res_err = subprocess.run([str(binary), "info", "--unknown_中文"], timeout=30)
    screen = read_console_buffer(kernel32, out_handle)
    err_screen = read_console_buffer(kernel32, err_handle)
    combined = screen + "\n" + err_screen
    needles = ["Pages needing OCR", "Title:", "uses system binary on demand", "--unknown_中文"]
    missing = [n for n in needles if n not in combined]
    payload = {
        "requested_codepage": cp,
        "actual_output_codepage": actual_cp,
        "info_exit": res_info.returncode,
        "version_exit": res_help.returncode,
        "error_exit": res_err.returncode,
        "expected_chinese_found": [n for n in needles if n in combined],
        "missing": missing,
        "has_replacement_char": "\ufffd" in combined,
        "passed": (
            actual_cp == cp
            and res_info.returncode == 0
            and res_help.returncode == 0
            and res_err.returncode == 2
            and not missing
            and "\ufffd" not in combined
        ),
    }
    out_json.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def verify_real_console(binary: Path, sample_pdf: Path, cp: int, tmp_dir: Path) -> dict:
    out_json = tmp_dir / f"console-cp-{cp}.json"
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 0
    proc = subprocess.run(
        [
            sys.executable,
            __file__,
            "--console-worker",
            "--binary",
            str(binary),
            "--sample-pdf",
            str(sample_pdf),
            "--codepage",
            str(cp),
            "--report",
            str(out_json),
        ],
        creationflags=subprocess.CREATE_NEW_CONSOLE,
        startupinfo=startup,
        timeout=30,
    )
    if proc.returncode != 0 or not out_json.is_file():
        raise RuntimeError(f"CP{cp} 真实控制台验证子进程失败：rc={proc.returncode}")
    result = json.loads(out_json.read_text(encoding="utf-8"))
    if not result.get("passed"):
        raise RuntimeError(f"CP{cp} 真实控制台中文显示校验未通过：{result}")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--sample-pdf", type=Path, default=ROOT / "assets/probe.pdf")
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--console-worker", action="store_true")
    parser.add_argument("--codepage", type=int)
    args = parser.parse_args()

    if os.name != "nt":
        raise RuntimeError("控制台代码页 936/65001 验证仅适用于 Windows")
    if args.console_worker:
        run_console_worker(args.binary.resolve(), args.sample_pdf.resolve(), args.codepage, args.report.resolve())
        return

    with tempfile.TemporaryDirectory(prefix="mdspdf-cp-中文-") as td:
        tmp_dir = Path(td)
        zh_pdf = tmp_dir / "中文 样本 报告.pdf"
        shutil.copyfile(args.sample_pdf.resolve(), zh_pdf)
        checks = []
        for cp in (936, 65001):
            pipe_res = verify_pipe_mode(args.binary.resolve(), zh_pdf, cp, tmp_dir)
            console_res = verify_real_console(args.binary.resolve(), zh_pdf, cp, tmp_dir)
            checks.append({"codepage": cp, "pipe": pipe_res, "real_console": console_res, "passed": True})

    report = {
        "schema_version": 1,
        "target": "x86_64-pc-windows-msvc",
        "codepages": checks,
        "passed": all(item["passed"] for item in checks),
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("PASS:", json.dumps(report, ensure_ascii=False))


if __name__ == "__main__":
    main()
