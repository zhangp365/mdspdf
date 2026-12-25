#!/usr/bin/env bash
set -euo pipefail
cd /work
export DEBIAN_FRONTEND=noninteractive
export PYTHONUTF8=1
export PYTHONIOENCODING=utf-8
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
case "$(uname -m)" in
    x86_64|amd64)
        TRIPLE="x86_64-unknown-linux-gnu"
        PANDOC_KEY="linux_test_archive"
        CARGO_TARGET_SUBDIR="linux"
        ;;
    aarch64|arm64)
        TRIPLE="aarch64-unknown-linux-gnu"
        PANDOC_KEY="linux_arm64_test_archive"
        CARGO_TARGET_SUBDIR="linux-arm64"
        ;;
    *)
        echo "Unsupported Linux architecture: $(uname -m)" >&2
        exit 1
        ;;
esac
apt-get update
apt-get install -y --no-install-recommends build-essential ca-certificates curl git python3 python3-pip python-is-python3
git config --global --add safe.directory /work
export PATH="$HOME/.cargo/bin:$PATH"
python3 -m pip install cmake==3.31.6 ninja==1.11.1.3
if ! command -v cargo >/dev/null; then
    curl -fsSL https://sh.rustup.rs -o /tmp/mdspdf-rustup.sh
    sh /tmp/mdspdf-rustup.sh -y --profile minimal --default-toolchain 1.96.1
fi
if [ "${TRIPLE}" = "aarch64-unknown-linux-gnu" ]; then
    rustc --version
    RUST_BIN="$(rustc --print sysroot)/lib/rustlib/${TRIPLE}/bin"
    if [ -x "${RUST_BIN}/gcc-ld/ld.lld" ]; then
        RUST_GCC_LD="${RUST_BIN}/gcc-ld"
    elif [ -x "${RUST_BIN}/rust-lld" ]; then
        RUST_GCC_LD="/tmp/mdspdf-gcc-ld"
        mkdir -p "${RUST_GCC_LD}"
        cat > "${RUST_GCC_LD}/ld.lld" <<EOF
#!/bin/sh
exec "${RUST_BIN}/rust-lld" -flavor gnu "\$@"
EOF
        chmod +x "${RUST_GCC_LD}/ld.lld"
    else
        echo "Missing Rust bundled LLD in ${RUST_BIN}" >&2
        exit 1
    fi
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-static-libstdc++ -C link-arg=-static-libgcc -C link-arg=-B${RUST_GCC_LD} -C link-arg=-fuse-ld=lld"
fi
PANDOC_KEY="$PANDOC_KEY" python3 - <<'PY'
import hashlib, json, os, pathlib, urllib.request
dep = json.loads(pathlib.Path('engines.lock').read_text())['pandoc'][os.environ['PANDOC_KEY']]
archive = pathlib.Path('/tmp/mdspdf-pandoc.tar.gz')
urllib.request.urlretrieve(dep['url'], archive)
assert hashlib.sha256(archive.read_bytes()).hexdigest() == dep['sha256']
PY
tar -xzf /tmp/mdspdf-pandoc.tar.gz -C /opt
export PATH="/opt/pandoc-3.10/bin:$PATH"
export CARGO_TARGET_DIR="/work/target/${CARGO_TARGET_SUBDIR}"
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
python3 xtask/check_binary.py "${CARGO_TARGET_DIR}/release/mdspdf" --require-pdfium --report "target/m3/${TRIPLE}-binary.json"
python3 xtask/acceptance.py --binary "${CARGO_TARGET_DIR}/release/mdspdf"
python3 xtask/m1_acceptance.py --binary "${CARGO_TARGET_DIR}/release/mdspdf" --qpdf-reference "target/native-build/${TRIPLE}/qpdf/qpdf/qpdf"
python3 xtask/m2_acceptance.py --binary "${CARGO_TARGET_DIR}/release/mdspdf" --qpdf-reference "target/native-build/${TRIPLE}/qpdf/qpdf/qpdf" --report "target/m3/${TRIPLE}-m2-acceptance.json"
STRESS_EXTRA=()
if [ -d /mnt/mdspdf-full ]; then
    STRESS_EXTRA=(--disk-full-dir /mnt/mdspdf-full)
fi
python3 xtask/m3_stress.py --binary "${CARGO_TARGET_DIR}/release/mdspdf" "${STRESS_EXTRA[@]}" --report "target/m3/${TRIPLE}-stress.json"
python3 xtask/release.py --binary "${CARGO_TARGET_DIR}/release/mdspdf" --check --output-dir target/dist
cp "target/native/${TRIPLE}/pdfium/args.gn" "target/m3/${TRIPLE}.args.gn"
chmod -R a+rX target/native target/native-build target/downloads target/m3 target/dist
