"""M2 release 验收：真实 Pandoc 矩阵、PDF → DOCX、密码与 qpdf 对照。"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile
import zlib

from platforms import ensure_utf8_stdio


TABLE_GRID_OPS = (
    "0.8 w "
    "60 700 m 420 700 l S "
    "180 670 m 420 670 l S "
    "60 640 m 420 640 l S "
    "180 610 m 420 610 l S "
    "60 530 m 420 530 l S "
    "60 530 m 60 700 l S "
    "180 530 m 180 700 l S "
    "300 530 m 300 670 l S "
    "420 530 m 420 700 l S "
)

ZH_TABLE_CMAP = (
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap "
    b"/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def "
    b"/CMapName /ZhTable def /CMapType 2 def "
    b"1 begincodespacerange <00> <FF> endcodespacerange "
    b"20 beginbfchar "
    b"<41> <533A> <42> <57DF> <43> <5E74> <44> <5EA6> <45> <8425> "
    b"<46> <6536> <47> <6536> <48> <5165> <49> <5229> <4A> <6DA6> "
    b"<4B> <534E> <4C> <4E1C> <4D> <542B> <4E> <7A0E> <4F> <5408> "
    b"<50> <8BA1> <51> <660E> <52> <7EC6> <53> <603B> <54> <989D> "
    b"endbfchar endcmap CMapName currentdict /CMap defineresource pop end end"
)


def pdf_stream(attributes, data):
    prefix = b"<< " + attributes + (b" " if attributes else b"")
    return prefix + f"/Length {len(data)} >>\nstream\n".encode() + data + b"\nendstream"


def write_minimal_pdf(path, objects):
    pdf = bytearray(b"%PDF-1.7\n")
    offsets = [0]
    for index, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf += f"{index} 0 obj\n".encode() + obj + b"\nendobj\n"
    xref = len(pdf)
    pdf += f"xref\n0 {len(offsets)}\n0000000000 65535 f \n".encode()
    pdf += b"".join(f"{offset:010d} 00000 n \n".encode() for offset in offsets[1:])
    pdf += f"trailer\n<< /Size {len(offsets)} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    path.write_bytes(pdf)


def write_table_pdf(path, cells, cmap=None):
    ops = TABLE_GRID_OPS + "".join(
        f"BT /F1 10 Tf {x} {y} Td ({text}) Tj ET " for text, x, y in cells
    )
    font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        pdf_stream(b"", ops.encode("ascii")),
    ]
    if cmap is None:
        objects.append(font + b" >>")
    else:
        objects.append(font + b" /ToUnicode 6 0 R >>")
        objects.append(pdf_stream(b"", cmap))
    write_minimal_pdf(path, objects)


def write_jpeg_flate_pdf(path, jpeg_bytes):
    content = b"q 64 0 0 64 40 40 cm /Im1 Do Q BT /F1 12 Tf 40 140 Td (mdspdf JPEG static link) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> >>",
        pdf_stream(b"/Filter /FlateDecode", zlib.compress(content)),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        pdf_stream(
            b"/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /SMask 7 0 R",
            jpeg_bytes,
        ),
        pdf_stream(
            b"/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
            zlib.compress(bytes([128]) * 256),
        ),
    ]
    write_minimal_pdf(path, objects)


def verify_stage5_tables_and_jpeg(work, root, record):
    merged_pdf = work / "merged-table.pdf"
    write_table_pdf(
        merged_pdf,
        [
            ("Region", 72, 666),
            ("FY2024 Summary", 225, 681),
            ("Revenue", 192, 651),
            ("Profit", 312, 651),
            ("East", 72, 585),
            ("520.0", 192, 621),
            ("110.5", 312, 621),
            ("480.0", 192, 590),
            ("Adjusted", 192, 548),
            ("96.2", 312, 570),
        ],
    )
    merged_docx = work / "merged-table.docx"
    record("pdf merged-table->docx", merged_pdf, "-o", merged_docx)
    with zipfile.ZipFile(merged_docx) as package:
        assert package.testzip() is None
        doc_xml = package.read("word/document.xml").decode("utf-8")
        for token in ("<w:tbl>", "<w:gridSpan", "<w:vMerge", "<w:br", "Region", "FY2024 Summary", "480.0", "Adjusted", "96.2"):
            assert token in doc_xml, (token, doc_xml)

    zh_pdf = work / "zh-merged-table.pdf"
    write_table_pdf(
        zh_pdf,
        [
            ("AB", 72, 666),
            ("CDEF", 225, 681),
            ("GH", 192, 651),
            ("IJ", 312, 651),
            ("KL", 72, 585),
            ("OP", 192, 621),
            ("ST", 312, 621),
            ("MN", 192, 590),
            ("QR", 192, 548),
            ("OPST", 312, 570),
        ],
        cmap=ZH_TABLE_CMAP,
    )
    zh_docx = work / "zh-merged-table.docx"
    zh_result = record("pdf zh-merged-table->docx", zh_pdf, "-o", zh_docx)
    assert zh_result["template"] == "builtin:zh", zh_result
    with zipfile.ZipFile(zh_docx) as package:
        assert package.testzip() is None
        styles_xml = package.read("word/styles.xml").decode("utf-8")
        assert "宋体" in styles_xml and "黑体" in styles_xml
        zh_xml = package.read("word/document.xml").decode("utf-8")
        for token in ("<w:tbl>", "<w:gridSpan", "<w:vMerge", "<w:br", "区域", "年度营收", "华东", "含税", "明细"):
            assert token in zh_xml, (token, zh_xml)

    jpeg_pdf = work / "JPEG 中文路径.pdf"
    write_jpeg_flate_pdf(jpeg_pdf, (root / "tests/fixtures/tiny.jpg").read_bytes())
    jpeg_txt = work / "jpeg-flate.txt"
    record("pdf jpeg+flate text", "extract-text", jpeg_pdf, "-o", jpeg_txt)
    assert "mdspdf JPEG static link" in jpeg_txt.read_text(encoding="utf-8")
    jpeg_images = work / "jpeg-images"
    img_result = record("pdf jpeg+smask images", "extract-images", jpeg_pdf, "-o", jpeg_images)
    assert len(img_result["images"]) == 1 and img_result["images"][0]["format"] == "png", img_result
    verify_stage6_partial_delivery(work, record, root)


def write_mixed_ocr_pdf(path, root):
    # 第 2 页是整页 JPEG 扫描图且无文字层：空白页现被视为可交付，
    # needs_ocr 拦截必须由真实扫描图页触发（与 m1 集成测试一致）。
    jpeg_bytes = (root / "tests/fixtures/tiny.jpg").read_bytes()
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 7 0 R >> >> >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /XObject << /Im1 8 0 R >> >> >>",
        pdf_stream(b"", b"BT /F1 12 Tf 72 720 Td (Stage 6 readable page one content for partial delivery check.) Tj ET"),
        pdf_stream(b"", b"q 612 0 0 792 0 0 cm /Im1 Do Q"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        pdf_stream(
            b"/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            jpeg_bytes,
        ),
    ]
    write_minimal_pdf(path, objects)


def verify_stage6_partial_delivery(work, record, root):
    mixed_pdf = work / "混合 扫描.pdf"
    write_mixed_ocr_pdf(mixed_pdf, root)
    embedded = work / "mixed-embedded.md"
    embedded_report = record("pdf mixed scan embeds ocr page", mixed_pdf, "-o", embedded, code=0)
    assert embedded_report["processed_pages"] == [1, 2] and embedded_report["skipped_pages"] == [], embedded_report
    assert embedded_report["pages_needing_ocr"] == [2], embedded_report
    assert any(
        w.get("code") == "ocr_pages_embedded" and w.get("pages") == [2]
        for w in embedded_report.get("warnings", [])
    ), embedded_report
    blocked = work / "partial-blocked.md"
    denied = record("pdf needs_ocr blocks no-images", mixed_pdf, "--no-images", "-o", blocked, code=4)
    assert denied["error"]["code"] == "needs_ocr" and not blocked.exists(), denied
    delivered = work / "partial-delivered.md"
    partial = record("pdf allow-partial delivery", mixed_pdf, "--no-images", "--allow-partial", "-o", delivered, code=7)
    assert partial["status"] == "partial", partial
    assert partial["processed_pages"] == [1] and partial["skipped_pages"] == [2], partial
    assert "Stage 6 readable page one content" in delivered.read_text(encoding="utf-8")


def main():
    ensure_utf8_stdio()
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
        verify_stage5_tables_and_jpeg(work, root, record)
    data = {"passed": len(results), "pandoc": subprocess.check_output(["pandoc", "--version"], text=True).splitlines()[0], "checks": results}
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"M2 acceptance passed: {len(results)} checks ({data['pandoc']})")


if __name__ == "__main__":
    main()
