"""从 Pandoc 3.10 的默认参考文档生成可复现的 A4 / 中文模板。"""
import argparse
import hashlib
import io
import json
from pathlib import Path
import subprocess
import zipfile
from xml.dom import minidom

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
ROOT = Path(__file__).resolve().parents[1]


def child(document, parent, local):
    for node in parent.childNodes:
        if node.nodeType == node.ELEMENT_NODE and node.namespaceURI == W and node.localName == local:
            return node
    node = document.createElementNS(W, "w:" + local)
    parent.appendChild(node)
    return node


def transform(data, chinese):
    result = {}
    with zipfile.ZipFile(io.BytesIO(data)) as source:
        for name in source.namelist():
            raw = source.read(name)
            if name == "word/document.xml":
                document = minidom.parseString(raw)
                for section in document.getElementsByTagNameNS(W, "sectPr"):
                    size = child(document, section, "pgSz")
                    size.setAttributeNS(W, "w:w", "11906")
                    size.setAttributeNS(W, "w:h", "16838")
                raw = document.toxml(encoding="utf-8")
            if name == "word/styles.xml" and chinese:
                document = minidom.parseString(raw)
                defaults = document.getElementsByTagNameNS(W, "docDefaults")[0]
                fonts = child(document, child(document, child(document, defaults, "rPrDefault"), "rPr"), "rFonts")
                fonts.setAttributeNS(W, "w:eastAsia", "宋体")
                for style in document.getElementsByTagNameNS(W, "style"):
                    if style.getAttributeNS(W, "type") != "paragraph":
                        continue
                    fonts = child(document, child(document, style, "rPr"), "rFonts")
                    title = style.getAttributeNS(W, "styleId").startswith(("Heading", "Title", "Subtitle"))
                    fonts.setAttributeNS(W, "w:eastAsia", "黑体" if title else "宋体")
                    fonts.removeAttributeNS(W, "eastAsiaTheme") if fonts.hasAttributeNS(W, "eastAsiaTheme") else None
                raw = document.toxml(encoding="utf-8")
            result[name] = raw
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as package:
        for name, raw in sorted(result.items()):
            info = zipfile.ZipInfo(name, date_time=(2000, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            package.writestr(info, raw)
    return output.getvalue()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pandoc", default="pandoc")
    args = parser.parse_args()
    version = subprocess.check_output([args.pandoc, "--version"], text=True).splitlines()[0]
    assert version == "pandoc 3.10", version
    source = subprocess.check_output([args.pandoc, "--print-default-data-file=reference.docx"])
    directory = ROOT / "assets/templates"
    directory.mkdir(parents=True, exist_ok=True)
    hashes = {}
    for name, chinese in [("default", False), ("zh", True)]:
        data = transform(source, chinese)
        filename = f"reference-{name}.docx"
        (directory / filename).write_bytes(data)
        hashes[filename] = hashlib.sha256(data).hexdigest()
    lock_path = ROOT / "engines.lock"
    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    lock["docx_templates"] = {"source": "Pandoc 3.10 --print-default-data-file=reference.docx", "url": "https://github.com/jgm/pandoc/tree/3.10/data/docx", "license_source": "https://github.com/jgm/pandoc/blob/3.10/COPYING.md", "changes": "A4; zh eastAsia: 宋体 / 黑体; no embedded fonts", "sha256": hashes}
    lock_path.write_text(json.dumps(lock, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(hashes))


if __name__ == "__main__":
    main()
