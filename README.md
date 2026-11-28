# CuteCubeDesign

用 Rust、GTK 4 和 libadwaita 编写的 Minecraft Java 材质包与皮肤编辑器。可独立运行，也可从 CuteCube 桌面版打开同一个原生编辑器。

- **皮肤**：打开现代或旧版 PNG、按玩家名获取公开皮肤、标准与纤细手臂、透明外层、3D 和展开图绘制、整面选区、撤销重做、导出 64 × 64 PNG 或 3D 预览。
- **材质包**：新建或打开 ZIP、按版本浏览原版贴图、绘制和替换 PNG、材质与模型预览、修改动画元数据、替换声音、选择文件合并、撤销重做。支持 Java 1.21.11、26.2 和 26.3。原版材质可以从 Mojang 下载，也可打开本地 Minecraft 客户端 JAR。由 CuteCube 启动时，编辑器直接载入主应用内的同版本素材与中文名称。
- 草稿保存在系统应用数据目录。通过 PNG 和 ZIP 在安装之间交换项目。由 CuteCube 启动时，皮肤可直接送入动画素材库。

## 下载

在 [GitHub Releases](https://github.com/k0zino/CuteCubeDesign/releases) 下载预览版。开发快照可在 [Native packages](https://github.com/k0zino/CuteCubeDesign/actions/workflows/build.yml) 的成功构建中，下载当前平台的产物。GitHub Actions 的下载外层可能再包一层 ZIP。

| 平台 | 启动方式 |
| --- | --- |
| Windows x64 | 完整解压便携包，双击 `CuteCubeDesign.exe` |
| macOS Apple Silicon | 解压并打开 `CuteCubeDesign.app`，预览构建采用临时签名 |
| Ubuntu 24.04 或兼容版 amd64 | `sudo apt install ./CuteCubeDesign-linux-amd64.deb`，然后从应用菜单启动 |

MP3、WAV 等转为 Minecraft 所需 Ogg Vorbis 时，独立版调用系统 PATH 中的 FFmpeg。可用 `CUTECUBE_DESIGN_FFMPEG` 指向 FFmpeg 可执行文件。直接导入 Ogg Vorbis 无需 FFmpeg。

## 开发

GTK 4 + libadwaita 1.2 或更新版本、Rust 1.88 或更新版本。先安装对应平台环境，再运行 `cargo run --locked`。

- Debian 或 Ubuntu：`sudo apt install libgtk-4-dev libadwaita-1-dev`。
- Windows：在 MSYS2 UCRT64 安装 `mingw-w64-ucrt-x86_64-rust`、`mingw-w64-ucrt-x86_64-gcc`、`mingw-w64-ucrt-x86_64-pkgconf`、`mingw-w64-ucrt-x86_64-gtk4` 和 `mingw-w64-ucrt-x86_64-libadwaita`。
- macOS：`brew install libadwaita pkgconf`。

`cargo test --locked --no-default-features` 只编译纯 Rust 核心。`cargo run --locked -- --smoke` 用隔离数据目录检查原生界面启动、换页、皮肤草稿和材质包往返。

`pack` 启动参数直达材质包。CuteCube 打包使用同一构建产物，并通过本机服务接收编辑后的皮肤。核心和界面的修改提交到本仓库，CuteCube 更新所引用的构建即可同步。

Copyright © 2026 CuteCube. 第三方组件见 [THIRD-PARTY.md](THIRD-PARTY.md)。
