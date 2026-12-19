#!/bin/sh
# Packs target/release/tonestrand (build it first: cargo build --release) into
#   dist/ToneStrand-<version>-linux-x86_64.tar.gz   portable: unpack and run, plus install-udev.sh
#   dist/tonestrand_<version>_amd64.deb             installs the program, a menu entry and the udev rule
# Usage: packaging/linux/build-linux.sh [version]   (the version defaults to Cargo.toml's)
set -eu
cd "$(dirname "$0")/../.."
VERSION=${1:-$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)}
BIN=target/release/tonestrand
[ -x "$BIN" ] || { echo "Build first: cargo build --release" >&2; exit 1; }
PK=packaging/linux
OUT=dist
rm -rf "$OUT"
mkdir -p "$OUT"

# Tarball
T="ToneStrand-$VERSION-linux-x86_64"
mkdir -p "$OUT/$T"
install -m 0755 "$BIN" "$OUT/$T/tonestrand"
install -m 0644 README.md LICENSE "$PK/70-tonestrand.rules" "$PK/tonestrand.desktop" "$OUT/$T/"
install -m 0755 "$PK/install-udev.sh" "$OUT/$T/"
install -m 0644 assets/logos/icon-256.png "$OUT/$T/tonestrand.png"
tar -C "$OUT" -czf "$OUT/$T.tar.gz" "$T"
rm -rf "$OUT/${T:?}"

# .deb (a Debian version may not contain "-": beta.27 becomes ~beta.27, which sorts before the final release)
DEBV=$(echo "$VERSION" | sed 's/-/~/')
D="$OUT/deb"
install -D -m 0755 "$BIN" "$D/usr/bin/tonestrand"
install -D -m 0644 "$PK/70-tonestrand.rules" "$D/lib/udev/rules.d/70-tonestrand.rules"
install -D -m 0644 "$PK/tonestrand.desktop" "$D/usr/share/applications/tonestrand.desktop"
install -D -m 0644 assets/logos/icon-256.png "$D/usr/share/icons/hicolor/256x256/apps/tonestrand.png"
install -D -m 0644 LICENSE "$D/usr/share/doc/tonestrand/copyright"
install -D -m 0644 README.md "$D/usr/share/doc/tonestrand/README.md"
mkdir -p "$D/DEBIAN"
SIZE=$(du -sk "$D" | cut -f1)
cat > "$D/DEBIAN/control" <<EOF
Package: tonestrand
Version: $DEBV
Architecture: amd64
Maintainer: ToneStrand <https://github.com/radioactivetoy/ToneStrand>
Installed-Size: $SIZE
Depends: libc6 (>= 2.31)
Recommends: libgl1, libxkbcommon0, xdg-utils, xdg-desktop-portal
Section: sound
Priority: optional
Homepage: https://github.com/radioactivetoy/ToneStrand
Description: Preset editor for Helix-family pedals
 ToneStrand edits presets, snapshots and IRs on Line 6 Helix-family pedals,
 over USB or through a ToneStrand Box on Wi-Fi.
 This package also installs the udev rule that lets you open the pedal over
 USB without being root. The Wi-Fi Box does not need it.
EOF
cat > "$D/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = configure ] && command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules || true
    udevadm trigger --subsystem-match=usb --attr-match=idVendor=0e41 || true
fi
exit 0
EOF
cat > "$D/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules || true
fi
exit 0
EOF
chmod 0755 "$D/DEBIAN/postinst" "$D/DEBIAN/postrm"
dpkg-deb --root-owner-group --build "$D" "$OUT/tonestrand_${DEBV}_amd64.deb"
rm -rf "$D"
ls -la "$OUT"
