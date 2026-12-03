"""M3 工具链脚本的单元测试（一致性、结构解析与阈值门禁）。"""
import errno
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from m3_consistency import compare_two_manifests, parse_markdown_structure
from m3_stress import fill_filesystem
from platforms import LINUX_X64, MACOS_ARM64, WINDOWS_X64
from release import (
    build_archive,
    verify_archive,
    verify_checksums_and_build_info,
    verify_release_bundle,
    write_build_info,
    write_release_notes,
    write_sha256sums,
)
from source_bundle import collect_args_gn


def _write_fake_platform(root: Path, target: str, samples: dict[str, str]):
    root.mkdir(parents=True, exist_ok=True)
    md_dir = root / "markdown"
    md_dir.mkdir(exist_ok=True)
    records = {}
    for key, text in samples.items():
        fname = key.replace("/", "__") + ".md"
        (md_dir / fname).write_text(text, encoding="utf-8", newline="\n")
        records[key] = {
            "file": fname,
            "sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(),
            "bytes": len(text.encode("utf-8")),
            **parse_markdown_structure(text),
        }
    (root / "manifest.json").write_text(
        json.dumps({"schema_version": 1, "target": target, "sample_count": len(records), "samples": records}),
        encoding="utf-8",
    )


class M3ConsistencyTests(unittest.TestCase):
    def test_parses_headings_gfm_and_html_table_shapes(self):
        md = (
            "# Title\n\n"
            "## Sub\n\n"
            "| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n\n"
            "<table><tr><th colspan=\"2\">H</th></tr><tr><td>x</td><td>y</td></tr></table>\n"
            "```markdown\n# Not a heading\n```\n"
        )
        info = parse_markdown_structure(md)
        self.assertEqual(info["headings"], 2)
        self.assertEqual(info["tables"], 2)
        self.assertEqual(info["table_shapes"], [[3, 2], [2, 2]])

    def test_compare_enforces_exact_ratio_similarity_and_structure(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            base = {f"s{i:02d}": f"# Heading {i}\n\n" + ("word " * 80) for i in range(20)}
            minor_diff = dict(base)
            minor_diff["s00"] = minor_diff["s00"] + "x"
            _write_fake_platform(root / "a", "x86_64-pc-windows-msvc", base)
            _write_fake_platform(root / "b", "aarch64-apple-darwin", minor_diff)
            ok = compare_two_manifests(root / "a", root / "b")
            self.assertTrue(ok["passed"])
            self.assertEqual(ok["exact_matches"], 19)
            self.assertGreaterEqual(ok["min_similarity"], 0.995)

            struct_diff = dict(base)
            struct_diff["s00"] = "## Extra\n" + struct_diff["s00"]
            _write_fake_platform(root / "c", "x86_64-unknown-linux-gnu", struct_diff)
            bad = compare_two_manifests(root / "a", root / "c")
            self.assertFalse(bad["passed"])
            self.assertFalse(bad["structure_match"])

            too_many_diffs = dict(base)
            too_many_diffs["s00"] += "x"
            too_many_diffs["s01"] += "y"
            _write_fake_platform(root / "d", "x86_64-unknown-linux-gnu", too_many_diffs)
            ratio_bad = compare_two_manifests(root / "a", root / "d")
            self.assertFalse(ratio_bad["passed"])
            self.assertLess(ratio_bad["exact_ratio"], 0.95)

    def test_release_packaging_preserves_files_and_cross_checks_checksums(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            dist = root / "dist"
            for plat in (WINDOWS_X64, LINUX_X64, MACOS_ARM64):
                fake_bin = root / f"fake-{plat.os}-{plat.executable}"
                fake_bin.write_bytes(b"fake-binary-bytes")
                archive = build_archive(fake_bin, plat, "0.9.0", dist)
                write_build_info(fake_bin, archive, plat, "0.9.0", dist)
                verify_archive(archive, plat, "0.9.0", run_binary=False)
            write_sha256sums(dist)
            recorded = verify_checksums_and_build_info(dist)
            self.assertEqual(len(recorded), 3)
            sums_file = dist / "SHA256SUMS"
            sums_file.write_text("0" * 64 + "  " + next(iter(recorded)) + "\n", encoding="utf-8")
            with self.assertRaises(RuntimeError):
                verify_checksums_and_build_info(dist)

    def test_fill_filesystem_handles_enospc_on_write_and_close(self):
        class _FakeStream:
            def __init__(self, fail_write_errno, fail_close_errno):
                self._fail_write_errno = fail_write_errno
                self._fail_close_errno = fail_close_errno
                self.writes = 0

            def __enter__(self):
                return self

            def write(self, data):
                self.writes += 1
                if self.writes >= 2 and self._fail_write_errno is not None:
                    raise OSError(self._fail_write_errno, "disk full")
                return len(data)

            def __exit__(self, exc_type, exc, tb):
                if self._fail_close_errno is not None:
                    raise OSError(self._fail_close_errno, "flush full")
                return False

        class _FakePath:
            def __init__(self, fail_write_errno, fail_close_errno):
                self._args = (fail_write_errno, fail_close_errno)

            def open(self, mode, buffering=-1):
                if mode != "wb" or buffering != 0:
                    raise AssertionError((mode, buffering))
                return _FakeStream(*self._args)

        fill_filesystem(_FakePath(errno.ENOSPC, None))
        fill_filesystem(_FakePath(errno.ENOSPC, errno.ENOSPC))
        with self.assertRaises(OSError) as ctx:
            fill_filesystem(_FakePath(errno.EACCES, None))
        self.assertEqual(ctx.exception.errno, errno.EACCES)

    def test_ensure_utf8_stdio_survives_cp1252_output(self):
        xtask_dir = Path(__file__).resolve().parent
        env = dict(os.environ, PYTHONUTF8="0", PYTHONIOENCODING="cp1252")
        res = subprocess.run(
            [
                sys.executable,
                "-c",
                "import sys; sys.path.insert(0, sys.argv[1]); "
                "from platforms import ensure_utf8_stdio; ensure_utf8_stdio(); "
                "print('下载静态 PDFium 中文输出校验')",
                str(xtask_dir),
            ],
            capture_output=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("下载静态 PDFium 中文输出校验", res.stdout.decode("utf-8"))

    def test_verify_release_bundle_and_notes(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            dist = root / "dist"
            for plat in (WINDOWS_X64, LINUX_X64, MACOS_ARM64):
                fake_bin = root / f"bin-{plat.os}"
                fake_bin.write_bytes(b"fake-binary-" + plat.os.encode("ascii"))
                archive = build_archive(fake_bin, plat, "0.9.0", dist)
                write_build_info(fake_bin, archive, plat, "0.9.0", dist)
            (dist / "mdspdf-0.9.0-source.tar.gz").write_bytes(b"src-tar")
            (dist / "pdfium-149.0.7809.0-source.tar.xz").write_bytes(b"pdfium-tar")
            write_sha256sums(dist)
            recorded = verify_release_bundle(dist, "0.9.0", "149.0.7809.0")
            self.assertEqual(len(recorded), 5)
            notes = root / "release-notes.md"
            write_release_notes(dist, "0.9.0", "149.0.7809.0", notes)
            text = notes.read_text(encoding="utf-8")
            for needle in ("mdspdf 0.9.0", "xattr -d com.apple.quarantine", "pdfium-149.0.7809.0-source.tar.xz"):
                self.assertIn(needle, text)
            (dist / "pdfium-149.0.7809.0-source.tar.xz").unlink()
            with self.assertRaises(RuntimeError):
                verify_release_bundle(dist, "0.9.0", "149.0.7809.0")

    def test_collect_args_gn_prefers_explicit_dir(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            src_args, out_args, cache = root / "in", root / "out", root / "cache"
            src_args.mkdir()
            out_args.mkdir()
            cache.mkdir()
            pdfium = {
                "targets": {
                    t: {"url": f"https://example.invalid/{t}.tgz"}
                    for t in (WINDOWS_X64.triple, LINUX_X64.triple, MACOS_ARM64.triple)
                }
            }
            for triple in pdfium["targets"]:
                (src_args / f"{triple}.args.gn").write_text(f"target=\"{triple}\"\n", encoding="utf-8")
            hashes = collect_args_gn(pdfium, cache, out_args, src_args)
            self.assertEqual(set(hashes.keys()), set(pdfium["targets"].keys()))
            for triple in pdfium["targets"]:
                self.assertTrue((out_args / f"{triple}.args.gn").is_file())


if __name__ == "__main__":
    unittest.main()
