"""回归覆盖 Cargo 版本触发发布、复用旧 CI 产物与源码包中的版本一致性。"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

from platforms import PLATFORMS
from publish_release import publish_github_release
from release_version import (
    read_artifact_version,
    read_workspace_version,
    require_matching_version,
    set_workspace_version,
    version_from_tag,
)
from source_bundle import build_main_source_bundle

SCRIPT = Path(__file__).with_name("release_version.py")


def make_workspace(root):
    (root / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["crates/*", "ports/upstream"]\n\n'
        '[workspace.package]\nversion = "0.9.0"\nedition = "2024"\n', encoding="utf-8"
    )
    for name in ("mdspdf-cli", "mdspdf-core"):
        member = root / "crates" / name
        member.mkdir(parents=True)
        (member / "Cargo.toml").write_text(
            f'[package]\nname = "{name}"\nversion.workspace = true\n', encoding="utf-8"
        )
    port = root / "ports/upstream"
    port.mkdir(parents=True)
    (port / "Cargo.toml").write_text('[package]\nname = "upstream"\nversion = "0.1.0"\n', encoding="utf-8")
    (root / "Cargo.lock").write_text(
        'version = 4\n\n[[package]]\nname = "mdspdf-cli"\nversion = "0.9.0"\n\n'
        '[[package]]\nname = "mdspdf-core"\nversion = "0.9.0"\n\n'
        '[[package]]\nname = "upstream"\nversion = "0.1.0"\n\n'
        '[[package]]\nname = "dependency"\nversion = "0.9.0"\nsource = "registry+example"\n', encoding="utf-8"
    )


def make_artifacts(root, version="0.9.1"):
    root.mkdir(exist_ok=True)
    for triple, plat in PLATFORMS.items():
        (root / f"build-info-{triple}.json").write_text(json.dumps({
            "version": version, "target": triple,
            "archive": f"mdspdf-{version}-{triple}{plat.package_ext}",
        }), encoding="utf-8")


class ReleaseTriggerTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        make_workspace(self.root)
        self.git("init", "--quiet")
        self.commit()
        self.before = self.git("rev-parse", "HEAD").strip()

    def git(self, *args):
        return subprocess.check_output(
            ["git", *args], cwd=self.root, text=True, encoding="utf-8", stderr=subprocess.PIPE
        )

    def commit(self):
        self.git("add", ".")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                 "commit", "-qm", "Test release trigger")

    def set_manifest_version(self, version):
        manifest = self.root / "Cargo.toml"
        text = manifest.read_text(encoding="utf-8")
        previous = read_workspace_version(self.root)
        manifest.write_text(text.replace(f'version = "{previous}"', f'version = "{version}"'), encoding="utf-8")

    def detect(self, before=None, *extra):
        output = self.root / "github-output"
        output.unlink(missing_ok=True)
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "--repo-root", str(self.root), "--check-release",
             "--before", self.before if before is None else before, *extra],
            env=dict(os.environ, MDSPDF_RELEASE_TAG="", GITHUB_OUTPUT=str(output)),
            capture_output=True, text=True, encoding="utf-8",
        )
        values = dict(line.split("=", 1) for line in output.read_text().splitlines()) if output.exists() else {}
        return result, values

    def test_only_cargo_version_change_releases_and_repairs_stale_lockfile(self):
        self.set_manifest_version("0.9.2")
        self.commit()
        result, output = self.detect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output, {
            "version": "0.9.2", "tag": "v0.9.2", "should_release": "true", "prerelease": "false",
        })
        self.assertEqual((self.root / "Cargo.lock").read_text().count('version = "0.9.2"'), 2)

    def test_dependency_change_does_not_release(self):
        with (self.root / "Cargo.toml").open("a", encoding="utf-8") as stream:
            stream.write('\n[workspace.dependencies]\nanyhow = "1"\n')
        self.commit()
        result, output = self.detect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output["should_release"], "false")

    def test_multi_commit_push_compares_against_push_before_not_parent(self):
        self.set_manifest_version("0.9.2-rc.1+build.7")
        self.commit()
        (self.root / "README.md").write_text("Another commit in the same push\n")
        self.commit()
        result, output = self.detect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output["should_release"], "true")
        self.assertEqual(output["tag"], "v0.9.2-rc.1+build.7")
        self.assertEqual(output["prerelease"], "true")

    def test_version_reverted_within_push_does_not_release(self):
        self.set_manifest_version("0.9.2")
        self.commit()
        self.set_manifest_version("0.9.0")
        self.commit()
        result, output = self.detect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output["should_release"], "false")

    def test_existing_tag_skips_release_but_similar_tag_does_not(self):
        self.set_manifest_version("0.9.2")
        self.commit()
        self.git("tag", "v0.9.2-rc.1")
        result, output = self.detect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output["should_release"], "true")
        self.git("tag", "v0.9.2")
        result, output = self.detect()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(output["should_release"], "false")

    def test_manual_run_and_new_branch_do_not_automatically_release(self):
        for before in ("", "0" * 40):
            with self.subTest(before=before):
                result, output = self.detect(before)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(output["should_release"], "false")

    def test_unknown_previous_commit_and_version_override_cannot_trigger_release(self):
        for before, extra in [("f" * 40, []), ("HEAD~1", []), (self.before, ["--tag", "v0.9.2"])]:
            with self.subTest(before=before, extra=extra):
                result, output = self.detect(before, *extra)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(output, {})


class ReleaseVersionTests(unittest.TestCase):
    def test_version_tags_accept_semver_and_reject_invalid_cargo_versions(self):
        for tag, version in [("v0.9.1", "0.9.1"), ("0.9.2-rc.1", "0.9.2-rc.1"),
                             ("v1.0.0+build.7", "1.0.0+build.7")]:
            self.assertEqual(version_from_tag(tag), version)
        for invalid in ("latest", "v01.2.3", "v0.9.1-01", "v0.9.1/other", "v0.9.1\nother", "v0.9"):
            with self.subTest(invalid=invalid), self.assertRaises(RuntimeError):
                version_from_tag(invalid)

    def test_sync_changes_workspace_packages_and_keeps_dependency_versions(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            make_workspace(root)
            set_workspace_version(root, "0.9.1")
            self.assertEqual(read_workspace_version(root), "0.9.1")
            lock = (root / "Cargo.lock").read_text(encoding="utf-8")
            self.assertEqual(lock.count('version = "0.9.1"'), 2)
            self.assertIn('name = "upstream"\nversion = "0.1.0"', lock)
            self.assertIn('name = "dependency"\nversion = "0.9.0"', lock)
            self.assertIn('version = "0.1.0"', (root / "ports/upstream/Cargo.toml").read_text())
            original = (root / "Cargo.lock").read_bytes()
            set_workspace_version(root, "0.9.1")
            self.assertEqual((root / "Cargo.lock").read_bytes(), original)

    def test_missing_lock_package_rejects_sync_before_writing_manifest(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            make_workspace(root)
            (root / "Cargo.lock").write_text('version = 4\n', encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "Cargo.lock"):
                set_workspace_version(root, "0.9.1")
            self.assertEqual(read_workspace_version(root), "0.9.0")

    def test_read_version_from_the_workspace_package_section(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            (root / "Cargo.toml").write_text(
                '[package]\nversion = "1.2.3"\n[workspace.package]\nversion = "0.9.1"\n', encoding="utf-8"
            )
            self.assertEqual(read_workspace_version(root), "0.9.1")

    def test_artifact_version_requires_all_platforms_to_agree(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            make_artifacts(root)
            self.assertEqual(read_artifact_version(root), "0.9.1")
            triple, plat = next(iter(PLATFORMS.items()))
            path = root / f"build-info-{triple}.json"
            info = json.loads(path.read_text())
            info.update(version="0.9.0", archive=f"mdspdf-0.9.0-{triple}{plat.package_ext}")
            path.write_text(json.dumps(info))
            with self.assertRaisesRegex(RuntimeError, "版本不一致"):
                read_artifact_version(root)
            path.unlink()
            with self.assertRaisesRegex(RuntimeError, "build-info"):
                read_artifact_version(root)

    def test_tag_and_binary_version_must_match_before_any_github_call(self):
        require_matching_version("v0.9.1", "0.9.1")
        with patch("publish_release.gh_json") as github:
            with self.assertRaisesRegex(RuntimeError, "重新运行 CI"):
                publish_github_release("o/r", "v0.9.1", "0.9.0", "abc", [], Path("notes"), False, False)
            github.assert_not_called()

    def test_ci_cli_stamps_tag_version_and_github_outputs(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            make_workspace(root)
            output = root / "github-output"
            result = subprocess.run(
                [sys.executable, str(SCRIPT), "--repo-root", str(root)],
                env=dict(os.environ, MDSPDF_RELEASE_TAG="v0.9.1", GITHUB_OUTPUT=str(output)),
                capture_output=True, text=True, encoding="utf-8", check=True,
            )
            self.assertIn("Release version: 0.9.1", result.stdout)
            self.assertEqual(read_workspace_version(root), "0.9.1")
            self.assertEqual(output.read_text(), "version=0.9.1\ntag=v0.9.1\n")

    def test_independent_release_uses_artifact_version_instead_of_checkout_version(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            make_workspace(root)
            make_artifacts(root / "artifacts")
            output = root / "github-output"
            command = [sys.executable, str(SCRIPT), "--repo-root", str(root), "--from-artifacts", str(root / "artifacts")]
            env = dict(os.environ, MDSPDF_RELEASE_TAG="v0.9.2", GITHUB_OUTPUT=str(output))
            rejected = subprocess.run(command, env=env, capture_output=True, text=True, encoding="utf-8")
            self.assertNotEqual(rejected.returncode, 0)
            self.assertIn("重新运行 CI", rejected.stderr)
            self.assertEqual(read_workspace_version(root), "0.9.0")
            self.assertFalse(output.exists())
            env["MDSPDF_RELEASE_TAG"] = ""
            subprocess.run(command, env=env, capture_output=True, check=True)
            self.assertEqual(read_workspace_version(root), "0.9.1")
            self.assertEqual(output.read_text(), "version=0.9.1\ntag=v0.9.1\n")

    def test_source_bundle_contains_the_version_used_to_build_binaries(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td) / "source"
            root.mkdir()
            make_workspace(root)
            (root / ".cargo").mkdir()
            (root / ".cargo/config.toml").write_text("[net]\noffline = true\n")
            (root / "engines.lock").write_text(json.dumps({
                name:{"url":f"https://example.invalid/{name}.tgz", "sha256":"unused"}
                for name in ("qpdf", "zlib", "jpeg")
            }))
            for args in (["init", "--quiet"], ["add", "."],
                         ["-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "Initial source"]):
                subprocess.run(["git", *args], cwd=root, check=True, capture_output=True)
            set_workspace_version(root, "0.9.1")
            dep = Path(td) / "dependency.tgz"
            dep.write_bytes(b"test source archive")
            real_output = subprocess.check_output

            def fake_vendor(command, **kwargs):
                if command[:2] == ["cargo", "vendor"]:
                    self.assertEqual(read_workspace_version(Path(kwargs["cwd"])), "0.9.1")
                    return '[source.crates-io]\nreplace-with = "vendored-sources"\n'
                return real_output(command, **kwargs)

            with patch("source_bundle.subprocess.check_output", side_effect=fake_vendor), patch(
                "source_bundle.fetch_cached", return_value=dep
            ):
                archive = build_main_source_bundle(Path(td) / "dist", repo_root=root)
            self.assertEqual(archive.name, "mdspdf-0.9.1-source.tar.gz")
            with tarfile.open(archive) as source:
                manifest = source.extractfile("mdspdf-0.9.1-source/Cargo.toml").read().decode()
                lock = source.extractfile("mdspdf-0.9.1-source/Cargo.lock").read().decode()
                self.assertIn('version = "0.9.1"', manifest)
                self.assertEqual(lock.count('version = "0.9.1"'), 2)


if __name__ == "__main__":
    unittest.main()
