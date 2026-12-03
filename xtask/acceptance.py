"""M0：使用真实 Pandoc 验证中文、表格、图片、参考文档和超时清理。"""
import argparse
import struct
import subprocess
import tempfile
import zipfile
import zlib
from pathlib import Path
from xml.etree import ElementTree as ET

from platforms import ensure_utf8_stdio

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
ET.register_namespace("w", W[1:-1])
ET.register_namespace("r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships")


def png():
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(b"\0\xff\0\0\0\xff\0" * 2)) + chunk(b"IEND", b"")


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    args = parser.parse_args()
    binary = args.binary.resolve()
    with tempfile.TemporaryDirectory(prefix="mdspdf M0 中文 ") as tmp:
        root = Path(tmp)
        image = png()
        (root / "本地 图片.png").write_bytes(image)
        source = root / "中文 文档.md"
        source.write_text("# 中文标题\n\n这是离线转换验收。\n\n| 名称 | 数量 |\n| --- | --- |\n| 苹果 | 12 |\n| 橘子 | 34 |\n\n![本地图片](<本地 图片.png>)\n", encoding="utf-8")
        reference = root / "参考 样式.docx"
        default = subprocess.run(["pandoc", "--print-default-data-file=reference.docx"], check=True, capture_output=True).stdout
        original = root / "default.docx"
        original.write_bytes(default)
        with zipfile.ZipFile(original) as src, zipfile.ZipFile(reference, "w") as dst:
            for info in src.infolist():
                data = src.read(info.filename)
                if info.filename == "word/document.xml":
                    tree = ET.fromstring(data)
                    margins = tree.find(f".//{W}pgMar")
                    if margins is None:
                        section = tree.find(f".//{W}sectPr")
                        assert section is not None
                        margins = ET.SubElement(section, f"{W}pgMar", {f"{W}{side}": "1440" for side in ("top", "right", "bottom", "left")})
                    margins.set(f"{W}left", "1729")
                    data = ET.tostring(tree, encoding="utf-8", xml_declaration=True)
                if info.filename == "word/styles.xml":
                    tree = ET.fromstring(data)
                    fonts = tree.find(f".//{W}rFonts")
                    assert fonts is not None
                    fonts.set(f"{W}eastAsia", "宋体")
                    fonts.attrib.pop(f"{W}eastAsiaTheme", None)
                    data = ET.tostring(tree, encoding="utf-8", xml_declaration=True)
                dst.writestr(info, data)
        for template in (False, True):
            output = root / f"output-{template}.docx"
            command = [str(binary), "convert", str(source), "-o", str(output)]
            if template:
                command += ["--reference-doc", str(reference)]
            subprocess.run(command, check=True)
            with zipfile.ZipFile(output) as doc:
                assert doc.testzip() is None
                document = ET.fromstring(doc.read("word/document.xml"))
                text = "".join(document.itertext())
                assert all(value in text for value in ("中文标题", "离线转换验收", "苹果", "12", "橘子", "34"))
                assert len(document.findall(f".//{W}tbl")) == 1
                assert len(document.findall(f".//{W}tr")) == 3
                media = [name for name in doc.namelist() if name.startswith("word/media/")]
                assert any(doc.read(name) == image for name in media)
                rels = ET.fromstring(doc.read("word/_rels/document.xml.rels"))
                assert any(rel.get("Target") == media[0].removeprefix("word/") for rel in rels)
                if template:
                    assert document.find(f".//{W}pgMar").get(f"{W}left") == "1729"
                    assert "宋体" in doc.read("word/styles.xml").decode("utf-8")
            before = output.read_bytes()
            refused = subprocess.run(command, capture_output=True)
            assert refused.returncode == 2 and output.read_bytes() == before
        # 大型合法 Markdown 使真实 Pandoc 转换超过任务时限，不使用假引擎代替。
        large = root / "large.md"
        large.write_text("# 超时验证\n\n" + "| 中文内容 | 表格内容 |\n| --- | --- |\n| 测试 | 数据 |\n\n" * 100_000, encoding="utf-8")
        output = root / "timeout.docx"
        result = subprocess.run([str(binary), "convert", str(large), "-o", str(output), "--timeout-seconds", "1"], capture_output=True, timeout=15)
        assert result.returncode == 6, (result.returncode, result.stderr)
        assert not output.exists()
        assert not list(root.glob(".mdspdf-*"))
        print("PASS: 中文、表格、本地图片、reference-doc、覆盖保护、真实 Pandoc 超时与清理")


if __name__ == "__main__":
    main()
