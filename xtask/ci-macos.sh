#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [ -z "${DEVELOPER_DIR:-}" ]; then
    for candidate in /Applications/Xcode_16.4.app /Applications/Xcode_16.3.app /Applications/Xcode_16.2.app /Applications/Xcode.app; do
        if [ -d "$candidate/Contents/Developer" ]; then
            export DEVELOPER_DIR="$candidate/Contents/Developer"
            break
        fi
    done
fi
xcodebuild -version
export MACOSX_DEPLOYMENT_TARGET=12.0
export PYTHONUTF8=1
export PYTHONIOENCODING=utf-8
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0

TOOLS_VENV="/tmp/mdspdf-build-tools"
if [ ! -x "$TOOLS_VENV/bin/ninja" ]; then
    python3 -m venv "$TOOLS_VENV"
    "$TOOLS_VENV/bin/pip" install --quiet cmake==3.31.6 ninja==1.11.1.3
fi
export PATH="$TOOLS_VENV/bin:$HOME/.cargo/bin:$PATH"

python3 - <<'PY'
import hashlib, json, pathlib, urllib.request
dep = json.loads(pathlib.Path('engines.lock').read_text(encoding='utf-8'))['pandoc']['macos_arm64_test_archive']
archive = pathlib.Path('/tmp/mdspdf-pandoc-mac.zip')
if not archive.exists() or hashlib.sha256(archive.read_bytes()).hexdigest() != dep['sha256']:
    urllib.request.urlretrieve(dep['url'], archive)
assert hashlib.sha256(archive.read_bytes()).hexdigest() == dep['sha256']
PY
rm -rf /tmp/mdspdf-pandoc
unzip -q /tmp/mdspdf-pandoc-mac.zip -d /tmp/mdspdf-pandoc
PANDOC_BIN="$(dirname "$(find /tmp/mdspdf-pandoc -type f -name pandoc | head -n 1)")"
chmod +x "$PANDOC_BIN/pandoc"
export PATH="$PANDOC_BIN:$PATH"
pandoc --version

rustc -vV
mkdir -p target/m3
python3 xtask/native.py --with-qpdf-cli
python3 xtask/sync_licenses.py --check --require-native
python3 -m unittest discover -s xtask -p "test_*.py"
cargo test --locked -p opendataloader-rs --no-default-features
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --all-targets --features mdspdf-cli/test-hooks -- -D warnings
cargo test --locked --workspace --features mdspdf-cli/test-hooks
cargo build --locked --release -p mdspdf-cli
python3 xtask/check_binary.py target/release/mdspdf --require-pdfium --report target/m3/aarch64-apple-darwin-binary.json
python3 xtask/acceptance.py --binary target/release/mdspdf
python3 xtask/m1_acceptance.py --binary target/release/mdspdf --qpdf-reference target/native-build/aarch64-apple-darwin/qpdf/qpdf/qpdf
python3 xtask/m2_acceptance.py --binary target/release/mdspdf --qpdf-reference target/native-build/aarch64-apple-darwin/qpdf/qpdf/qpdf --report target/m3/aarch64-apple-darwin-m2-acceptance.json
python3 xtask/m3_stress.py --binary target/release/mdspdf --report target/m3/aarch64-apple-darwin-stress.json
bash xtask/clean-env/macos-runner-clean.sh target/release/mdspdf /tmp/mdspdf-pandoc-mac.zip target/m3/aarch64-apple-darwin-clean-env.json
python3 xtask/release.py --binary target/release/mdspdf --check --output-dir target/dist
cp target/native/aarch64-apple-darwin/pdfium/args.gn target/m3/aarch64-apple-darwin.args.gn
