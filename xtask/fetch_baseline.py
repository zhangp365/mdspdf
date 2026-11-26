"""按固定清单下载 M0 公开 PDF 和参考文件，并校验 SHA-256。"""

import argparse
import hashlib
import json
from pathlib import Path
from tempfile import NamedTemporaryFile
from urllib.parse import quote
from urllib.request import Request, urlopen
import zlib


ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "tests" / "pdf-baseline.json"


def download_blocks(source: dict, artifact: dict):
    if archive_name := artifact.get("archive"):
        archive = source["archives"][archive_name]
        start, end = artifact["deflate_range"]
        byte_range = f"{start}-{end}"
        request = Request(archive["url"], headers={"Range": f"bytes={byte_range}"})
        with urlopen(request, timeout=60) as response:
            expected_range = f"bytes {byte_range}/{archive['size']}"
            if response.status != 206 or response.headers.get("Content-Range") != expected_range:
                raise ValueError(f"{archive_name} 未返回清单指定的字节范围")
            compressed = response.read(end - start + 1)
        # 清单固定的是 ZIP 条目的原始 DEFLATE 数据范围，解压后统一校验文件摘要。
        yield zlib.decompress(compressed, -zlib.MAX_WBITS)
        return

    repo, revision = source["repo"], source["revision"]
    if source.get("host") == "github":
        base_url = f"https://raw.githubusercontent.com/{repo}/{revision}"
    else:
        base_url = f"https://huggingface.co/datasets/{repo}/resolve/{revision}"
    url = f"{base_url}/{quote(artifact['path'], safe='/')}"
    with urlopen(url, timeout=60) as response:
        while block := response.read(1024 * 1024):
            yield block


def fetch_file(source: dict, artifact: dict, destination: Path) -> None:
    sha256 = artifact["sha256"]
    if destination.exists():
        if hashlib.sha256(destination.read_bytes()).hexdigest() != sha256:
            raise ValueError(f"{destination} 的 SHA-256 不一致，请移走该文件后重试")
        return

    temporary = None
    try:
        with NamedTemporaryFile(dir=destination.parent, delete=False) as output:
            temporary = Path(output.name)
            digest = hashlib.sha256()
            for block in download_blocks(source, artifact):
                digest.update(block)
                output.write(block)
        if digest.hexdigest() != sha256:
            raise ValueError("下载文件的 SHA-256 不一致")
        temporary.replace(destination)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", type=Path, default=MANIFEST,
                        help="样本清单，默认使用原有45份基线")
    parser.add_argument(
        "--output", type=Path, default=ROOT / "target" / "pdf-baseline" / "inputs"
    )
    args = parser.parse_args()

    manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
    samples = manifest["samples"]
    expected = {Path(f"{sample['id']}.pdf") for sample in samples}
    args.output.mkdir(parents=True, exist_ok=True)
    unexpected = sorted(
        path.relative_to(args.output)
        for path in args.output.rglob("*")
        if path.is_file() and path.suffix.lower() == ".pdf"
        and path.relative_to(args.output) not in expected
    )
    if unexpected:
        parser.exit(1, f"{args.output} 含未列入清单的 PDF：{unexpected[0]}\n")

    reference_formats = {"markdown": ".md", "docx": ".docx"}
    reference_counts = dict.fromkeys(reference_formats, 0)
    for sample in samples:
        files = [(sample, ".pdf")]
        for kind, suffix in reference_formats.items():
            if reference := sample.get(kind):
                files.append((reference, suffix))
                reference_counts[kind] += 1
        for artifact, suffix in files:
            source = manifest["sources"][artifact["source"]]
            destination = args.output / f"{sample['id']}{suffix}"
            try:
                fetch_file(source, artifact, destination)
            except (OSError, ValueError, zlib.error) as exc:
                parser.exit(1, f"{destination.name} 获取或校验失败：{exc}\n")
            print(f"OK {destination.name}", flush=True)
    print(
        f"已校验 {len(samples)} 份 PDF、{reference_counts['markdown']} 份参考 Markdown、"
        f"{reference_counts['docx']} 份参考 Word：{args.output}"
    )


if __name__ == "__main__":
    main()
