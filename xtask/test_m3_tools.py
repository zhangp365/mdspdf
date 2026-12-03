"""M3 工具链脚本的单元测试（一致性、结构解析与阈值门禁）。"""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from m3_consistency import compare_two_manifests, parse_markdown_structure
from platforms import LINUX_X64, MACOS_ARM64, WINDOWS_X64
from release import (
    build_archive,
    verify_archive,
    verify_checksums_and_build_info,
    write_build_info,
    write_sha256sums,
)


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


if __name__ == "__main__":
    unittest.main()
