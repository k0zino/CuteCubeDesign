#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
binary="${1:-target/release/cutecube-design}"
bundle=dist/macos/CuteCubeDesign.app
contents="$bundle/Contents"
mkdir -p "$contents/"{MacOS,Frameworks,Resources/share/icons,Resources/share/glib-2.0/schemas,Resources/licenses}
cp "$binary" "$contents/MacOS/cutecube-design"
cp packaging/Info.plist "$contents/"
cp packaging/macos-launcher "$contents/MacOS/CuteCubeDesign"
dylibbundler -od -b -x "$contents/MacOS/cutecube-design" -d "$contents/Frameworks" -p '@executable_path/../Frameworks/'
for binary in "$contents/MacOS/cutecube-design" "$contents/Frameworks/"*.dylib; do
    leftovers=$(otool -L "$binary" | awk 'NR>1 && $1 ~ /^\/opt\/(homebrew|local)|^\/usr\/local|^@rpath/ {print $1}')
    if [[ -n "$leftovers" ]]; then
        printf 'External runtime dependency in %s\n%s\n' "$binary" "$leftovers" >&2
        exit 1
    fi
done
if [[ "${CUTECUBE_MACPORTS:-}" == 1 ]]; then
    for theme in Adwaita hicolor; do
        cp -RL "/opt/local/share/icons/$theme" "$contents/Resources/share/icons/"
    done
    find /opt/local/share/glib-2.0/schemas -maxdepth 1 -name '*.xml' -exec cp {} "$contents/Resources/share/glib-2.0/schemas/" \;
    port installed > "$contents/Resources/runtime-packages.txt"
    for dependency in libadwaita gtk4 adwaita-icon-theme hicolor-icon-theme; do
        doc="/opt/local/share/doc/$dependency"
        if [[ -d "$doc" ]]; then
            mkdir -p "$contents/Resources/licenses/$dependency"
            find "$doc" -maxdepth 1 \( -iname 'copying*' -o -iname 'license*' \) -type f -exec cp {} "$contents/Resources/licenses/$dependency/" \;
        fi
    done
else
    for theme in adwaita-icon-theme hicolor-icon-theme; do
        cp -RL "$(brew --prefix "$theme")/share/icons/." "$contents/Resources/share/icons/"
    done
    for formula in $(brew deps --union --installed libadwaita gtk4 adwaita-icon-theme hicolor-icon-theme | sort -u) libadwaita gtk4; do
        prefix=$(brew --prefix "$formula")
        directory="$prefix/share/glib-2.0/schemas"
        if [[ -d "$directory" ]]; then
            find -L "$directory" -maxdepth 1 -name '*.xml' -exec cp {} "$contents/Resources/share/glib-2.0/schemas/" \;
        fi
        mkdir -p "$contents/Resources/licenses/$formula"
        find -L "$prefix" -maxdepth 1 \( -iname 'copying*' -o -iname 'license*' \) -type f -exec cp {} "$contents/Resources/licenses/$formula/" \;
    done
    brew list --versions > "$contents/Resources/runtime-packages.txt"
fi
glib-compile-schemas "$contents/Resources/share/glib-2.0/schemas"
cp THIRD-PARTY.md "$contents/Resources/"
codesign --force --sign - --timestamp=none --deep "$bundle"
codesign --verify --deep --strict "$bundle"
