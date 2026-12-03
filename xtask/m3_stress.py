"""M3 并发压力、中途取消、强杀清理、磁盘写满与残留检查。"""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import ctypes
import errno
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time

if os.name != "nt":
    import resource

from platforms import ensure_utf8_stdio, host_platform

ROOT = Path(__file__).resolve().parents[1]
TH32CS_SNAPPROCESS = 0x00000002
INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value


class _WinProcessEntry32W(ctypes.Structure):
    _fields_ = [
        ("dwSize", ctypes.c_uint32),
        ("cntUsage", ctypes.c_uint32),
        ("th32ProcessID", ctypes.c_uint32),
        ("th32DefaultHeapID", ctypes.c_size_t),
        ("th32ModuleID", ctypes.c_uint32),
        ("cntThreads", ctypes.c_uint32),
        ("th32ParentProcessID", ctypes.c_uint32),
        ("pcPriClassBase", ctypes.c_int32),
        ("dwFlags", ctypes.c_uint32),
        ("szExeFile", ctypes.c_wchar * 260),
    ]


class _WinMemoryCounters(ctypes.Structure):
    _fields_ = [
        ("cb", ctypes.c_uint32),
        ("PageFaultCount", ctypes.c_uint32),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


def win_process_peak_mb(handle):
    if os.name != "nt":
        return 0.0
    counters = _WinMemoryCounters()
    counters.cb = ctypes.sizeof(counters)
    kernel32 = ctypes.windll.kernel32
    ok = kernel32.K32GetProcessMemoryInfo(
        ctypes.c_void_p(int(handle)),
        ctypes.byref(counters),
        counters.cb,
    )
    if not ok:
        return 0.0
    return counters.PeakWorkingSetSize / (1024 * 1024)


def build_sample_inputs(work_dir: Path):
    probe = ROOT / "assets/probe.pdf"
    base_pdf = work_dir / "base.pdf"
    shutil.copyfile(probe, base_pdf)
    pw_file = work_dir / "pw.txt"
    pw_file.write_text("stress-secret-2026\n", encoding="utf-8")
    large_md = work_dir / "large.md"
    large_md.write_text(
        "# 并发取消与强杀测试\n\n"
        + "| 字段 | 数值 | 说明 |\n| --- | --- | --- |\n| 样本 | 12345 | 压力测试数据 |\n\n"
        * 120_000,
        encoding="utf-8",
    )
    return base_pdf, pw_file, large_md


def isolated_env(tmp_dir: Path):
    env = dict(os.environ)
    env["TMPDIR"] = str(tmp_dir)
    env["TEMP"] = str(tmp_dir)
    env["TMP"] = str(tmp_dir)
    return env


def run_one_task(binary: Path, kind: int, out_dir: Path, tag: str, base_pdf: Path, multi_pdf: Path, pw_file: Path, env: dict):
    if kind == 0:
        out = out_dir / f"{tag}.md"
        args = [str(binary), str(multi_pdf), "-o", str(out), "--json"]
    elif kind == 1:
        out = out_dir / f"{tag}.pdf"
        args = [str(binary), "merge", str(base_pdf), str(multi_pdf), "-o", str(out), "--json"]
    elif kind == 2:
        out = out_dir / f"{tag}-parts"
        args = [str(binary), "split", str(multi_pdf), "-o", str(out), "--json"]
    elif kind == 3:
        out = out_dir / f"{tag}-enc.pdf"
        args = [str(binary), "encrypt", str(base_pdf), "--password-file", str(pw_file), "-o", str(out), "--json"]
    else:
        out = out_dir / f"{tag}-imgs"
        args = [str(binary), "extract-images", str(base_pdf), "-o", str(out), "--json"]

    proc = subprocess.Popen(
        args,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
    )
    stdout, stderr = proc.communicate(timeout=120)
    peak_mb = win_process_peak_mb(proc._handle) if os.name == "nt" else 0.0
    if proc.returncode != 0:
        raise RuntimeError(f"任务 {tag} 失败 (rc={proc.returncode}): {stderr}")
    report = json.loads(stdout)
    if report.get("status") != "ok":
        raise RuntimeError(f"任务 {tag} 状态异常：{report}")
    verify_task_output(kind, out, report)
    return peak_mb


def verify_task_output(kind: int, out: Path, report: dict):
    if kind == 0:
        if "readable text" not in out.read_text(encoding="utf-8"):
            raise RuntimeError(f"转换产物内容异常：{out}")
    elif kind == 1:
        if report.get("pages") != 4 or out.stat().st_size == 0:
            raise RuntimeError(f"合并产物页数异常：{report}")
    elif kind == 2:
        if len(report.get("outputs", [])) != 3 or not out.is_dir():
            raise RuntimeError(f"拆分产物数量异常：{report}")
    elif kind == 3:
        if not report.get("output_encrypted") or out.stat().st_size == 0:
            raise RuntimeError(f"加密产物状态异常：{report}")
    else:
        if not out.is_dir() or "images" not in report:
            raise RuntimeError(f"图片提取产物异常：{report}")


def spawn_cancellable(cmd, env):
    options = {}
    if os.name == "nt":
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = 0
        options.update(
            creationflags=subprocess.CREATE_NEW_CONSOLE | subprocess.CREATE_NEW_PROCESS_GROUP,
            startupinfo=startup,
        )
    else:
        options["start_new_session"] = True
    return subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, **options)


