"""npm 预编译分发包组装与校验的单元测试。"""
import json
from pathlib import Path
import tempfile
import unittest

from npm_pack import MAIN_PACKAGE_NAME, NPM_PLATFORMS, pack_npm_packages, verify_npm_packages
from platforms import LINUX_ARM64, LINUX_X64, MACOS_ARM64, WINDOWS_X64
from release import build_archive
from release_version import read_workspace_version


class NpmPackTests(unittest.TestCase):
    def test_packs_and_verifies_all_four_platform_npm_packages(self):
        version = read_workspace_version()
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            dist = root / "dist"
            npm_out = root / "npm"
            for plat in (WINDOWS_X64, LINUX_X64, LINUX_ARM64, MACOS_ARM64):
                fake_bin = root / f"bin-{plat.triple}"
                fake_bin.write_bytes(b"fake-static-binary-" + plat.triple.encode("ascii"))
                build_archive(fake_bin, plat, version, dist)

            created = pack_npm_packages(dist, npm_out)
            self.assertEqual(len(created), len(NPM_PLATFORMS) + 1)
            self.assertIn(MAIN_PACKAGE_NAME, created)
            verify_npm_packages(npm_out, version)

            main_pkg = json.loads((npm_out / "cli/package.json").read_text(encoding="utf-8"))
            self.assertEqual(main_pkg["license"], "Apache-2.0 AND MPL-2.0")
            self.assertIn("LICENSE-MPL-2.0", main_pkg["files"])
            self.assertTrue((npm_out / "cli/LICENSE-MPL-2.0").is_file())
            self.assertIn("pdf-to-markdown", main_pkg["keywords"])
            self.assertIn("@mdspdf/cli-linux-arm64-gnu", main_pkg["optionalDependencies"])
            readme = (npm_out / "cli/README.md").read_text(encoding="utf-8")
            self.assertIn(f"mdspdf-{version}-source.tar.gz", readme)
            self.assertIn("npm install -g @mdspdf/cli", readme)

            linux_arm_pkg = json.loads(
                (npm_out / "cli-linux-arm64-gnu/package.json").read_text(encoding="utf-8")
            )
            self.assertEqual(linux_arm_pkg["os"], ["linux"])
            self.assertEqual(linux_arm_pkg["cpu"], ["arm64"])
            self.assertEqual(linux_arm_pkg["libc"], ["glibc"])
            self.assertIn("arm64", linux_arm_pkg["keywords"])
            self.assertIn("LICENSE-MPL-2.0", linux_arm_pkg["files"])
            self.assertTrue((npm_out / "cli-linux-arm64-gnu/LICENSE-MPL-2.0").is_file())
            plat_readme = (npm_out / "cli-linux-arm64-gnu/README.md").read_text(encoding="utf-8")
            self.assertIn("@mdspdf/cli", plat_readme)


if __name__ == "__main__":
    unittest.main()
