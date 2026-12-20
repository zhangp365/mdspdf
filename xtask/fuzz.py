"""准备 PDF 种子语料并运行 cargo-fuzz 模糊测试目标。"""
import argparse
import hashlib
import shutil
import subprocess
from pathlib import Path

from platforms import ensure_utf8_stdio

ROOT = Path(__file__).resolve().parents[1]
FUZZ_DIR = ROOT / "fuzz"
PDF_TARGETS = (
    "qpdf_inspect",
    "qpdf_extract_images",
    "pdfium_extract",
    "pdfium_render",
)
ALL_TARGETS = PDF_TARGETS + ("layout_markdown",)
SEED_MAX_BYTES = 512 * 1024
SEED_DIRS = (ROOT / "tests",)
BUILTIN_PDF_SEEDS = {
    "seed_minimal.pdf": (
        b"%PDF-1.4\n"
        b"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n"
        b"2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n"
        b"3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R "
        b"/Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >> endobj\n"
        b"4 0 obj << /Length 44 >> stream\nBT /F1 12 Tf 72 720 Td (Hello mdspdf) Tj ET\nendstream endobj\n"
        b"xref\n0 5\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n"
        b"0000000115 00000 n \n0000000274 00000 n \n"
        b"trailer << /Size 5 /Root 1 0 R >>\nstartxref\n368\n%%EOF\n"
    ),
    "seed_link_annot.pdf": (
        b"%PDF-1.7\n"
        b"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n"
        b"2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n"
        b"3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >> endobj\n"
        b"4 0 obj << /Type /Annot /Subtype /Link /Rect [50 700 200 720] "
        b"/A << /Type /Action /S /URI /URI (https://example.com) >> >> endobj\n"
        b"trailer << /Root 1 0 R >>\n%%EOF\n"
    ),
    "seed_image_xobject.pdf": (
        b"%PDF-1.4\n"
        b"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n"
        b"2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n"
        b"3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R "
        b"/Resources << /XObject << /Im1 4 0 R >> >> >> endobj\n"
        b"4 0 obj << /Type /XObject /Subtype /Image /Width 2 /Height 2 "
        b"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 12 >> stream\n"
        b"\xff\x00\x00\x00\xff\x00\x00\x00\xff\xff\xff\xff\nendstream endobj\n"
        b"5 0 obj << /Length 24 >> stream\nq 100 0 0 100 10 10 cm /Im1 Do Q\nendstream endobj\n"
        b"trailer << /Root 1 0 R >>\n%%EOF\n"
    ),
    "seed_truncated.pdf": b"%PDF-1.7\n1 0 obj << /Type /Catalog /AcroForm << /Fields [2 0 R] >> >>\n",
}


def collect_pdf_seeds():
    seen = {}
    for directory in SEED_DIRS:
        if not directory.is_dir():
            continue
        for pdf in sorted(directory.rglob("*.pdf")):
            size = pdf.stat().st_size
            if size == 0 or size > SEED_MAX_BYTES:
                continue
            digest = hashlib.sha256(pdf.read_bytes()).hexdigest()
            seen.setdefault(digest, pdf)
    return seen


def seed_corpus(targets):
    seeds = collect_pdf_seeds()
    counts = {}
    for target in targets:
        corpus = FUZZ_DIR / "corpus" / target
        corpus.mkdir(parents=True, exist_ok=True)
        if target not in PDF_TARGETS:
            counts[target] = 0
            continue
        copied = 0
        for name, content in BUILTIN_PDF_SEEDS.items():
            destination = corpus / name
            if not destination.exists():
                destination.write_bytes(content)
                copied += 1
        for digest, source in seeds.items():
            destination = corpus / f"{digest[:16]}.pdf"
            if not destination.exists():
                shutil.copy2(source, destination)
                copied += 1
        counts[target] = copied
    return counts


def run_target(target, seconds, toolchain, sanitizer, max_len):
    cmd = [
        "cargo",
        f"+{toolchain}",
        "fuzz",
        "run",
        "--fuzz-dir",
        str(FUZZ_DIR),
        "--sanitizer",
        sanitizer,
        target,
        "--",
        f"-max_total_time={seconds}",
        f"-max_len={max_len}",
    ]
    if target in PDF_TARGETS:
        cmd.append(f"-dict={FUZZ_DIR / 'dictionaries/pdf.dict'}")
    subprocess.run(cmd, cwd=ROOT, check=True)


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=ALL_TARGETS, action="append")
    parser.add_argument("--all", action="store_true")
    parser.add_argument("--seed-only", action="store_true")
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--toolchain", default="nightly")
    parser.add_argument("--sanitizer", default="address")
    parser.add_argument("--max-len", type=int, default=262144)
    args = parser.parse_args()

    targets = list(ALL_TARGETS) if args.all or not args.target else args.target
    seeded = seed_corpus(targets)
    for target, count in seeded.items():
        print(f"seeded {target}: +{count} files")
    if args.seed_only:
        return
    for target in targets:
        run_target(target, args.seconds, args.toolchain, args.sanitizer, args.max_len)


if __name__ == "__main__":
    main()
