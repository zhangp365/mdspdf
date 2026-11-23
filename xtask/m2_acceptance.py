"""M2 release 验收：真实 Pandoc 矩阵、PDF → DOCX、密码与 qpdf 对照。"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--qpdf-reference", type=Path, required=True)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    qpdf = args.qpdf_reference.resolve()
    root = Path(__file__).resolve().parents[1]
    assert shutil.which("pandoc"), "需要真实 Pandoc 3.10+"
    results = []

    def call(*words, code=0, **kwargs):
        result = subprocess.run([str(binary), *map(str, words)], capture_output=True, timeout=45, **kwargs)
        assert result.returncode == code, (words, result.returncode, result.stdout, result.stderr)
        return result

    def record(name, *words, code=0, **kwargs):
        result = call(*words, "--json", code=code, **kwargs)
        report = json.loads(result.stdout)
        results.append({"name": name, "exit": code, "status": report["status"]})
        return report

    with tempfile.TemporaryDirectory(prefix="mdspdf M2 中文 ") as directory:
        work = Path(directory)
        pdf = work / "report.pdf"
        shutil.copyfile(root / "assets/probe.pdf", pdf)
        md, html, docx = [work / name for name in ["notes.md", "page.html", "notes.docx"]]
        md.write_text("# Heading\n\nEditable 中文 body\n\n| A | B |\n|---|---|\n| x | y |\n", encoding="utf-8")
        html.write_text("<html><body><h1>Heading</h1><p>Editable 中文 body</p></body></html>", encoding="utf-8")
        record("matrix seed", md, "-o", docx)
        for source, input_file in [("gfm", md), ("markdown", md), ("html", html), ("docx", docx)]:
            for target, suffix in [("gfm", "md"), ("markdown", "md"), ("html", "html"), ("docx", "docx"), ("plain", "txt")]:
                output = work / f"{source}-{target}.{suffix}"
                if source == target:
                    environment = dict(os.environ, PATH=str(work))
                    result = record(f"reject {source}", input_file, "-f", source, "-t", target, "-o", output, code=2, env=environment)
                    assert result["error"]["code"] == "unsupported_format"
                    assert not output.exists()
                    continue
                record(f"{source}->{target}", input_file, "-f", source, "-t", target, "-o", output)
                if target == "docx":
                    with zipfile.ZipFile(output) as package:
                        assert package.testzip() is None
                        assert b"Editable" in package.read("word/document.xml")
                else:
                    text = output.read_text(encoding="utf-8")
                    assert "Editable" in text
                    if target == "html":
                        assert "<html" in text and "<title>" in text
        for target, suffix in [("gfm", "md"), ("markdown", "md"), ("html", "html"), ("docx", "docx"), ("plain", "txt")]:
            output = work / f"pdf-{target}.{suffix}"
            result = record(f"pdf->{target}", pdf, "-t", target, "-o", output)
            assert result["processed_pages"] == [1]
            if target == "docx":
                assert result["template"] == "builtin:default"
                with zipfile.ZipFile(output) as package:
                    assert package.testzip() is None
            if target == "html":
                assert "<html" in output.read_text(encoding="utf-8")
        text = work / "extracted.txt"
        record("extract text", "extract-text", pdf, "-o", text)
        assert call("extract-text", pdf).stdout == text.read_bytes()
        images = work / "empty-images"
        result = record("empty images", "extract-images", pdf, "-o", images)
        assert images.is_dir() and not list(images.iterdir())
        assert any(w["code"] == "no_images" for w in result["warnings"])
        password, owner = work / "user.txt", work / "owner.txt"
        password.write_text("open-secret", encoding="utf-8")
        owner.write_text("owner-secret", encoding="utf-8")
        encrypted = work / "encrypted.pdf"
        result = record("encrypt R6", "encrypt", pdf, "--password-file", password, "--owner-password-file", owner, "-o", encrypted)
        assert result["encryption"] == {"algorithm": "AES-256", "user_password": True}
        reference = subprocess.run([str(qpdf), "--show-encryption", f"--password-file={password}", str(encrypted)], check=True, capture_output=True).stdout
        assert b"R = 6" in reference and b"AESv3" in reference
        record("missing password", encrypted, code=3)
        record("encrypted text", encrypted, "--password-file", password, "-o", work / "encrypted.txt")
        for name, secret in [("user", password), ("owner", owner)]:
            output = work / f"decrypted-{name}.pdf"
            result = record(f"decrypt {name}", "decrypt", encrypted, "--password-file", secret, "-o", output)
            assert result["was_encrypted"] and not result["output_encrypted"]
            subprocess.run([str(qpdf), "--check", str(output)], check=True, capture_output=True)
        owner_only = work / "owner-only.pdf"
        record("owner-only encryption", "encrypt", pdf, "--owner-password-file", owner, "-o", owner_only)
        result = record("owner-only read", owner_only)
        assert result["encrypted"] and result["pages_needing_ocr"] == []
        rewritten = work / "optimized.pdf"
        result = record("encrypted optimization", "optimize", encrypted, "--password-file", password, "-o", rewritten)
        assert result["output_encrypted"] and result["input_bytes"] > 0
        result = record("reject encrypted encryption", "encrypt", encrypted, "--password-file", password, "-o", work / "twice.pdf", code=2)
        assert result["error"]["code"] == "invalid_arguments"
    data = {"passed": len(results), "pandoc": subprocess.check_output(["pandoc", "--version"], text=True).splitlines()[0], "checks": results}
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"M2 acceptance passed: {len(results)} checks ({data['pandoc']})")


if __name__ == "__main__":
    main()
