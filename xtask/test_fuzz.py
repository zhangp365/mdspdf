"""验证 cargo-fuzz 目标清单、字典与内置对抗 PDF 种子配置。"""
import unittest

from fuzz import ALL_TARGETS, BUILTIN_PDF_SEEDS, FUZZ_DIR, SEED_MAX_BYTES


class FuzzSetupChecks(unittest.TestCase):
    def test_fuzz_targets_and_seeds_exist(self):
        cargo_toml = (FUZZ_DIR / "Cargo.toml").read_text(encoding="utf-8")
        for target in ALL_TARGETS:
            self.assertIn(f'name = "{target}"', cargo_toml)
            self.assertTrue((FUZZ_DIR / "fuzz_targets" / f"{target}.rs").is_file())
        self.assertTrue((FUZZ_DIR / "dictionaries/pdf.dict").is_file())
        self.assertGreaterEqual(len(BUILTIN_PDF_SEEDS), 10)

    def test_adversarial_seeds_cover_threat_vectors(self):
        expected = {
            "seed_adversarial_actions_uri.pdf": b"/JavaScript",
            "seed_adversarial_flate_bomb.pdf": b"/FlateDecode",
            "seed_adversarial_huge_image.pdf": b"2147483647",
            "seed_adversarial_cyclic_pages.pdf": b"/CS1 /CS1",
            "seed_adversarial_deep_nesting.pdf": b"[[[[",
            "seed_adversarial_malformed_encrypt.pdf": b"/Encrypt",
            "seed_multipage_table.pdf": b"/Count 2",
        }
        for name, marker in expected.items():
            payload = BUILTIN_PDF_SEEDS[name]
            self.assertTrue(payload.startswith(b"%PDF-"))
            self.assertLess(len(payload), SEED_MAX_BYTES)
            self.assertIn(marker, payload)


if __name__ == "__main__":
    unittest.main()
