#!/bin/bash
# Builds ToneStrand.app for Apple silicon (arm64 only) and dist/ToneStrand-<version>-macos-arm64.zip on a Mac. On an Intel Mac
# (a CI runner) it cross-compiles; the program is then not started, as that machine cannot run it.
# Usage: packaging/macos/build-macos.sh [version]   (the version defaults to Cargo.toml's)
# The app is signed "ad hoc" (no Apple Developer account): macOS runs it after the person allows it once, see
# packaging/macos/README-mac.txt. Real signing and notarising would replace the codesign line below.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION=${1:-$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)}
PK=packaging/macos
OUT=dist
rm -rf "$OUT"; mkdir -p "$OUT"

rustup target add aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=11.0
cargo build --release --target aarch64-apple-darwin

APP="$OUT/ToneStrand.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/aarch64-apple-darwin/release/tonestrand "$APP/Contents/MacOS/tonestrand"
sed "s/@VERSION@/${VERSION%%-*}/" "$PK/Info.plist" > "$APP/Contents/Info.plist"

# The icon: the 256 px logo at the sizes iconutil wants.
ICONS="$OUT/ToneStrand.iconset"; mkdir "$ICONS"
for s in 16 32 64 128 256 512; do sips -z $s $s assets/logos/icon-256.png --out "$ICONS/tmp_$s.png" >/dev/null; done
cp "$ICONS/tmp_16.png" "$ICONS/icon_16x16.png";      cp "$ICONS/tmp_32.png" "$ICONS/icon_16x16@2x.png"
cp "$ICONS/tmp_32.png" "$ICONS/icon_32x32.png";      cp "$ICONS/tmp_64.png" "$ICONS/icon_32x32@2x.png"
cp "$ICONS/tmp_128.png" "$ICONS/icon_128x128.png";   cp "$ICONS/tmp_256.png" "$ICONS/icon_128x128@2x.png"
cp "$ICONS/tmp_256.png" "$ICONS/icon_256x256.png";   cp "$ICONS/tmp_512.png" "$ICONS/icon_256x256@2x.png"
rm "$ICONS"/tmp_*.png
iconutil -c icns "$ICONS" -o "$APP/Contents/Resources/ToneStrand.icns"
rm -rf "$ICONS"

# Ad-hoc signature ("-"): no account, no cost. It keeps Apple-silicon Macs from refusing the program as damaged,
# but it is not a developer signature, so the first start still needs the person's OK (README-mac.txt).
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"
lipo -info "$APP/Contents/MacOS/tonestrand"

# Checks that the bundle is complete and, on an Apple-silicon machine, that the program starts.
plutil -lint "$APP/Contents/Info.plist"
for f in Contents/Info.plist Contents/MacOS/tonestrand Contents/Resources/ToneStrand.icns; do [ -s "$APP/$f" ] || { echo "Missing in the app: $f" >&2; exit 1; }; done
lipo "$APP/Contents/MacOS/tonestrand" -verify_arch arm64
if [ "$(uname -m)" != "arm64" ]; then
  echo "NOTE: cross-compiled on $(uname -m); the program was not started here"
else
"$APP/Contents/MacOS/tonestrand" --help | head -3
# Draws the window to a picture and quits (no pedal needed). A runner without a screen may refuse: only reported.
if TONESTRAND_NO_UPDATE_CHECK=1 perl -e 'alarm 90; exec @ARGV' "$APP/Contents/MacOS/tonestrand" --screenshot "${RUNNER_TEMP:-/tmp}/mac-smoke.png"; then
  ls -l "${RUNNER_TEMP:-/tmp}/mac-smoke.png"
else
  echo "NOTE: the window could not be drawn on this machine (no screen?); not a failure"
fi
fi

# The zip is made with ditto so the app keeps its permissions and signature.
Z="ToneStrand-$VERSION-macos-arm64"
mkdir "$OUT/$Z"
cp -R "$APP" "$OUT/$Z/"
cp README.md LICENSE "$PK/README-mac.txt" "$OUT/$Z/"
(cd "$OUT" && ditto -c -k --keepParent "$Z" "$Z.zip" && rm -rf "$Z" ToneStrand.app)
(cd "$OUT" && shasum -a 256 "$Z.zip" > "$Z.zip.sha256")

# Unpack the zip as a person would and check the app again: Apple silicon refuses to start arm64 code without a valid signature.
CHECK=$(mktemp -d)
ditto -x -k "$OUT/$Z.zip" "$CHECK"
codesign --verify --deep --strict --verbose=2 "$CHECK/$Z/ToneStrand.app"
codesign -dvv "$CHECK/$Z/ToneStrand.app" 2>&1 | grep -E "Identifier|Signature|Format|flags"
codesign -dvv "$CHECK/$Z/ToneStrand.app" 2>&1 | grep -q "Signature=adhoc" || { echo "The app is not ad-hoc signed" >&2; exit 1; }
lipo "$CHECK/$Z/ToneStrand.app/Contents/MacOS/tonestrand" -verify_arch arm64
rm -rf "$CHECK"
echo "The unpacked zip passed codesign --verify --deep --strict (ad-hoc signature)"
ls -l "$OUT"
