"""npm OIDC 自动发布脚本的单元测试。"""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from npm_pack import MAIN_PACKAGE_NAME, NPM_PLATFORMS, pack_npm_packages, verify_npm_packages
from platforms import LINUX_ARM64, LINUX_X64, MACOS_ARM64, WINDOWS_X64
import publish_npm
from release import build_archive, write_sha256sums


class PublishNpmTests(unittest.TestCase):
    def test_resolve_release_for_manual_npm_uses_latest_or_explicit_tag(self):
        for requested_tag, expected_args in (
            ("", ()),
            (" v0.9.7 ", ("v0.9.7",)),
            ("0.9.7", ("v0.9.7",)),
        ):
            with self.subTest(tag=requested_tag):
                response = json.dumps({"tagName": "v0.9.7", "isDraft": False, "isPrerelease": False})
                with patch.object(publish_npm, "_run_gh", return_value=response) as gh:
                    release = publish_npm.resolve_release("zhangp365/mdspdf", requested_tag)
                self.assertEqual(release, publish_npm.ReleaseInfo("v0.9.7", "0.9.7", False))
                gh.assert_called_once_with(
                    "release", "view", *expected_args, "-R", "zhangp365/mdspdf",
                    "--json", "tagName,isDraft,isPrerelease",
                )

    def test_manual_npm_rejects_draft_release(self):
        response = json.dumps({"tagName": "v0.9.7", "isDraft": True, "isPrerelease": False})
        with (
            patch.object(publish_npm, "_run_gh", return_value=response),
            self.assertRaisesRegex(RuntimeError, "草稿"),
        ):
            publish_npm.resolve_release("zhangp365/mdspdf", "v0.9.7")

    def test_resolve_dist_tag_rules(self):
        self.assertEqual(publish_npm.resolve_dist_tag("0.9.7", False, ""), "latest")
        self.assertEqual(publish_npm.resolve_dist_tag("0.9.7-rc.1", False, ""), "next")
        self.assertEqual(publish_npm.resolve_dist_tag("0.9.7", True, ""), "next")
        self.assertEqual(publish_npm.resolve_dist_tag("0.9.7", False, "beta"), "beta")

    def test_verify_downloaded_archives_and_explicit_version_pack(self):
        version = "1.2.3-rc.1"
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            dist = root / "dist"
            npm_out = root / "npm"
            for plat in (WINDOWS_X64, LINUX_X64, LINUX_ARM64, MACOS_ARM64):
                fake_bin = root / f"bin-{plat.triple}"
                fake_bin.write_bytes(b"fake-bin-" + plat.triple.encode("ascii"))
                build_archive(fake_bin, plat, version, dist)
            write_sha256sums(dist)

            publish_npm.verify_downloaded_archives(dist, version)
            created = pack_npm_packages(dist, npm_out, version=version)
            verify_npm_packages(npm_out, version)
            self.assertEqual(len(created), len(NPM_PLATFORMS) + 1)

            tampered = dist / f"mdspdf-{version}-{WINDOWS_X64.triple}{WINDOWS_X64.package_ext}"
            tampered.write_bytes(b"corrupted")
            with self.assertRaises(RuntimeError):
                publish_npm.verify_downloaded_archives(dist, version)

    def test_publish_order_skips_existing_and_passes_provenance(self):
        created = {name: Path(f"/fake/{name}") for name in publish_npm.publish_order()}
        published_calls: list[tuple[list[str], Path]] = []

        def fake_is_published(pkg: str, ver: str, registry: str = publish_npm.NPM_REGISTRY) -> bool:
            return pkg == "@mdspdf/cli-win32-x64"

        def fake_run(cmd: list[str], cwd: Path, **kwargs) -> subprocess.CompletedProcess:
            published_calls.append((cmd, cwd))
            return subprocess.CompletedProcess(cmd, 0, stdout="", stderr="")

        with (
            patch.object(publish_npm, "is_version_published", side_effect=fake_is_published),
            patch.object(publish_npm.subprocess, "run", side_effect=fake_run),
        ):
            results = publish_npm.publish_packages(created, "0.9.7", dist_tag="latest", dry_run=True)

        self.assertEqual(results[0], ("@mdspdf/cli-win32-x64", "skipped"))
        self.assertEqual(results[-1], (MAIN_PACKAGE_NAME, "dry-run"))
        self.assertEqual(len(published_calls), len(NPM_PLATFORMS))
        for cmd, _ in published_calls:
            self.assertEqual(cmd[:3], ["npm", "stage", "publish"])
            self.assertIn("--provenance", cmd)
            self.assertIn("--dry-run", cmd)
            self.assertIn("--access", cmd)
            self.assertIn("public", cmd)

    def test_auth_failure_stops_publishing_and_explains_expired_trust(self):
        created = {name: Path(f"/fake/{name}") for name in publish_npm.publish_order()}
        stdout, stderr = io.StringIO(), io.StringIO()
        failure = subprocess.CompletedProcess(
            ["npm", "stage", "publish"], 1,
            stdout="npm output\n", stderr="npm error code ENEEDAUTH\n",
        )
        with (
            patch.object(publish_npm, "is_version_published", return_value=False),
            patch.object(publish_npm.subprocess, "run", return_value=failure) as run,
            redirect_stdout(stdout), redirect_stderr(stderr),
            self.assertRaises(publish_npm.NpmAuthenticationError) as raised,
        ):
            publish_npm.publish_packages(created, "0.9.7", dist_tag="latest")

        run.assert_called_once()
        message = str(raised.exception)
        for expected in (publish_npm.publish_order()[0], "Expired", "ci.yml", "npm-release", "publish_npm_only"):
            self.assertIn(expected, message)
        self.assertIn("npm output", stdout.getvalue())
        self.assertIn("ENEEDAUTH", stderr.getvalue())

    def test_other_publish_errors_preserve_exit_code(self):
        cmd = ["npm", "stage", "publish"]
        failure = subprocess.CompletedProcess(cmd, 42, stdout="", stderr="npm error code E403\n")
        with (
            patch.object(publish_npm.subprocess, "run", return_value=failure),
            redirect_stderr(io.StringIO()),
            self.assertRaises(subprocess.CalledProcessError) as raised,
        ):
            publish_npm.run_npm_publish(cmd, Path("/fake/package"), MAIN_PACKAGE_NAME)

        self.assertEqual(raised.exception.returncode, 42)
        self.assertEqual(raised.exception.cmd, cmd)


if __name__ == "__main__":
    unittest.main()
