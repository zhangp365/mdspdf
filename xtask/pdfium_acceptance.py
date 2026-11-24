"""Stage 1A：真实联编、JPEG/Flate 解码、内存提取、依赖和二进制体积验收。"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import zlib

ROOT = Path(__file__).resolve().parents[1]


def jpeg_fixture(path):
    def stream(attributes, data):
        return b"<< " + attributes + f" /Length {len(data)} >>\nstream\n".encode() + data + b"\nendstream"

    # SMask 让 qpdf 真正进入 JPEG 解码路径，而非直接复制原始 JPEG。
    content = b"q 64 0 0 64 40 40 cm /Im1 Do Q BT /F1 12 Tf 40 140 Td (mdspdf JPEG static link) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> >>",
        stream(b"/Filter /FlateDecode", zlib.compress(content)),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        stream(b"/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /SMask 7 0 R",
               (ROOT / "tests/fixtures/tiny.jpg").read_bytes()),
        stream(b"/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
               zlib.compress(bytes([128]) * 256)),
    ]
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


def build(output, pdfium):
    command = ["cargo", "build", "--locked", "--release", "-p", "mdspdf-cli", "--example", "native_spike"]
    if pdfium:
        command += ["--features", "pdfium-spike"]
    subprocess.run(command, cwd=ROOT, check=True)
    extension = ".exe" if sys.platform == "win32" else ""
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    destination = output / (("qpdf-pdfium" if pdfium else "qpdf-baseline") + extension)
    shutil.copy2(target / "release/examples" / ("native_spike" + extension), destination)
    return destination


def run_probe(binary, path):
    result = subprocess.run([str(binary), str(path)], check=True, capture_output=True, text=True,
                            encoding="utf-8", timeout=60)
    return json.loads(result.stdout)


def check_dependencies(binary, output, pdfium):
    command = [sys.executable, str(ROOT / "xtask/check_binary.py"), str(binary), "--report", str(output)]
    if pdfium:
        command.append("--require-pdfium")
    subprocess.run(command, cwd=ROOT, check=True)
    return json.loads(output.read_text(encoding="utf-8"))


def check_standalone(output):
    # 单独链接 PDFium，不让 qpdf 的静态 GCC 展开库掩盖本 crate 的运行时依赖。
    result = subprocess.run(["cargo", "test", "--locked", "-p", "opendataloader-rs", "--lib",
                             "--no-run", "--message-format=json"], cwd=ROOT, check=True,
                            capture_output=True, text=True, encoding="utf-8")
    artifacts = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
    binary = next(Path(item["executable"]) for item in artifacts
                  if item.get("reason") == "compiler-artifact" and item.get("executable")
                  and item["target"]["name"] == "opendataloader_rs")
    subprocess.run([str(binary)], check=True, cwd=ROOT)
    return check_dependencies(binary, output / "standalone-dependencies.json", True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    fixture = output / "JPEG 中文路径.pdf"
    jpeg_fixture(fixture)
    baseline = build(output, False)
    linked = build(output, True)
    cases = []
    for path, expected in [(ROOT / "assets/probe.pdf", "mdspdf"), (fixture, "mdspdf JPEG static link")]:
        before = run_probe(baseline, path)
        after = run_probe(linked, path)
        assert before["qpdf_pages"] == after["qpdf_pages"] == 1, (before, after)
        assert before["exception_alternation_passed"] and after["exception_alternation_passed"], (before, after)
        assert after["pdfium"] and expected in after["text"], after
        assert after["first_fill_rgba"] == [0, 0, 0, 255], after
        assert before["qpdf_images"] == after["qpdf_images"], (before, after)
        assert after == run_probe(linked, path), "重复加载/渲染结果不稳定"
        if path == fixture:
            assert any(image["format"] == "raw" and image["bytes"] == 768 for image in after["qpdf_images"]), after
        cases.append({"input": path.name, "baseline": before, "linked": after})
    assert cases[0]["linked"]["render_checksum"] != cases[1]["linked"]["render_checksum"]
    before = check_dependencies(baseline, output / "baseline-dependencies.json", False)
    after = check_dependencies(linked, output / "pdfium-dependencies.json", True)
    standalone = check_standalone(output)
    lock = json.loads((ROOT / "engines.lock").read_text(encoding="utf-8"))
    report = {"passed": True, "pdfium_version": lock["pdfium"]["version"],
              "baseline": before, "linked": after, "standalone": standalone,
              "size_delta_bytes": after["bytes"] - before["bytes"], "cases": cases}
    (output / "acceptance.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"PASS: qpdf + PDFium 静态联编、JPEG/Flate、提取/渲染；体积增量 {report['size_delta_bytes']:,} bytes")


if __name__ == "__main__":
    main()
