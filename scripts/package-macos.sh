#!/usr/bin/env bash
# Build a standalone macOS application and ZIP that include Python and Nitro's C API.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
build="${CARGO_TARGET_DIR:-$root/target}"
mkdir -p "$build"
build=$(cd -- "$build" && pwd)
export CARGO_TARGET_DIR="$build"

if [[ "$(uname -s)" != Darwin ]]; then
    echo "The macOS bundle must be built on macOS." >&2
    exit 1
fi
case "${1:-}" in
    "") profile=release; output=release; runtime_profile=release ;;
    --debug) profile=dev; output=debug; runtime_profile='(dev|release)' ;;
    *) echo "Usage: $0 [--debug]" >&2; exit 1 ;;
esac

runtime="$build/nitro-runtime"
revision=$(sed -nE '/^roadrunner_nitro[[:space:]]*=/s/.*rev[[:space:]]*=[[:space:]]*"([0-9a-f]{40})".*/\1/p' "$root/Cargo.toml")
if [[ ! -x "$runtime/python/bin/python3.12" ||
      ! -f "$runtime/site-packages/roadrunner_nitro/core.abi3.so" ||
      ! -f "$runtime/libroadrunner_nitro_c_api.dylib" ||
      ! -f "$runtime/build-info.txt" ]] ||
   ! grep -Eq "^$revision $runtime_profile$" "$runtime/build-info.txt"; then
    NITRO_RUNTIME_PROFILE="$profile" "$root/scripts/prepare-runtime.sh"
fi
cd "$root"
cargo build --locked --profile "$profile" --bin nitro-workbench
version=$(awk -F'"' '/^version[[:space:]]*=/ {print $2; exit}' Cargo.toml)
architecture=$(uname -m)

mkdir -p "$root/dist"
staging=$(mktemp -d "$root/dist/nitro-package.XXXXXXXX")
trap 'rm -rf -- "$staging"' EXIT
bundle="Nitro Workbench.app"
app="$staging/$bundle"
contents="$app/Contents"
mkdir -p "$contents/"{MacOS,Resources}
install -m 755 "$build/$output/nitro-workbench" "$contents/MacOS/nitro-workbench"
ditto "$runtime" "$contents/Resources/nitro-runtime"
ditto "$root/licenses" "$contents/Resources/licenses"

cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key><string>Nitro Workbench</string>
  <key>CFBundleExecutable</key><string>nitro-workbench</string>
  <key>CFBundleIdentifier</key><string>org.nitro.workbench</string>
  <key>CFBundleName</key><string>Nitro Workbench</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.education</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
PYTHONPATH="$runtime/site-packages" "$runtime/python/bin/python3.12" -Bs \
    "$root/scripts/macos-icon.py" "$staging/Nitro.iconset"
iconutil -c icns "$staging/Nitro.iconset" -o "$contents/Resources/Nitro.icns"
/usr/libexec/PlistBuddy -c 'Add :CFBundleIconFile string Nitro.icns' "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
# Ad hoc signing is suitable for a locally built, non-hardened JIT application.
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"

archive="Nitro-Workbench-macOS-$architecture.zip"
ditto -c -k --sequesterRsrc --keepParent "$app" "$staging/$archive"
if [[ -e "$root/dist/$bundle" ]]; then
    mv -- "$root/dist/$bundle" "$staging/previous.app"
fi
if ! mv -- "$app" "$root/dist/$bundle"; then
    if [[ -e "$staging/previous.app" ]]; then
        mv -- "$staging/previous.app" "$root/dist/$bundle"
    fi
    exit 1
fi
mv -f -- "$staging/$archive" "$root/dist/$archive"
printf 'App: %s\nArchive: %s\n' "$root/dist/$bundle" "$root/dist/$archive"
