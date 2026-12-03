"""用真实 SIGINT / Ctrl+Break 验证主进程取消与暂存清理。"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

from platforms import ensure_utf8_stdio


def windows_signal(pid):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.FreeConsole()
    assert kernel.AttachConsole(pid), ctypes.get_last_error()
    callback_type = ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_uint)
    handler = callback_type(lambda _: 1)
    assert kernel.SetConsoleCtrlHandler(handler, 1)
    assert kernel.GenerateConsoleCtrlEvent(1, pid), ctypes.get_last_error()
    time.sleep(0.1)


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--signal", type=int)
    args = parser.parse_args()
    if args.signal:
        windows_signal(args.signal)
        return
    sample = Path(__file__).resolve().parents[1] / "assets/probe.pdf"
    with tempfile.TemporaryDirectory(prefix="mdspdf-signals-") as directory:
        root = Path(directory)
        destination = root / "existing.pdf"
        destination.write_bytes(b"keep original destination")
        ready = root / "ready"
        environment = dict(os.environ, MDSPDF_TEST_WORKER_SLEEP_MS="30000", MDSPDF_TEST_WORKER_READY=str(ready))
        options = {}
        if os.name == "nt":
            startup = subprocess.STARTUPINFO()
            startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            startup.wShowWindow = 0
            options.update(creationflags=subprocess.CREATE_NEW_CONSOLE | subprocess.CREATE_NEW_PROCESS_GROUP, startupinfo=startup)
        else:
            options["start_new_session"] = True
        process = subprocess.Popen([str(args.binary.resolve()), "rotate", str(sample), "--degrees", "90", "--force", "--json", "-o", str(destination)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=environment, **options)
        try:
            limit = time.monotonic() + 15
            while not ready.exists():
                assert process.poll() is None, process.communicate()
                assert time.monotonic() < limit, "工作进程未就绪"
                time.sleep(0.02)
            if os.name == "nt":
                subprocess.run([sys.executable, __file__, "--signal", str(process.pid)], check=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            else:
                os.kill(process.pid, signal.SIGINT)
            stdout, stderr = process.communicate(timeout=10)
            assert process.returncode == 130, (process.returncode, stdout, stderr)
            assert json.loads(stdout)["error"]["code"] == "interrupted"
            assert destination.read_bytes() == b"keep original destination"
            assert not list(root.glob(".mdspdf-*"))
            print("real terminal cancellation passed")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


if __name__ == "__main__":
    main()
