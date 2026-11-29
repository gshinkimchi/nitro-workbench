#!/usr/bin/env bash
# Build the official pinned Python and C bindings and place them beside target/debug.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
build="${CARGO_TARGET_DIR:-$root/target}"
mkdir -p "$build"
build=$(cd -- "$build" && pwd)

if ! command -v uv >/dev/null; then
    echo "Install uv from https://docs.astral.sh/uv/getting-started/installation/ to prepare the script runtime." >&2
    exit 1
fi

revision=$(sed -nE '/^roadrunner_nitro[[:space:]]*=/s/.*rev[[:space:]]*=[[:space:]]*"([0-9a-f]{40})".*/\1/p' "$root/Cargo.toml")
source_dir="${NITRO_SOURCE_DIR:-$build/nitro-upstream}"
runtime="$build/nitro-runtime"
profile="${NITRO_RUNTIME_PROFILE:-dev}"
case "$profile" in
    dev) output=debug ;;
    release) output=release ;;
    *) echo "NITRO_RUNTIME_PROFILE must be dev or release." >&2; exit 1 ;;
esac

if [[ ! -d "$source_dir/.git" && ! -f "$source_dir/.git" ]]; then
    git init "$source_dir"
    git -C "$source_dir" fetch --depth 1 https://github.com/gshinkimchi/libroadrunner_nitro.git "$revision"
    git -C "$source_dir" checkout --detach FETCH_HEAD
fi
if [[ "$(git -C "$source_dir" rev-parse HEAD)" != "$revision" ]]; then
    echo "The Nitro source checkout must be on revision $revision." >&2
    exit 1
fi
source_dir=$(cd "$source_dir" && pwd)

uv python install 3.12.14 --managed-python
python=$(uv python find 3.12.14 --managed-python)
wheel_dir=$(mktemp -d "$build/nitro-wheel.XXXXXXXX")
staging=$(mktemp -d "$build/nitro-runtime.XXXXXXXX")
cleanup() {
    rm -rf -- "$wheel_dir" "$staging"
}
trap cleanup EXIT

printf '%s %s\n' "$revision" "$profile" > "$staging/build-info.txt"
export CARGO_TARGET_DIR="$build/nitro-bindings"
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_RELEASE_LTO=thin
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
# The upstream config targets the builder’s CPU. Override its rustflags for
# a portable runtime on machines of the same architecture.
export CARGO_ENCODED_RUSTFLAGS=""
cd "$root"
uvx --from 'maturin==1.16.0' maturin build --locked --profile "$profile" \
    --manifest-path "$source_dir/Cargo.toml" --interpreter "$python" --out "$wheel_dir"
cargo build --locked --profile "$profile" --manifest-path "$source_dir/Cargo.toml" \
    -p roadrunner_nitro_c_api

case "$(uname -s)" in
    Darwin) capi=libroadrunner_nitro_c_api.dylib ;;
    Linux) capi=libroadrunner_nitro_c_api.so ;;
    *) echo "Runtime preparation currently supports macOS and Linux." >&2; exit 1 ;;
esac

cp -a "${python%/bin/*}" "$staging/python"
uv pip install --python "$python" --target "$staging/site-packages" --link-mode copy \
    'numpy==2.3.5' 'matplotlib==3.10.7' "$wheel_dir"/*.whl
cp "$CARGO_TARGET_DIR/$output/$capi" "$staging/$capi"
cp "$source_dir/LICENSE" "$staging/ROADRUNNER-LICENSE.txt"
mkdir -p "$staging/"{include,licenses}
for component in antimony sbml-io; do
    cp "$source_dir/crates/$component/LICENSE-APACHE" "$staging/licenses/$component-APACHE.txt"
    cp "$source_dir/crates/$component/LICENSE-MIT" "$staging/licenses/$component-MIT.txt"
done
cp "$source_dir"/capi/include/*.h "$staging/include/"
rm -rf -- "$staging/site-packages/bin"
chmod -R u+w "$staging"
find "$staging" -type d -name __pycache__ -prune -exec rm -rf {} +

"$staging/python/bin/python3.12" -IB - "$staging" <<'PY'
import ctypes
from pathlib import Path
import site
import sys

runtime = Path(sys.argv[1])
site.addsitedir(str(runtime / "site-packages"))
import numpy
import roadrunner_nitro
ctypes.CDLL(str(next(runtime.glob("*roadrunner_nitro_c_api.*"))))
print(f"Bundled Python {sys.version.split()[0]}, Nitro {roadrunner_nitro.__version__}, NumPy {numpy.__version__}")
PY
"$staging/python/bin/python3.12" -IB "$source_dir/capi/tests/check_exports.py" "$staging/$capi"
if [[ -e "$runtime" ]]; then
    previous=$(mktemp -d "$build/nitro-previous.XXXXXXXX")
    rmdir "$previous"
    mv -- "$runtime" "$previous"
    if ! mv -- "$staging" "$runtime"; then
        mv -- "$previous" "$runtime"
        exit 1
    fi
    rm -rf -- "$previous"
else
    mv -- "$staging" "$runtime"
fi
echo "Prepared runtime at $runtime"
