#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

export DEBIAN_FRONTEND=noninteractive
export PYTHONUTF8=1
export PYTHONIOENCODING=utf-8

ensure_bashrc_path() {
    local dir="$1"
    local line="export PATH=\"${dir}:\$PATH\""
    touch "$HOME/.bashrc"
    sed -i '/case \$- in/,/esac/d' "$HOME/.bashrc" 2>/dev/null || true
    grep -qxF "$line" "$HOME/.bashrc" || echo "$line" >> "$HOME/.bashrc"
    case ":$PATH:" in
        *":${dir}:"*) ;;
        *) export PATH="${dir}:$PATH" ;;
    esac
}

# 1. Ensure required system build tools on Linux if missing.
if [ "$(uname -s)" = "Linux" ] && command -v apt-get >/dev/null 2>&1; then
    missing_pkgs=()
    command -v g++ >/dev/null 2>&1 || missing_pkgs+=(build-essential)
    command -v cmake >/dev/null 2>&1 || missing_pkgs+=(cmake)
    command -v ninja >/dev/null 2>&1 || missing_pkgs+=(ninja-build)
    command -v python3 >/dev/null 2>&1 || missing_pkgs+=(python3)
    command -v curl >/dev/null 2>&1 || missing_pkgs+=(curl)
    if [ "${#missing_pkgs[@]}" -gt 0 ]; then
        apt_prefix=()
        if [ "$(id -u)" -ne 0 ] && command -v sudo >/dev/null 2>&1; then
            apt_prefix=(sudo)
        fi
        "${apt_prefix[@]}" apt-get update
        "${apt_prefix[@]}" apt-get install -y --no-install-recommends ca-certificates "${missing_pkgs[@]}"
    fi
fi

# 2. Ensure Rust toolchain pinned in rust-toolchain.toml is installed.
if [ -d "$HOME/.cargo/bin" ]; then
    ensure_bashrc_path "$HOME/.cargo/bin"
fi
if ! command -v rustup >/dev/null 2>&1; then
    curl -fsSL https://sh.rustup.rs -o /tmp/mdspdf-rustup.sh
    sh /tmp/mdspdf-rustup.sh -y --profile minimal --default-toolchain none
    rm -f /tmp/mdspdf-rustup.sh
    ensure_bashrc_path "$HOME/.cargo/bin"
fi
rustc --version
cargo --version

# 3. Install pinned Pandoc from engines.lock on Linux x86_64.
if [ "$(uname -s)" = "Linux" ] && [ "$(uname -m)" = "x86_64" ]; then
    mkdir -p "$HOME/.local/opt" "$HOME/.local/bin"
    python3 - <<'PY'
import hashlib
import json
import os
import pathlib
import tarfile
import tempfile
import urllib.request

lock = json.loads(pathlib.Path("engines.lock").read_text(encoding="utf-8"))
dep = lock["pandoc"]["linux_test_archive"]
expected_sha = dep["sha256"]

opt_dir = pathlib.Path.home() / ".local/opt"
bin_dir = pathlib.Path.home() / ".local/bin"
stamp = opt_dir / ".mdspdf-pandoc.sha256"
link_path = bin_dir / "pandoc"

if (
    stamp.is_file()
    and stamp.read_text(encoding="utf-8").strip() == expected_sha
    and link_path.exists()
    and os.access(link_path, os.X_OK)
):
    print(f"Reusing pinned Pandoc: {link_path.resolve()}", flush=True)
else:
    with tempfile.TemporaryDirectory(prefix="mdspdf-pandoc-") as tmp:
        archive = pathlib.Path(tmp) / "pandoc.tar.gz"
        print(f"Downloading pinned Pandoc from {dep['url']}", flush=True)
        urllib.request.urlretrieve(dep["url"], archive)
        actual_sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        if actual_sha != expected_sha:
            raise SystemExit(f"Pandoc SHA-256 mismatch: {actual_sha} != {expected_sha}")
        with tarfile.open(archive) as tar:
            members = tar.getmembers()
            top = members[0].name.split("/")[0]
            try:
                tar.extractall(opt_dir, filter="data")
            except TypeError:
                tar.extractall(opt_dir)
        pandoc_bin = opt_dir / top / "bin/pandoc"
        if not pandoc_bin.is_file():
            raise SystemExit(f"Expected Pandoc binary not found: {pandoc_bin}")
        tmp_link = bin_dir / ".pandoc.tmp"
        tmp_link.unlink(missing_ok=True)
        tmp_link.symlink_to(pandoc_bin)
        tmp_link.replace(link_path)
        stamp.write_text(expected_sha + "\n", encoding="utf-8")
        print(f"Installed pinned Pandoc: {pandoc_bin}", flush=True)
PY
    ensure_bashrc_path "$HOME/.local/bin"
    pandoc --version | head -n 1
fi

# 4. Fetch & build pinned native static libraries (PDFium + qpdf/zlib/libjpeg-turbo + qpdf CLI).
python3 xtask/native.py --with-qpdf-cli

# 5. Pre-fetch locked Rust workspace dependencies.
cargo fetch --locked
