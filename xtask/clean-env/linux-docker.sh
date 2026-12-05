#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BINARY="${1:-$ROOT/target/linux/release/mdspdf}"
PANDOC_ARCHIVE="${2:-$ROOT/target/downloads/pandoc-3.10-linux.tar.gz}"
REPORT="${3:-$ROOT/tests/m3/linux-clean-env.json}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp "$BINARY" "$STAGE/mdspdf"
chmod 555 "$STAGE/mdspdf"
cp "$PANDOC_ARCHIVE" "$STAGE/pandoc-3.10-linux.tar.gz"
cp "$ROOT/assets/probe.pdf" "$STAGE/probe.pdf"
mkdir -p "$STAGE/out"

cat <<'EOF' >"$STAGE/run.sh"
#!/bin/sh
set -eu
export TMPDIR=/tmp
mkdir -p /work/empty /work/app /work/run /work/old /work/pandoc
cp /bundle/mdspdf /work/app/mdspdf
chmod 555 /work/app/mdspdf /work/app
BIN=/work/app/mdspdf
run_empty() { PATH=/work/empty "$BIN" "$@"; }
run_pandoc() { PATH="$PANDOC_DIR" "$BIN" "$@"; }

run_empty --version >/work/run/version.txt
run_empty doctor --json >/work/run/doctor1.json
run_empty licenses --json >/work/run/licenses.json

run_empty /bundle/probe.pdf -o /work/run/out.md --json >/dev/null
grep -q "readable text" /work/run/out.md
run_empty merge /bundle/probe.pdf /bundle/probe.pdf -o /work/run/merged.pdf --json >/dev/null
run_empty split /work/run/merged.pdf -o /work/run/parts --json >/dev/null
printf 'clean-secret\n' >/work/run/pw.txt
run_empty encrypt /work/run/merged.pdf --password-file /work/run/pw.txt -o /work/run/locked.pdf --json >/dev/null
run_empty decrypt /work/run/locked.pdf --password-file /work/run/pw.txt -o /work/run/unlocked.pdf --json >/dev/null
run_empty extract-images /bundle/probe.pdf -o /work/run/images --json >/dev/null

mkdir -p "/work/run/中文 空间"
cp /bundle/probe.pdf "/work/run/中文 空间/测试 样本.pdf"
run_empty "/work/run/中文 空间/测试 样本.pdf" -o "/work/run/中文 空间/结果.md" --json >/dev/null
grep -q "readable text" "/work/run/中文 空间/结果.md"

set +e
run_empty /bundle/probe.pdf -o /work/run/missing.docx --json >/work/run/missing.json
RC_MISSING=$?
set -e
test "$RC_MISSING" -eq 8
test ! -e /work/run/missing.docx

printf '#!/bin/sh\nprintf "pandoc 2.19.2\\n"\n' >/work/old/pandoc
chmod 755 /work/old/pandoc
set +e
PATH=/work/old "$BIN" /bundle/probe.pdf -o /work/run/old.docx --json >/work/run/old.json
RC_OLD=$?
set -e
test "$RC_OLD" -eq 8
test ! -e /work/run/old.docx

tar -xzf /bundle/pandoc-3.10-linux.tar.gz -C /work/pandoc
PANDOC_DIR="$(dirname "$(find /work/pandoc -type f -name pandoc | head -n 1)")"
run_pandoc /bundle/probe.pdf -o /work/run/retry.docx --json >/dev/null
printf '# 净环境\n\n离线测试。\n' >/work/run/doc.md
run_pandoc /work/run/doc.md -o /work/run/doc.docx --json >/dev/null
run_pandoc /work/run/doc.docx -o /work/run/doc.html --json >/dev/null
run_pandoc /work/run/doc.html -o /work/run/doc-back.md --json >/dev/null
grep -q "离线测试。" /work/run/doc-back.md
run_pandoc doctor --json >/work/run/doctor2.json

cp /work/run/version.txt /work/run/doctor1.json /work/run/doctor2.json /work/run/licenses.json /work/run/missing.json /work/run/old.json /work/run/retry.docx /out/
grep -q ' /tmp tmpfs .*noexec' /proc/mounts && printf 'true\n' >/out/noexec.txt || printf 'false\n' >/out/noexec.txt
EOF
chmod 755 "$STAGE/run.sh"

docker run --rm \
    --user "$(id -u):$(id -g)" \
    --network none \
    --read-only \
    --tmpfs /tmp:rw,noexec,nosuid,size=256m \
    --tmpfs /work:rw,exec,size=512m \
    -v "$STAGE:/bundle:ro" \
    -v "$STAGE/out:/out:rw" \
    ubuntu:22.04@sha256:b000e69a50ff940390233025e7a337fb8469b509e2334fa4d018ac30f3e18cdb \
    /bin/sh /bundle/run.sh

python3 - "$STAGE/out" "$REPORT" <<'PY'
import json, pathlib, sys, zipfile
out = pathlib.Path(sys.argv[1])
report_path = pathlib.Path(sys.argv[2])
d1 = json.loads((out / "doctor1.json").read_text(encoding="utf-8"))
d2 = json.loads((out / "doctor2.json").read_text(encoding="utf-8"))
lic = json.loads((out / "licenses.json").read_text(encoding="utf-8"))
m = json.loads((out / "missing.json").read_text(encoding="utf-8"))
o = json.loads((out / "old.json").read_text(encoding="utf-8"))
noexec = (out / "noexec.txt").read_text(encoding="utf-8").strip() == "true"
with zipfile.ZipFile(out / "retry.docx") as zf:
    assert zf.testzip() is None and "word/document.xml" in zf.namelist()
assert d1["pdf_operations"]["available"] and not d1["document_conversion"]["available"]
assert lic["status"] == "ok" and len(lic["notices"]) >= 20
assert m["error"]["code"] == "dependency_missing" and m["outputs"] == []
assert o["error"]["code"] == "dependency_incompatible" and o["outputs"] == []
assert d2["document_conversion"]["available"] and noexec
report = {
    "schema_version": 1,
    "target": "x86_64-unknown-linux-gnu",
    "env_level": "linux_docker_offline_readonly_noexec",
    "noexec_tmpdir_verified": noexec,
    "version_line": (out / "version.txt").read_text(encoding="utf-8").splitlines()[0],
    "license_notices": len(lic["notices"]),
    "pandoc_version_after_install": d2["document_conversion"]["version"],
    "passed": True,
}
report_path.parent.mkdir(parents=True, exist_ok=True)
report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print("PASS:", json.dumps(report, ensure_ascii=False))
PY
