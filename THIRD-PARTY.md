# Third-party components

The Rust dependencies and exact versions are listed in `Cargo.lock`. Their
unmodified source distributions and license files are available from
[crates.io](https://crates.io/).

GTK 4 and libadwaita are dynamically linked under the LGPL. Windows and macOS
bundles include the runtime package inventory and available upstream notices.
The runtime libraries can be replaced independently of the editor.

- [GTK 4 releases and source](https://download.gnome.org/sources/gtk/)
- [libadwaita releases and source](https://download.gnome.org/sources/libadwaita/)
- [MSYS2 runtime package recipes, source and licenses](https://github.com/msys2/MINGW-packages)
- [MacPorts port recipes, sources and licenses](https://github.com/macports/macports-ports)
- [Homebrew formulae, source and licenses](https://github.com/Homebrew/homebrew-core)

FFmpeg is a separate optional program for audio conversion. The standalone
editor does not bundle FFmpeg. Minecraft client files are downloaded directly
from Mojang at the user's request or imported from a local JAR.
