"""M3 三平台共用净环境 6 类场景验收脚本。"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

from platforms import Platform, ensure_utf8_stdio, host_platform

ROOT = Path(__file__).resolve().parents[1]
WINDOWS_CSC = Path(r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe")


def run_cli(binary: Path, args: list[str], env: dict, expected_code: int = 0, cwd: Path | None = None):
    res = subprocess.run(
        [str(binary), *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
        cwd=cwd,
        timeout=90,
    )
    if res.returncode != expected_code:
        raise RuntimeError(
            f"命令失败 {args}: rc={res.returncode} (期望 {expected_code})\nstdout={res.stdout}\nstderr={res.stderr}"
        )
    return res


def base_clean_env(path_dirs: list[Path], tmp_dir: Path | None = None) -> dict:
    env = {}
    for key in ("SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "USERPROFILE", "HOME", "LANG", "LC_ALL"):
        if key in os.environ:
            env[key] = os.environ[key]
    env["PATH"] = os.pathsep.join(str(p) for p in path_dirs)
    if tmp_dir is not None:
        env["TMPDIR"] = str(tmp_dir)
        env["TEMP"] = str(tmp_dir)
        env["TMP"] = str(tmp_dir)
    return env


def stage_single_binary(source_binary: Path, app_dir: Path, plat: Platform) -> Path:
    app_dir.mkdir(parents=True, exist_ok=True)
    target = app_dir / plat.executable
    shutil.copy2(source_binary, target)
    if not plat.is_windows:
        os.chmod(target, 0o555)
        os.chmod(app_dir, 0o555)
    return target


def restore_dir_permissions(path: Path, plat: Platform):
    if plat.is_windows or not path.exists():
        return
    os.chmod(path, 0o755)
    for child in path.rglob("*"):
        try:
            os.chmod(child, 0o755 if child.is_dir() else 0o644)
        except OSError:
            pass


def make_old_pandoc(old_dir: Path, plat: Platform) -> Path:
    old_dir.mkdir(parents=True, exist_ok=True)
    if plat.is_windows:
        if not WINDOWS_CSC.is_file():
            raise RuntimeError(f"缺少系统 C# 编译器：{WINDOWS_CSC}")
        src = old_dir / "old_pandoc.cs"
        exe = old_dir / "pandoc.exe"
        src.write_text(
            'class P { static void Main() { System.Console.WriteLine("pandoc 2.19.2"); } }\n',
            encoding="utf-8",
        )
        subprocess.run(
            [str(WINDOWS_CSC), "/nologo", f"/out:{exe}", str(src)],
            check=True,
            capture_output=True,
            text=True,
        )
        return exe
    script = old_dir / "pandoc"
    script.write_text("#!/bin/sh\nprintf 'pandoc 2.19.2\\n'\n", encoding="utf-8")
    os.chmod(script, 0o755)
    return script


def install_offline_pandoc(archive: Path, dest: Path, plat: Platform) -> Path:
    dest.mkdir(parents=True, exist_ok=True)
    if archive.suffix == ".zip":
        if plat.is_macos and shutil.which("unzip"):
            subprocess.run(["unzip", "-q", str(archive), "-d", str(dest)], check=True)
        else:
            with zipfile.ZipFile(archive) as zf:
                zf.extractall(dest)
    else:
        with tarfile.open(archive) as tf:
            tf.extractall(dest)
    exe_name = plat.exe_name("pandoc")
    found = next(dest.rglob(exe_name), None)
    if found is None:
        raise RuntimeError(f"离线 Pandoc 归档中未找到 {exe_name}：{archive}")
    if not plat.is_windows:
        os.chmod(found, 0o755)
    return found.parent


def is_mount_noexec(path: Path) -> bool:
    mounts = Path("/proc/mounts")
    if not mounts.is_file():
        return False
    resolved = str(path.resolve())
    best_len = -1
    best_opts = ""
    for line in mounts.read_text(encoding="utf-8", errors="replace").splitlines():
        parts = line.split()
        if len(parts) >= 4 and (resolved == parts[1] or resolved.startswith(parts[1].rstrip("/") + "/")):
            if len(parts[1]) > best_len:
                best_len = len(parts[1])
                best_opts = parts[3]
    return "noexec" in best_opts.split(",")


def scenario_1_basic_introspection(binary: Path, env: dict) -> dict:
    ver = run_cli(binary, ["--version"], env).stdout.strip()
    doc = json.loads(run_cli(binary, ["doctor", "--json"], env).stdout)
    lic = json.loads(run_cli(binary, ["licenses", "--json"], env).stdout)
    if not doc["pdf_operations"]["available"]:
        raise RuntimeError(f"净环境 doctor PDF 不可用：{doc}")
    if doc["document_conversion"]["available"]:
        raise RuntimeError(f"无 Pandoc 净环境不应检测到 Pandoc：{doc}")
    if lic["status"] != "ok" or len(lic["notices"]) < 20:
        raise RuntimeError(f"licenses 输出异常：{lic}")
    return {
        "version_line": ver.splitlines()[0],
        "pdf_available": True,
        "pandoc_available_without_install": False,
        "license_notices": len(lic["notices"]),
        "passed": True,
    }


def scenario_2_core_pdf_ops(binary: Path, sample_pdf: Path, work_dir: Path, env: dict) -> dict:
    md_out = work_dir / "out.md"
    run_cli(binary, [str(sample_pdf), "-o", str(md_out), "--json"], env)
    if "readable text" not in md_out.read_text(encoding="utf-8"):
        raise RuntimeError("PDF -> Markdown 内容缺失")

    merged = work_dir / "merged.pdf"
    merge_rep = json.loads(run_cli(binary, ["merge", str(sample_pdf), str(sample_pdf), "-o", str(merged), "--json"], env).stdout)
    if merge_rep["pages"] != 2:
        raise RuntimeError(f"合并页数错误：{merge_rep}")

    parts_dir = work_dir / "parts"
    split_rep = json.loads(run_cli(binary, ["split", str(merged), "-o", str(parts_dir), "--json"], env).stdout)
    if len(split_rep["outputs"]) != 2:
        raise RuntimeError(f"拆分产物数错误：{split_rep}")

    pw = work_dir / "pw.txt"
    pw.write_text("clean-env-secret\n", encoding="utf-8")
    locked = work_dir / "locked.pdf"
    unlocked = work_dir / "unlocked.pdf"
    enc_rep = json.loads(run_cli(binary, ["encrypt", str(merged), "--password-file", str(pw), "-o", str(locked), "--json"], env).stdout)
    dec_rep = json.loads(run_cli(binary, ["decrypt", str(locked), "--password-file", str(pw), "-o", str(unlocked), "--json"], env).stdout)
    if not enc_rep["output_encrypted"] or dec_rep["output_encrypted"] or not dec_rep["was_encrypted"]:
        raise RuntimeError(f"加解密状态异常：{enc_rep} / {dec_rep}")

    img_dir = work_dir / "images"
    img_rep = json.loads(run_cli(binary, ["extract-images", str(sample_pdf), "-o", str(img_dir), "--json"], env).stdout)
    if not img_dir.is_dir() or "images" not in img_rep:
        raise RuntimeError(f"图片提取失败：{img_rep}")
    return {"passed": True, "merged_pages": 2, "split_parts": 2, "encrypt_decrypt": True}


def scenario_3_paths_readonly_and_platform(binary: Path, sample_pdf: Path, work_dir: Path, plat: Platform, env: dict, tmp_dir: Path | None) -> dict:
    zh_dir = work_dir / "中文 空间 目录"
    zh_dir.mkdir(parents=True, exist_ok=True)
    zh_pdf = zh_dir / "测试 报告 样本.pdf"
    shutil.copyfile(sample_pdf, zh_pdf)
    zh_md = zh_dir / "转换 结果.md"
    run_cli(binary, [str(zh_pdf), "-o", str(zh_md), "--json"], env)
    if "readable text" not in zh_md.read_text(encoding="utf-8"):
        raise RuntimeError("中文空格路径转换异常")

    extras = {"readonly_app_dir": True, "chinese_space_path": True}
    if plat.is_linux and tmp_dir is not None:
        extras["linux_noexec_tmpdir"] = is_mount_noexec(tmp_dir)
    if plat.is_macos:
        nfd_pdf = zh_dir / "cafe\u0301 中文 NFD.pdf"
        shutil.copyfile(sample_pdf, nfd_pdf)
        nfd_md = zh_dir / "cafe\u0301 输出.md"
        run_cli(binary, [str(nfd_pdf), "-o", str(nfd_md), "--json"], env)
        if "readable text" not in nfd_md.read_text(encoding="utf-8"):
            raise RuntimeError("macOS NFD 文件名转换异常")
        extras["macos_nfd_filename"] = True
    if plat.is_windows:
        motw_bin = work_dir / "motw-mdspdf.exe"
        shutil.copy2(binary, motw_bin)
        Path(f"{motw_bin}:Zone.Identifier").write_text("[ZoneTransfer]\r\nZoneId=3\r\n", encoding="ascii")
        ps_out = subprocess.run(
            ["powershell", "-NoProfile", "-Command", f"& '{motw_bin}' --version"],
            capture_output=True, text=True, timeout=30,
        )
        cmd_out = subprocess.run(
            ["cmd", "/c", str(motw_bin), "--version"],
            capture_output=True, text=True, timeout=30,
        )
        if ps_out.returncode != 0 or cmd_out.returncode != 0:
            raise RuntimeError(f"Windows MOTW 启动失败：ps={ps_out.returncode} cmd={cmd_out.returncode}")
        extras["windows_motw_ps_cmd"] = True
    extras["passed"] = True
    return extras


def scenario_4_and_5_pandoc_diagnostics(binary: Path, sample_pdf: Path, work_dir: Path, plat: Platform, empty_env: dict, tmp_dir: Path | None) -> dict:
    missing_out = work_dir / "missing.docx"
    missing_res = run_cli(binary, [str(sample_pdf), "-o", str(missing_out), "--json"], empty_env, expected_code=8)
    missing_rep = json.loads(missing_res.stdout)
    if missing_rep["error"]["code"] != "dependency_missing" or missing_rep["outputs"] or missing_out.exists():
        raise RuntimeError(f"缺失 Pandoc 诊断异常：{missing_rep}")
    if "https://pandoc.org/installing.html" not in missing_rep["error"]["message"]:
        raise RuntimeError(f"缺失 Pandoc 缺少安装指引：{missing_rep}")

    old_dir = work_dir / "old-pandoc"
    make_old_pandoc(old_dir, plat)
    old_env = base_clean_env([old_dir], tmp_dir)
    old_out = work_dir / "old.docx"
    old_res = run_cli(binary, [str(sample_pdf), "-o", str(old_out), "--json"], old_env, expected_code=8)
    old_rep = json.loads(old_res.stdout)
    if old_rep["error"]["code"] != "dependency_incompatible" or old_rep["outputs"] or old_out.exists():
        raise RuntimeError(f"旧版 Pandoc 诊断异常：{old_rep}")
    return {
        "missing_code": missing_rep["error"]["code"],
        "incompatible_code": old_rep["error"]["code"],
        "found_old_version": old_rep["dependency"]["found_version"],
        "passed": True,
    }


def scenario_6_offline_pandoc_install(binary: Path, sample_pdf: Path, pandoc_archive: Path, work_dir: Path, plat: Platform, tmp_dir: Path | None) -> dict:
    pandoc_bin_dir = install_offline_pandoc(pandoc_archive, work_dir / "pandoc-3.10", plat)
    session_env = base_clean_env([pandoc_bin_dir], tmp_dir)

    pdf_docx = work_dir / "retry.docx"
    run_cli(binary, [str(sample_pdf), "-o", str(pdf_docx), "--json"], session_env)
    with zipfile.ZipFile(pdf_docx) as zf:
        if zf.testzip() is not None or "word/document.xml" not in zf.namelist():
            raise RuntimeError("PDF -> DOCX 产物损坏")

    md_in = work_dir / "doc.md"
    md_in.write_text("# 净环境离线互转\n\n测试正文内容。\n", encoding="utf-8")
    docx_mid = work_dir / "doc.docx"
    html_mid = work_dir / "doc.html"
    md_back = work_dir / "doc-back.md"
    run_cli(binary, [str(md_in), "-o", str(docx_mid), "--json"], session_env)
    run_cli(binary, [str(docx_mid), "-o", str(html_mid), "--json"], session_env)
    run_cli(binary, [str(html_mid), "-o", str(md_back), "--json"], session_env)
    if "测试正文内容" not in md_back.read_text(encoding="utf-8"):
        raise RuntimeError("MD -> DOCX -> HTML -> MD 互转内容丢失")

    doc_after = json.loads(run_cli(binary, ["doctor", "--json"], session_env).stdout)
    if not doc_after["document_conversion"]["available"]:
        raise RuntimeError(f"离线安装后 doctor 未检测到 Pandoc：{doc_after}")
    return {
        "pandoc_version": doc_after["document_conversion"]["version"],
        "pdf_to_docx": True,
        "md_docx_html_roundtrip": True,
        "doctor_available": True,
        "passed": True,
    }


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--pandoc-archive", type=Path, required=True)
    parser.add_argument("--sample-pdf", type=Path, default=ROOT / "assets/probe.pdf")
    parser.add_argument("--env-level", default="isolated_host", help="环境隔离级别标记")
    parser.add_argument("--work-root", type=Path, help="可执行文件与测试工作区根目录（避开 noexec /tmp）")
    parser.add_argument("--tmp-dir", type=Path, help="显式指定临时目录（如 Linux noexec /tmp）")
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()

    plat = host_platform()
    work_base = str(args.work_root.resolve()) if args.work_root else None
    if args.work_root:
        args.work_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="mdspdf-clean-env-", dir=work_base) as workspace:
        root = Path(workspace)
        app_dir = root / "app"
        empty_path = root / "empty-path"
        work_dir = root / "work"
        empty_path.mkdir()
        work_dir.mkdir()
        staged_bin = stage_single_binary(args.binary.resolve(), app_dir, plat)
        try:
            empty_env = base_clean_env([empty_path], args.tmp_dir)
            s1 = scenario_1_basic_introspection(staged_bin, empty_env)
            s2 = scenario_2_core_pdf_ops(staged_bin, args.sample_pdf.resolve(), work_dir, empty_env)
            s3 = scenario_3_paths_readonly_and_platform(
                staged_bin, args.sample_pdf.resolve(), work_dir, plat, empty_env, args.tmp_dir
            )
            s45 = scenario_4_and_5_pandoc_diagnostics(
                staged_bin, args.sample_pdf.resolve(), work_dir, plat, empty_env, args.tmp_dir
            )
            s6 = scenario_6_offline_pandoc_install(
                staged_bin, args.sample_pdf.resolve(), args.pandoc_archive.resolve(), work_dir, plat, args.tmp_dir
            )
        finally:
            restore_dir_permissions(app_dir, plat)

    report = {
        "schema_version": 1,
        "target": plat.triple,
        "env_level": args.env_level,
        "scenarios": {
            "1_single_binary_introspection": s1,
            "2_core_pdf_operations": s2,
            "3_paths_readonly_platform": s3,
            "4_5_pandoc_missing_and_incompatible": s45,
            "6_offline_pandoc_install_and_roundtrip": s6,
        },
        "passed": all(s["passed"] for s in (s1, s2, s3, s45, s6)),
    }
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("PASS:", json.dumps(report, ensure_ascii=False))


if __name__ == "__main__":
    main()
