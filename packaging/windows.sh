#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
binary="${1:-target/release/cutecube-design.exe}"
out=dist/windows
mkdir -p "$out/share/icons" "$out/share/glib-2.0"
cp "$binary" "$out/CuteCubeDesign.exe"
cp -r /ucrt64/share/icons/{Adwaita,hicolor} "$out/share/icons/"
cp -r /ucrt64/share/glib-2.0/schemas "$out/share/glib-2.0/"
/ucrt64/bin/glib-compile-schemas "$out/share/glib-2.0/schemas"

# Follow PE imports recursively. Windows system DLLs come from the OS.
queue=("$out/CuteCubeDesign.exe")
: > "$out/runtime-packages.txt"
for ((index=0; index<${#queue[@]}; index++)); do
    while IFS= read -r dll; do
        dll=${dll%$'\r'}
        if [[ -f "/ucrt64/bin/$dll" && ! -f "$out/$dll" ]]; then
            cp "/ucrt64/bin/$dll" "$out/"
            queue+=("$out/$dll")
            pacman -Qo "/ucrt64/bin/$dll" >> "$out/runtime-packages.txt"
        fi
    done < <(objdump -p "${queue[index]}" | awk '/DLL Name:/ {print $3}')
done
mkdir -p "$out/licenses"
for package in $(awk '/ is owned by / {print $(NF-1)}' "$out/runtime-packages.txt" | sort -u); do
    name=${package#mingw-w64-ucrt-x86_64-}
    if [[ -d "/ucrt64/share/licenses/$name" ]]; then
        cp -r "/ucrt64/share/licenses/$name" "$out/licenses/"
    elif [[ -d "/ucrt64/share/licenses/$package" ]]; then
        cp -r "/ucrt64/share/licenses/$package" "$out/licenses/"
    fi
done
for name in adwaita-icon-theme hicolor-icon-theme; do
    if [[ -d "/ucrt64/share/licenses/$name" ]]; then
        cp -r "/ucrt64/share/licenses/$name" "$out/licenses/"
    fi
done
cp README.md THIRD-PARTY.md "$out/"
