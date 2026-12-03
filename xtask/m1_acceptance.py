"""M1 真实引擎验收：高级入口、标准流、配置与 Agent 常见命令回放。"""
import argparse
import json
import io
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

from platforms import ensure_utf8_stdio


def main():
    ensure_utf8_stdio()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--qpdf-reference", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    sample = Path(__file__).resolve().parents[1] / "assets/probe.pdf"

    def zip_contents(data):
        # Pandoc 默认参考文档的 ZIP 时间戳随调用时间变化，逐条比较实际内容。
        with zipfile.ZipFile(io.BytesIO(data)) as package:
            assert package.testzip() is None
            return {name: package.read(name) for name in package.namelist()}

    def call(*words, code=0, **kwargs):
        result = subprocess.run([str(binary), *map(str, words)], capture_output=True, timeout=30, **kwargs)
        assert result.returncode == code, (words, result.returncode, result.stdout, result.stderr)
        return result

    with tempfile.TemporaryDirectory(prefix="mdspdf M1 中文 ") as tmp:
        root = Path(tmp)
        source = root / "中文 空格.pdf"
        shutil.copyfile(sample, source)
        # 命令回放只验证任务交付；不将它统计为独立 Agent 盲测成功率。
        tasks = []
        def record(name, *words):
            result = call(*words, "--json")
            report = json.loads(result.stdout)
            assert report["status"] == "ok"
            tasks.append({"task": name, "exit": result.returncode, "operation": report["operation"]})
            return report

        record("查看摘要", source)
        md = root / "out.md"
        record("提取 Markdown", source, "-o", md)
        assert "readable text" in md.read_text(encoding="utf-8")
        merged = root / "merged.pdf"
        assert record("合并", source, source, "-o", merged)["pages"] == 2
        selected = root / "selected.pdf"
        assert record("选页", merged, "--pages", "2,1,1", "-o", selected)["processed_pages"] == [2, 1, 1]
        assert len(record("拆分", "split", selected, "-o", root / "parts")["outputs"]) == 3
        assert json.loads(call("info", "--json", source).stdout)["pages"] == 1
        assert json.loads(call("--json", "info", source).stdout)["pages"] == 1
        assert call("split", "--help").stdout.startswith(b"mdspdf split in.pdf -o parts/")
        assert call("--help").stdout.decode("utf-8").startswith("mdspdf：")
        (root / "info").write_bytes(source.read_bytes())
        call("-f", "pdf", "-t", "gfm", "-o", root / "named.md", "--", "info", cwd=root)
        assert "readable text" in (root / "named.md").read_text(encoding="utf-8")
        # qpdf 与同版本库的页数检查、状态和标准流。
        assert call("qpdf", "--show-npages", selected).stdout.strip() == b"3"
        assert b"checking" in call("qpdf", "--check", source).stdout.lower()
        assert call("qpdf", "--show-pages", "--with-images", source).stdout
        assert call("qpdf", "--show-object=1", source).stdout
        call("qpdf", "--is-encrypted", source, code=2)
        call("qpdf", "--requires-password", source, code=2)
        call("qpdf", "--decrypt", source, code=2)
        if args.qpdf_reference:
            reference = args.qpdf_reference.resolve()
            assert b"12.4.2" in subprocess.run([str(reference), "--version"], check=True, capture_output=True).stdout
            for options in [["--show-npages"], ["--check"], ["--show-pages"], ["--show-object=1"], ["--show-encryption"], ["--is-encrypted"], ["--requires-password"]]:
                direct = subprocess.run([str(reference), *options, str(source.resolve())], capture_output=True)
                wrapped = call("qpdf", *options, source, code=direct.returncode)
                normalize = lambda data: re.sub(rb"checking [^\r\n]+\r?\n", b"checking INPUT\n", data).replace(b"\r\n", b"\n")
                assert normalize(wrapped.stdout) == normalize(direct.stdout), options
            broken = root / "broken.pdf"
            broken.write_bytes(b"broken")
            direct = subprocess.run([str(reference), "--check", str(broken)], capture_output=True)
            call("qpdf", "--check", broken, code=direct.returncode)
        # 缺失依赖诊断不生成文件。
        output = root / "missing.docx"
        environment = dict(os.environ, PATH=str(root))
        missing = json.loads(call(md, "-o", output, "--json", env=environment, code=8).stdout)
        assert missing["error"]["code"] == "dependency_missing" and missing["outputs"] == []
        assert missing["dependency"]["found_version"] is None and missing["suggestions"]
        assert not output.exists()
        # 高级 Pandoc 与直接调用对照 stdin/stdout、正常错误退出码、模板和默认资源。
        pandoc = shutil.which("pandoc")
        assert pandoc, "此验收需要真实 Pandoc 3.10+"
        for words, data in [(["-f", "gfm", "-t", "html"], b"# heading\n\nbody\n"), (["-f", "gfm", "-t", "gfm", "--columns=0"], b"text")]:
            direct = subprocess.run([pandoc, *words], input=data, capture_output=True)
            wrapped = call("pandoc", *words, input=data, code=direct.returncode)
            assert wrapped.stdout == direct.stdout and wrapped.stderr == direct.stderr
        reference = call("pandoc", "--print-default-data-file=reference.docx").stdout
        assert zip_contents(reference) == zip_contents(subprocess.run([pandoc, "--print-default-data-file=reference.docx"], check=True, capture_output=True).stdout)
        reference_path = root / "参考.docx"
        call("pandoc", "-o", reference_path, "--print-default-data-file=reference.docx")
        assert zip_contents(reference_path.read_bytes()) == zip_contents(reference)
        with zipfile.ZipFile(reference_path) as package:
            assert package.testzip() is None
        template = root / "layout.html"
        template.write_text("<article>$body$</article>", encoding="utf-8")
        result = call("pandoc", md, "-t", "html", "--standalone", "--template", template)
        direct = subprocess.run([pandoc, str(md), "-t", "html", "--standalone", "--template", str(template)], capture_output=True, check=True)
        assert result.stdout == direct.stdout
        defaults = root / "book.yaml"
        defaults.write_text('from: gfm\nto: docx\ninput-files:\n  - "${.}/out.md"\nreference-doc: "${.}/参考.docx"\noutput-file: "${.}/配置.docx"\nresource-path:\n  - "${.}"\n', encoding="utf-8")
        call("pandoc", f"--defaults={defaults}")
        with zipfile.ZipFile(root / "配置.docx") as package:
            assert b"readable text" in package.read("word/document.xml")
        for text in ["filters: [bad.lua]", "defaults: [other.yaml]", "to: ./writer.lua", "output-file: bad.pdf"]:
            defaults.write_text(text, encoding="utf-8")
            assert b"unsupported_option" in call("pandoc", "--defaults", defaults, code=2).stderr
        assert b"path_unreachable" in call("pandoc", "no-such-file.md", code=2).stderr
        # PDF → Pandoc Markdown/HTML 也使用所选原始页码。
        assert b"readable text" in call(source, "-t", "markdown").stdout
        assert b"readable text" in call(source, "-t", "html").stdout
        diagnostic = json.loads(call("doctor", "--json").stdout)
        assert diagnostic["pdf_operations"]["available"] and diagnostic["document_conversion"]["available"]
        assert not list(root.glob(".mdspdf-*"))
        print(json.dumps({"command_replay": tasks, "pandoc_version": diagnostic["document_conversion"]["version"], "status": "passed"}, ensure_ascii=False))


if __name__ == "__main__":
    main()
