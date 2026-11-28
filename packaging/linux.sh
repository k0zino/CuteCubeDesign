#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
binary="${1:-target/release/cutecube-design}"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)
arch=$(dpkg --print-architecture)
out=dist/linux
tree=$(mktemp -d)
trap 'rm -rf "$tree"' EXIT
mkdir -p "$out" "$tree/DEBIAN" "$tree/usr/bin" "$tree/usr/share/applications" "$tree/usr/share/doc/cutecube-design"
install -m755 "$binary" "$out/cutecube-design"
install -m644 THIRD-PARTY.md "$out/"
install -m755 "$binary" "$tree/usr/bin/cutecube-design"
install -m644 packaging/art.cutecube.Design.desktop "$tree/usr/share/applications/"
install -m644 THIRD-PARTY.md "$tree/usr/share/doc/cutecube-design/"
mkdir -p "$tree/debian"
printf 'Source: cutecube-design\n\nPackage: cutecube-design\nArchitecture: any\n' > "$tree/debian/control"
dependencies=$(cd "$tree" && dpkg-shlibdeps -O -e usr/bin/cutecube-design | sed -n 's/^shlibs:Depends=//p')
rm -r "$tree/debian"
cat > "$tree/DEBIAN/control" <<CONTROL
Package: cutecube-design
Version: $version
Architecture: $arch
Maintainer: CuteCube
Section: graphics
Priority: optional
Depends: $dependencies
Recommends: ffmpeg
Description: CuteCubeDesign Minecraft resource pack and skin editor
 Native GTK 4 and libadwaita editor for Minecraft Java resource packs and skins.
CONTROL
dpkg-deb --root-owner-group --build "$tree" "dist/CuteCubeDesign-linux-$arch.deb"
tar -C "$out" -czf "dist/CuteCubeDesign-linux-$arch-runtime.tar.gz" .
