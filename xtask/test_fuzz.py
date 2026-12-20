"""验证 cargo-fuzz 目标清单、字典与内置 PDF 种子配置。"""
import unittest

from fuzz import ALL_TARGETS, BUILTIN_PDF_SEEDS, FUZZ_DIR


class FuzzSetupChecks(unittest.TestCase):
    def test_fuzz_targets_and_seeds_exist(self):
        cargo_toml = (FUZZ_DIR / "Cargo.toml").read_text(encoding="utf-8")
        for target in ALL_TARGETS:
            self.assertIn(f'name = "{target}"', cargo_toml)
            self.assertTrue((FUZZ_DIR / "fuzz_targets" / f"{target}.rs").is_file())
        self.assertTrue((FUZZ_DIR / "dictionaries/pdf.dict").is_file())
        self.assertGreaterEqual(len(BUILTIN_PDF_SEEDS), 3)


if __name__ == "__main__":
    unittest.main()