def win_process_children():
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.CreateToolhelp32Snapshot.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
    kernel32.CreateToolhelp32Snapshot.restype = ctypes.c_void_p
    kernel32.Process32FirstW.argtypes = [ctypes.c_void_p, ctypes.POINTER(_WinProcessEntry32W)]
    kernel32.Process32FirstW.restype = ctypes.c_int
    kernel32.Process32NextW.argtypes = [ctypes.c_void_p, ctypes.POINTER(_WinProcessEntry32W)]
    kernel32.Process32NextW.restype = ctypes.c_int
    kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    kernel32.CloseHandle.restype = ctypes.c_int

    snapshot = kernel32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    if not snapshot or snapshot == INVALID_HANDLE_VALUE:
        raise OSError(ctypes.get_last_error(), "CreateToolhelp32Snapshot failed")
    children = {}
    try:
        entry = _WinProcessEntry32W()
        entry.dwSize = ctypes.sizeof(entry)
        if kernel32.Process32FirstW(snapshot, ctypes.byref(entry)):
            while True:
                children.setdefault(int(entry.th32ParentProcessID), []).append(int(entry.th32ProcessID))
                if not kernel32.Process32NextW(snapshot, ctypes.byref(entry)):
                    break
    finally:
        kernel32.CloseHandle(snapshot)
    return children


def list_descendant_pids(root_pid: int):
    if os.name == "nt":
        children = win_process_children()
    else:
        raw = subprocess.check_output(["ps", "-eo", "pid=,ppid=,state="], text=True)
        children = {}
        for line in raw.splitlines():
            parts = line.split()
            if len(parts) >= 3 and not parts[2].startswith("Z"):
                children.setdefault(int(parts[1]), []).append(int(parts[0]))
    found = []
    stack = list(children.get(root_pid, []))
    while stack:
        pid = stack.pop()
        if pid not in found:
            found.append(pid)
            stack.extend(children.get(pid, []))
    return found


