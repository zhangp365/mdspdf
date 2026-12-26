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
from unittest.mock import patch

from m3_consistency import compare_two_manifests, parse_markdown_structure
from m3_stress import fill_filesystem
from platforms import LINUX_ARM64, LINUX_X64, MACOS_ARM64, WINDOWS_X64
from publish_release import (
    REQUIRED_ARTIFACTS,
    publish_github_release,
    resolve_ci_run,
    resolve_release_target,
    validate_tag,
)
from release import (
    build_archive,
    extract_changelog_section,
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


def _write_fake_release_dist(root: Path, version: str, pdfium_version: str) -> Path:
    root.mkdir(parents=True, exist_ok=True)
    dist = root / "dist"
    for plat in (WINDOWS_X64, LINUX_X64, LINUX_ARM64, MACOS_ARM64):
        fake_bin = root / f"bin-{plat.os}-{plat.cpu}"
        fake_bin.write_bytes(b"fake-binary-" + plat.triple.encode("ascii"))
        archive = build_archive(fake_bin, plat, version, dist)
        write_build_info(fake_bin, archive, plat, version, dist)
    (dist / f"mdspdf-{version}-source.tar.gz").write_bytes(b"src-tar")
    (dist / f"pdfium-{pdfium_version}-source.tar.xz").write_bytes(b"pdfium-tar")
    write_sha256sums(dist)
    return dist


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
            for plat in (WINDOWS_X64, LINUX_X64, LINUX_ARM64, MACOS_ARM64):
                fake_bin = root / f"fake-{plat.os}-{plat.cpu}-{plat.executable}"
                fake_bin.write_bytes(b"fake-binary-bytes")
                archive = build_archive(fake_bin, plat, "0.9.0", dist)
                write_build_info(fake_bin, archive, plat, "0.9.0", dist)
                verify_archive(archive, plat, "0.9.0", run_binary=False)
            write_sha256sums(dist)
            recorded = verify_checksums_and_build_info(dist)
            self.assertEqual(len(recorded), 4)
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
            dist = _write_fake_release_dist(root, "0.9.0", "149.0.7809.0")
            recorded = verify_release_bundle(dist, "0.9.0", "149.0.7809.0")
            self.assertEqual(len(recorded), 6)
            notes = root / "release-notes.md"
            write_release_notes(dist, "0.9.0", "149.0.7809.0", notes)
            text = notes.read_text(encoding="utf-8")
            for needle in (
                "## What's Changed",
                "Initial three-platform preview release.",
                "/blob/v0.9.0/CHANGELOG.md)",
                "/blob/v0.9.0/CHANGELOG_ZH.md)",
                "## Supported Platforms & Signing Notes",
                "aarch64-unknown-linux-gnu",
                "xattr -d com.apple.quarantine",
                "pdfium-149.0.7809.0-source.tar.xz",
            ):
                self.assertIn(needle, text)
            self.assertNotIn("Broader table recognition.", text)
            self.assertLess(text.index("## What's Changed"), text.index("## Supported Platforms & Signing Notes"))
            self.assertTrue(text.startswith("Built from commit `"))
            self.assertFalse(any(line.startswith("# ") for line in text.splitlines()))
            self.assertFalse(any("\u4e00" <= ch <= "\u9fff" for ch in text))
            (dist / "pdfium-149.0.7809.0-source.tar.xz").unlink()
            with self.assertRaises(RuntimeError):
                verify_release_bundle(dist, "0.9.0", "149.0.7809.0")

    def test_extract_changelog_section_and_missing_version_fallback(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            repo = root / "repo"
            repo.mkdir()
            (repo / "BUILD_COMMIT.txt").write_text("deadbeef1234\n", encoding="utf-8")
            (repo / "CHANGELOG.md").write_text(
                "# Changelog\n\n"
                "## [1.2.3-rc.1](https://example.invalid/v1.2.3-rc.1)\n\n"
                "- Prerelease change.\n\n"
                "## [1.2.30]\n\n"
                "- Larger minor version.\n\n"
                "## [1.2.3](https://example.invalid/v1.2.3) · 2026-12-26\n\n"
                "### Added\n\n"
                "- New feature.\n\n"
                "```markdown\n"
                "## Not a section break\n"
                "```\n\n"
                "## [1.2.2]\n\n"
                "## [1.2.1]\n\n"
                "- Older release.\n",
                encoding="utf-8",
            )
            section = extract_changelog_section("1.2.3", repo)
            self.assertIsNotNone(section)
            self.assertIn("### Added", section)
            self.assertIn("## Not a section break", section)
            self.assertNotIn("Prerelease change.", section)
            self.assertNotIn("Larger minor version.", section)
            self.assertNotIn("Older release.", section)
            self.assertEqual(extract_changelog_section("1.2.3-rc.1", repo), "- Prerelease change.")
            self.assertIsNone(extract_changelog_section("1.2.2", repo))
            self.assertIsNone(extract_changelog_section("9.9.9", repo))

            dist = _write_fake_release_dist(root, "1.2.3", "149.0.7809.0")
            notes = root / "notes-1.2.3.md"
            with patch.dict(os.environ, {"GITHUB_REPOSITORY": "octo/mdspdf", "GITHUB_SERVER_URL": "https://github.com"}):
                write_release_notes(dist, "1.2.3", "149.0.7809.0", notes, repo_root=repo)
            text = notes.read_text(encoding="utf-8")
            self.assertIn("https://github.com/octo/mdspdf/blob/v1.2.3/CHANGELOG.md", text)
            self.assertNotIn("CHANGELOG_ZH.md", text)

            dist_missing = _write_fake_release_dist(root / "missing", "0.9.7-rc.1", "149.0.7809.0")
            notes_missing = root / "notes-missing.md"
            write_release_notes(dist_missing, "0.9.7-rc.1", "149.0.7809.0", notes_missing, repo_root=repo)
            missing_text = notes_missing.read_text(encoding="utf-8")
            self.assertNotIn("## What's Changed", missing_text)
            self.assertTrue(missing_text.startswith("Built from commit `deadbeef1234`"))
            self.assertIn("## Supported Platforms & Signing Notes", missing_text)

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
                    for t in (WINDOWS_X64.triple, LINUX_X64.triple, LINUX_ARM64.triple, MACOS_ARM64.triple)
                }
            }
            for triple in pdfium["targets"]:
                (src_args / f"{triple}.args.gn").write_text(f"target=\"{triple}\"\n", encoding="utf-8")
            hashes = collect_args_gn(pdfium, cache, out_args, src_args)
            self.assertEqual(set(hashes.keys()), set(pdfium["targets"].keys()))
            for triple in pdfium["targets"]:
                self.assertTrue((out_args / f"{triple}.args.gn").is_file())

    def test_resolve_ci_run_skips_incomplete_and_expired_runs(self):
        runs_by_event = {
            "push": [
                {"id": 103, "conclusion": "success", "head_sha": "aaa111",
                 "created_at": "2026-12-12T03:00:00Z"},
                {"id": 101, "conclusion": "success", "head_sha": "ccc333",
                 "created_at": "2026-12-12T01:00:00Z"},
            ],
            "workflow_dispatch": [
                {"id": 102, "conclusion": "success", "head_sha": "bbb222",
                 "created_at": "2026-12-12T02:00:00Z"},
            ],
        }
        artifacts_by_run = {
            "repos/o/r/actions/runs/103/artifacts?per_page=100": {
                "artifacts": [{"name": REQUIRED_ARTIFACTS[0], "expired": False}]
            },
            "repos/o/r/actions/runs/102/artifacts?per_page=100": {
                "artifacts": [{"name": n, "expired": True} for n in REQUIRED_ARTIFACTS]
            },
            "repos/o/r/actions/runs/101/artifacts?per_page=100": {
                "artifacts": [{"name": n, "expired": False} for n in REQUIRED_ARTIFACTS]
            },
        }

        def fake_gh_json(*args):
            endpoint = args[1]
            for event, runs in runs_by_event.items():
                if endpoint == f"repos/o/r/actions/workflows/ci.yml/runs?event={event}&status=success&per_page=20":
                    return {"workflow_runs": runs}
            return artifacts_by_run[endpoint]

        with patch("publish_release.gh_json", side_effect=fake_gh_json):
            run_id, sha = resolve_ci_run("o/r", "ci.yml", None)
        self.assertEqual((run_id, sha), (101, "ccc333"))

    def test_resolve_ci_run_rejects_explicit_pull_request_run(self):
        run = {"event": "pull_request", "conclusion": "success", "head_sha": "aaa111"}
        with patch("publish_release.gh_json", return_value=run) as gh_json:
            with self.assertRaisesRegex(RuntimeError, "event=pull_request"):
                resolve_ci_run("o/r", "ci.yml", "103")
        gh_json.assert_called_once_with("api", "repos/o/r/actions/runs/103")

    def test_publish_release_creates_new_and_promotes_existing_draft(self):
        self.assertEqual(validate_tag(" v0.9.0 "), "v0.9.0")
        self.assertEqual(validate_tag("0.9.0-rc.1"), "0.9.0-rc.1")
        with self.assertRaises(RuntimeError):
            validate_tag("bad tag!")

        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            asset = root / "a.zip"
            notes = root / "notes.md"
            asset.write_bytes(b"zip")
            notes.write_text("# notes\n", encoding="utf-8")

            calls = []
            state = {"exists": False, "draft": False}

            def fake_gh_json(*args):
                if not state["exists"]:
                    return []
                return [{"tag_name": "v0.9.0", "draft": state["draft"], "html_url": "https://example/r"}]

            def fake_run(cmd, **kwargs):
                calls.append(cmd)
                state["exists"] = True
                if "create" in cmd:
                    state["draft"] = "--draft" in cmd
                elif "edit" in cmd:
                    state["draft"] = "--draft=true" in cmd
                return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

            with patch("publish_release.gh_json", side_effect=fake_gh_json), patch(
                "publish_release.gh_api_optional", return_value=None
            ), patch("publish_release.subprocess.run", side_effect=fake_run):
                created = publish_github_release("o/r", "v0.9.0", "0.9.0", "deadbeef", [asset], notes, False, False)
                self.assertFalse(created["draft"])
                self.assertIn("create", calls[0])
                self.assertNotIn("--draft", calls[0])

                state["draft"] = True
                updated = publish_github_release("o/r", "v0.9.0", "0.9.0", "deadbeef", [asset], notes, False, False)
                self.assertFalse(updated["draft"])
                self.assertIn("upload", calls[1])
                self.assertIn("--draft=false", calls[2])

    def test_resolve_release_target_handles_tags_branches_and_workflow_fallback(self):
        existing_tag_api = {
            "repos/o/r/git/ref/tags/v0.9.0": {"ref": "refs/tags/v0.9.0", "object": {"sha": "abc123"}},
        }
        with patch("publish_release.gh_api_optional", side_effect=lambda ep: existing_tag_api.get(ep)):
            self.assertEqual(resolve_release_target("o/r", "v0.9.0", "abc123", False, "main"), (None, None))

        prefix_only_api = {
            "repos/o/r/git/ref/tags/v0.9.0": [{"ref": "refs/tags/v0.9.0-rc.1", "object": {"sha": "old"}}],
            "repos/o/r/git/ref/heads/main": {"ref": "refs/heads/main", "object": {"sha": "head999"}},
            "repos/o/r/compare/ci111...main": {
                "status": "ahead",
                "files": [
                    {"filename": ".github/workflows/ci.yml"},
                    {"filename": "xtask/publish_release.py"},
                ],
            },
        }
        with patch("publish_release.gh_api_optional", side_effect=lambda ep: prefix_only_api.get(ep)):
            target, note = resolve_release_target("o/r", "v0.9.0", "ci111", False, "main")
            self.assertEqual(target, "main")
            self.assertIsNotNone(note)
            self.assertEqual(resolve_release_target("o/r", "v0.9.0", "ci111", True, "main"), ("ci111", None))
            self.assertEqual(resolve_release_target("o/r", "v0.9.0", "head999", False, "main"), ("main", None))

        product_changed_api = {
            "repos/o/r/git/ref/heads/main": {"ref": "refs/heads/main", "object": {"sha": "head999"}},
            "repos/o/r/compare/ci111...main": {
                "status": "ahead",
                "files": [
                    {"filename": ".github/workflows/ci.yml"},
                    {"filename": "crates/mdspdf-core/src/lib.rs"},
                ],
            },
        }
        with patch("publish_release.gh_api_optional", side_effect=lambda ep: product_changed_api.get(ep)):
            self.assertEqual(resolve_release_target("o/r", "v0.9.0", "ci111", False, "main"), ("ci111", None))

        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            asset = root / "a.zip"
            notes = root / "notes.md"
            asset.write_bytes(b"zip")
            notes.write_text("# notes\n", encoding="utf-8")

            def fail_403(cmd, **kwargs):
                return subprocess.CompletedProcess(
                    cmd,
                    1,
                    stdout="",
                    stderr="HTTP 403: Resource not accessible by integration\n",
                )

            with patch("publish_release.gh_json", return_value=[]), patch(
                "publish_release.gh_api_optional", return_value=None
            ), patch("publish_release.subprocess.run", side_effect=fail_403):
                with self.assertRaises(RuntimeError) as ctx:
                    publish_github_release("o/r", "v0.9.0", "0.9.0", "23e86c954cc9", [asset], notes, False, False)
                self.assertIn("git tag v0.9.0 23e86c954cc9", str(ctx.exception))

            tag_calls = []

            def ok_run(cmd, **kwargs):
                tag_calls.append(cmd)
                return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

            with patch(
                "publish_release.gh_json",
                return_value=[{"tag_name": "v0.9.0", "draft": False, "html_url": "https://example/r"}],
            ), patch("publish_release.gh_api_optional", side_effect=lambda ep: existing_tag_api.get(ep)), patch(
                "publish_release.subprocess.run", side_effect=ok_run
            ):
                publish_github_release("o/r", "v0.9.0", "0.9.0", "23e86c954cc9", [asset], notes, False, False, "main")
                self.assertNotIn("--target", tag_calls[1])


if __name__ == "__main__":
    unittest.main()
