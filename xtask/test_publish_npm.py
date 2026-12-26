"""npm OIDC 自动发布脚本的单元测试。"""
from __future__ import annotations

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from npm_pack import MAIN_PACKAGE_NAME, NPM_PLATFORMS, pack_npm_packages, verify_npm_packages
from platforms import LINUX_ARM64, LINUX_X64, MACOS_ARM64, WINDOWS_X64
import publish_npm
from release import build_archive, write_sha256sums


class PublishNpmTests(unittest.TestCase):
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

        def fake_run(cmd: list[str], cwd: Path, check: bool) -> None:
            published_calls.append((cmd, cwd))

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


if __name__ == "__main__":
    unittest.main()