def is_pid_alive(pid: int) -> bool:
    if os.name == "nt":
        out = subprocess.check_output(
            ["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
            text=True,
            errors="replace",
        )
        return f'"{pid}"' in out
    if sys.platform.startswith("linux"):
        stat_path = Path(f"/proc/{pid}/stat")
        if not stat_path.exists():
            return False
        text = stat_path.read_text(encoding="utf-8", errors="replace")
        parts = text.split(") ")
        return len(parts) > 1 and not parts[1].startswith("Z")
    res = subprocess.run(["ps", "-o", "state=", "-p", str(pid)], capture_output=True, text=True)
    state = res.stdout.strip()
    return res.returncode == 0 and bool(state) and not state.startswith("Z")


def run_cancel_check(binary: Path, large_md: Path, out_dir: Path, env: dict):
    target = out_dir / "cancel-target.docx"
    target.write_bytes(b"keep-before-cancel")
    proc = spawn_cancellable(
        [str(binary), "convert", str(large_md), "-o", str(target), "--force", "--json"],
        env,
    )
    try:
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and not list_descendant_pids(proc.pid):
            if proc.poll() is not None:
                break
            time.sleep(0.05)
        time.sleep(0.2)
        if os.name == "nt":
            subprocess.run(
                [sys.executable, str(ROOT / "xtask/m2_signals.py"), "--signal", str(proc.pid)],
                check=True,
                timeout=10,
                creationflags=subprocess.CREATE_NO_WINDOW,
            )
        else:
            os.kill(proc.pid, signal.SIGINT)
        stdout, stderr = proc.communicate(timeout=15)
        if proc.returncode != 130:
            raise RuntimeError(f"取消退出码非 130：{proc.returncode} {stdout!r} {stderr!r}")
        payload = json.loads(stdout.decode("utf-8"))
        if payload.get("error", {}).get("code") != "interrupted":
            raise RuntimeError(f"取消错误码异常：{payload}")
        if target.read_bytes() != b"keep-before-cancel":
            raise RuntimeError("取消破坏了已有目标文件")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()


def run_hard_kill_check(binary: Path, large_md: Path, kill_dir: Path, kill_env: dict):
    target = kill_dir / "killed-target.docx"
    proc = subprocess.Popen(
        [str(binary), "convert", str(large_md), "-o", str(target)],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=kill_env,
    )
    descendants = []
    try:
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            descendants = list_descendant_pids(proc.pid)
            if descendants:
                break
            if proc.poll() is not None:
                raise RuntimeError("强杀目标进程提前退出，未能捕获子进程")
            time.sleep(0.05)
        if not descendants:
            raise RuntimeError("未捕获到受监管子进程")
        proc.kill()
        proc.wait(timeout=5)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()

    stop_deadline = time.monotonic() + 2.0
    alive = descendants
    while time.monotonic() < stop_deadline:
        alive = [pid for pid in descendants if is_pid_alive(pid)]
        if not alive:
            break
        time.sleep(0.05)
    if alive:
        raise RuntimeError(f"强杀主进程 2 秒后仍有残留子进程：{alive}")
    if target.exists():
        raise RuntimeError("强杀后意外提交了目标文件")
    return len(descendants)


def fill_filesystem(filler: Path):
    chunk = b"\0" * 4096
    try:
        with filler.open("wb", buffering=0) as stream:
            while True:
                written = stream.write(chunk)
                if not written:
                    break
    except OSError as err:
        if err.errno != errno.ENOSPC:
            raise


def verify_disk_full_dir(binary: Path, base_pdf: Path, full_dir: Path, env: dict):
    keep = full_dir / "keep.pdf"
    keep.write_bytes(b"keep-disk-full")
    filler = full_dir / "filler.bin"
    try:
        fill_filesystem(filler)
        inputs = [str(base_pdf)] * 10
        out = full_dir / "overflow.pdf"
        res = subprocess.run(
            [str(binary), "merge", *inputs, "-o", str(out), "--json"],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=env,
            timeout=30,
        )
        if res.returncode == 0 or out.exists():
            raise RuntimeError(f"磁盘写满预期失败但成功：rc={res.returncode}")
        if keep.read_bytes() != b"keep-disk-full":
            raise RuntimeError("磁盘写满破坏了已有目标文件")
        if list(full_dir.glob(".mdspdf-*")):
            raise RuntimeError("磁盘写满残留了暂存文件")
    finally:
        filler.unlink(missing_ok=True)
        keep.unlink(missing_ok=True)


def run_macos_ramdisk_full_check(binary: Path, base_pdf: Path, env: dict):
    dev = subprocess.check_output(["hdiutil", "attach", "-nomount", "ram://2048"], text=True).strip()
    mount_point = Path("/Volumes/mdspdf_full")
    try:
        subprocess.run(["diskutil", "erasevolume", "HFS+", "mdspdf_full", dev], check=True, capture_output=True)
        verify_disk_full_dir(binary, base_pdf, mount_point, env)
        return True
    finally:
        subprocess.run(["hdiutil", "detach", dev, "-force"], capture_output=True)


def unix_peak_rss_mb():
    raw = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    divisor = 1024 * 1024 if sys.platform == "darwin" else 1024
    return round(raw / divisor, 2)


def assert_clean_dirs(out_dir: Path, tmp_dir: Path):
    staging = list(out_dir.glob(".mdspdf-*"))
    if staging:
        raise RuntimeError(f"输出目录存在暂存残留：{staging}")
    deadline = time.monotonic() + 1.0
    while time.monotonic() < deadline and list(tmp_dir.iterdir()):
        time.sleep(0.05)
    leftovers = list(tmp_dir.iterdir())
    if leftovers:
        raise RuntimeError(f"临时目录存在残留：{leftovers}")


def run_stress_rounds(binary: Path, concurrency: int, rounds: int, out_dir: Path, base_pdf: Path, multi_pdf: Path, pw_file: Path, large_md: Path, env: dict):
    total_tasks = 0
    win_peak = 0.0
    has_pandoc = bool(shutil.which("pandoc"))
    for round_idx in range(rounds):
        with ThreadPoolExecutor(max_workers=concurrency + 1) as pool:
            futures = [
                pool.submit(
                    run_one_task,
                    binary,
                    idx % 5,
                    out_dir,
                    f"r{round_idx}-i{idx}",
                    base_pdf,
                    multi_pdf,
                    pw_file,
                    env,
                )
                for idx in range(concurrency)
            ]
            cancel_future = None
            if round_idx == 0 and has_pandoc:
                cancel_future = pool.submit(run_cancel_check, binary, large_md, out_dir, env)
            for future in as_completed(futures):
                win_peak = max(win_peak, future.result())
                total_tasks += 1
            if cancel_future is not None:
                cancel_future.result()
    return total_tasks, round(win_peak, 2)


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--concurrency", type=int, default=16)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--disk-full-dir", type=Path, help="小容量文件系统目录（如 Linux tmpfs）用于写满验证")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    plat = host_platform()
    started = time.monotonic()

    with tempfile.TemporaryDirectory(prefix="mdspdf-m3-stress-") as workspace:
        root = Path(workspace)
        inputs_dir, out_dir, run_tmp = root / "inputs", root / "outputs", root / "tmp"
        kill_dir, kill_tmp = root / "kill-out", root / "kill-tmp"
        for d in (inputs_dir, out_dir, run_tmp, kill_dir, kill_tmp):
            d.mkdir()
        base_pdf, pw_file, large_md = build_sample_inputs(inputs_dir)
        multi_pdf = inputs_dir / "multi.pdf"
        env = isolated_env(run_tmp)
        subprocess.run(
            [str(binary), "merge", str(base_pdf), str(base_pdf), str(base_pdf), "-o", str(multi_pdf)],
            check=True,
            capture_output=True,
            env=env,
        )
        total_tasks, win_peak = run_stress_rounds(
            binary, args.concurrency, args.rounds, out_dir, base_pdf, multi_pdf, pw_file, large_md, env
        )
        disk_full_checked = False
        if args.disk_full_dir:
            verify_disk_full_dir(binary, base_pdf, args.disk_full_dir.resolve(), env)
            disk_full_checked = True
        elif plat.is_macos and shutil.which("hdiutil"):
            disk_full_checked = run_macos_ramdisk_full_check(binary, base_pdf, env)
        assert_clean_dirs(out_dir, run_tmp)
        killed_descendants = 0
        if shutil.which("pandoc"):
            killed_descendants = run_hard_kill_check(binary, large_md, kill_dir, isolated_env(kill_tmp))

    report = {
        "target": plat.triple,
        "concurrency": args.concurrency,
        "rounds": args.rounds,
        "total_tasks": total_tasks,
        "cancel_checked": bool(shutil.which("pandoc")),
        "hard_kill_descendants_verified": killed_descendants,
        "disk_full_checked": disk_full_checked,
        "elapsed_seconds": round(time.monotonic() - started, 2),
        "peak_child_rss_mb": win_peak if os.name == "nt" else unix_peak_rss_mb(),
        "passed": True,
    }
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("PASS:", json.dumps(report, ensure_ascii=False))


if __name__ == "__main__":
    main()
