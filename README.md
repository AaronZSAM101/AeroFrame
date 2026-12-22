# AeroFrame

AeroFrame 是一个轻量的照片浏览和管理工具，并且对于航空摄影师提供了一些客制化的服务。

本项目前后端分离：`backend/` 是 Rust + actix-web 服务，`frontend/` 是 TypeScript + React + antd 单页应用。构建镜像时前端会打包成静态文件并和后端一起放进一个容器，适合在本机、NAS、家庭服务器上浏览大量照片。桌面端复用同一套服务与前端，提供原生窗口和菜单栏托盘。服务器镜像、单文件应用和桌面应用由同一仓库里的独立 workflow 分别构建；服务器镜像不包含桌面外壳依赖。

详细的部署、配置和开发文档在 [GitHub Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)。

## 目录

- [它能做什么](#它能做什么)
- [先选一种部署方式](#先选一种部署方式)
- [单文件应用](#单文件应用)
- [桌面应用](#桌面应用)
- [本地直接运行](#本地直接运行)
- [Podman / Docker 快速运行](#podman--docker-快速运行)
- [更多文档](#更多文档)


## 它能做什么

目前已有功能可以分成几个大模块：

### 照片浏览和检索

- 支持 JPG / PNG / WebP / TIFF，以及相机 RAW（CR2 / CR3 / NEF / ARW / DNG 等）——RAW 取的是文件内嵌的预览图，不做全尺寸解码，所以能看能比，不适合当输出图。
- 自动生成缩略图和预览图，打开大量照片时更快。
- 支持按拍摄时间、文件夹、文件名、文件大小等方式查看和排序。
- 支持按年、月、日的时间尺度分组，适合浏览长期积累的照片。
- 支持按文件夹分组，适合已经在硬盘或 NAS 上整理好目录的照片库。
- 支持搜索照片文件名、路径和机号（`B-5487` 和 `B5487` 算同一个）。
- 机号从文件名读；文件名里没有时可以按一次机身文字识别（容器里装了 tesseract 才可用），结果写进这张照片的元数据缓存。

### 大图查看和辅助分析

- 打开照片大图查看器，支持键盘左右切换。
- 显示 EXIF 信息，例如拍摄时间、相机、镜头、焦距、ISO、快门、光圈、GPS 等；GPS 照片可显示在线卫星图、OSM 地图，并支持保存多个自定义图源和 key。
- 支持直方图、RGB 辅助查看、构图网格等查看工具。
- 支持 SHA256 和感知哈希对比，可以手动选择两张照片对比，也可以扫描当前挂载目录查找相似照片。

### 照片管理

- 支持多选照片。
- 支持暂存并批量执行文件操作：删除、移动、复制、重命名、恢复。
- 支持回收站式删除，降低误删风险。
- 支持手动编辑部分 EXIF 覆盖信息。
- 支持拍摄点档案：老照片没写 GPS，坐标按文件夹记一次，再单独补给某张照片的 EXIF 覆盖层，原图一个字节都不改。
- 支持彩绘提醒：读外部机场排班数据源，按机号命中「我的关注」和拍摄目标，点机号直接跳到相册搜索。不配数据源时只用本地关注表，详见 [环境变量说明](https://github.com/AaronZSAM101/AeroFrame/wiki/Environment-Variables)。
- 支持只读模式，只浏览不允许改文件。

### 部署和访问

- 支持本地运行，也支持 Podman / Docker / 群晖 NAS 部署。
- 支持 macOS 桌面应用，窗口关闭后托盘常驻。
- 桌面应用启动时从 GitHub Releases 检查新版本，也可以在托盘菜单手动检查。
- 支持 HTTP，本地使用不需要证书。
- 支持配置证书后直接启用 HTTPS。
- 推荐在群晖或公网环境中使用反向代理和 HTTPS 证书。

目前还没有内置账号系统。放到公网前，请务必使用群晖反向代理、oauth2-proxy、Authentik、Caddy、Nginx 等方式加认证；详细配置见 [HTTPS 和公网访问](https://github.com/AaronZSAM101/AeroFrame/wiki/HTTPS-and-Public-Access)。



## 先选一种部署方式

如果你只是自己电脑上用：

- macOS 推荐桌面版：原生窗口，关闭窗口后留在菜单栏，不需要浏览器。
- 其他情况推荐本地直接运行或 Podman / Docker，不需要证书，浏览器打开 `http://localhost:3000`。

如果你在群晖 NAS 上用：

- 推荐：Container Manager 创建容器，DSM 反向代理负责 HTTPS 证书。
- 可以直接使用 GitHub Packages 中已经构建好的镜像，不需要在 NAS 上自己编译。
- photo-viewer 容器内部继续跑 HTTP，这样证书续期最省心。
- 群晖用户请选择 `amd64` / `linux/amd64` 镜像。

如果你熟悉 YAML：

- Podman 可以用 `photo-viewer-pod.yaml` 创建 Pod。
- 也可以直接用镜像创建容器并挂载照片目录。
- Podman Desktop、Docker Desktop、群晖 Container Manager 都有图形界面，可以不用手敲完整命令。

详细的部署、群晖和 HTTPS 步骤见 [AeroFrame Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)。



## 单文件应用

在 Releases 中选择对应平台的压缩包。macOS 解压后将 `AeroFrame.app` 拖入「应用程序」并双击打开；Windows 运行 `AeroFrame.exe`；Linux 运行 `AeroFrame`。macOS 和 Windows 均使用网页端的 AeroFrame 图标。

| 文件 | 平台 |
| --- | --- |
| `AeroFrame-macos-arm64.zip` | macOS 11 及以上，Apple Silicon |
| `AeroFrame-macos-x64.zip` | macOS 11 及以上，Intel |
| `AeroFrame-windows-x64.zip` | Windows 10/11，x64 |
| `AeroFrame-linux-x64.zip` | Linux x64，glibc 2.35 及以上 |
| `AeroFrame-linux-arm64.zip` | Linux ARM64，glibc 2.35 及以上 |

M 系列芯片的 Mac 请使用 `macos-arm64`，其中启动器和内置服务均为原生 ARM64，无需 Rosetta。`macos-x64` 用于 Intel Mac。打包流程检查启动器和服务的架构，防止混装。可选工具也应选择适配当前芯片的版本。[Apple 的 Rosetta 说明](https://support.apple.com/zh-cn/102527)指出，macOS 28 起仅保留针对部分旧游戏的 Rosetta 功能。

首次启动会出现系统文件夹选择器，选择照片目录后自动打开浏览器。页面中的「目录」可以重新选择文件夹，也支持手动输入路径。选择取消时会打开空图库和目录设置，方便稍后继续。Linux 的系统选择器使用桌面环境的 XDG Desktop Portal；无可用选择器时可手动输入路径。

程序内嵌完整网页资源，基础 JPG/PNG/WebP/TIFF 浏览无需安装 Node、Rust、容器或独立服务器。RAW 内嵌预览及部分镜头元数据依赖可选的 ExifTool；OCR 依赖可选的 Tesseract，写回原图 EXIF 依赖 ExifTool。相关工具应在系统 PATH 中，安装后重启应用以重新探测。

单文件应用与服务器版共用前端及 EXIF 读取逻辑。首次读取图库时先显示照片，后台提取的 EXIF 会自动更新到列表和大图信息面板。基础 EXIF 读取使用内置解析器。

本地应用仅监听 `127.0.0.1`，默认自动分配空闲端口。目录选择与写操作使用本次进程的令牌保护。macOS 通过菜单或 Dock 中的「退出 AeroFrame」关闭本地服务，日志位于 `~/Library/Logs/AeroFrame/app.log`。命令行启动时可按 Ctrl+C 退出。关闭浏览器页面会保留后台服务。

目录记录和状态缓存默认存放在：

- macOS：`~/Library/Application Support/AeroFrame/`
- Windows：`%LOCALAPPDATA%\AeroFrame\`
- Linux：`${XDG_CONFIG_HOME:-~/.config}/AeroFrame/`

`AEROFRAME_DATA_DIR` 可以指定设置目录。`PHOTOS_DIR` 可显式指定启动图库，`PORT` 可指定端口，`--no-browser` 可关闭启动时的自动选目录和打开浏览器，适合脚本验证。单文件应用在每个平台原生构建；macOS 和 Windows 的产物当前未做发布者证书签名，可能出现系统安全提示。

从源码构建当前平台版本（单文件构建使用 Rust 1.97.1，服务端容器继续使用原有工具链）。macOS 打包需要 Xcode Command Line Tools；Windows 构建需要 MSVC 和 Windows SDK 的 `rc.exe`。Linux 构建机需安装 `pkg-config` 和 `libwayland-dev`，运行机需有桌面环境的 Wayland 客户端库及目录选择器服务：

```bash
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --release --locked --manifest-path backend/Cargo.toml --features standalone
```

发布流程在 `.github/workflows/standalone.yml`：PR 验证、手动构建提供 Actions artifacts，推送 `v*` 标签时将五个平台的压缩包及 SHA256 校验和附到 GitHub Release。macOS 包含一个 `.app` 应用，内置启动器、服务和图标；Windows 和 Linux 各包含一个可执行文件。图标由 `ops/generate-app-icons.py` 在 macOS 上从品牌 SVG 生成。下载后可以用校验和文件核对完整性。

## 桌面应用

桌面版用系统 WebView 打开与单文件版相同的网页，本地服务仍由 `backend/` 提供，不经过浏览器。当前提供 macOS 版本，Windows 和 Linux 的桌面外壳后续补齐。

在 Releases 中下载对应芯片的 DMG（推荐）或压缩包：

| 文件 | 平台 |
| --- | --- |
| `AeroFrame-Desktop-macos-arm64.dmg` | macOS 11 及以上，Apple Silicon |
| `AeroFrame-Desktop-macos-arm64.zip` | macOS 11 及以上，Apple Silicon |
| `AeroFrame-Desktop-macos-x64.dmg` | macOS 11 及以上，Intel |
| `AeroFrame-Desktop-macos-x64.zip` | macOS 11 及以上，Intel |

打开 DMG 后将 `AeroFrame Desktop.app` 拖入「应用程序」；使用 zip 时先解压，再做同样的拖入操作。首次启动如果没有保存过照片目录，会打开空图库和目录设置，可点「浏览文件夹…」或手动输入路径。关闭窗口后应用留在菜单栏；点击菜单栏图标选择「显示主窗口」「检查更新」或「退出 AeroFrame」，也可以按 Cmd+Q 退出。关闭窗口不会停止本地服务。

桌面版优先监听 `127.0.0.1:47821` 到 `47840` 之间的空闲端口，使主题、GPS 图源、浏览偏好等 `localStorage` 数据在多次启动之间保留；这些偏好与浏览器打开单文件版时按端口分开存放。照片目录、EXIF 缓存、ExifTool / Tesseract 的用法和数据目录与单文件版相同；日志位于 `~/Library/Logs/AeroFrame/app.log`。桌面应用使用 ad-hoc 签名，不依赖 Apple Developer 账号或公证。

从源码构建（Apple Silicon；Intel 将 `aarch64-apple-darwin` / `macos-arm64` 换成 `x86_64-apple-darwin` / `macos-x64`）：

```bash
npm --prefix frontend ci
python3 ops/prepare-desktop-sidecar.py --target aarch64-apple-darwin
npm --prefix desktop ci
MACOSX_DEPLOYMENT_TARGET=11.0 npm --prefix desktop run build -- --target aarch64-apple-darwin
python3 ops/package-desktop.py --target aarch64-apple-darwin --label macos-arm64
```

`prepare-desktop-sidecar.py` 会先构建前端，再构建带 `standalone` 特性的本地服务并放到 Tauri 期望的位置；前端已经构建过时可以加 `--skip-frontend`。构建需要 Node 22、Rust 1.97.1 与 Xcode Command Line Tools。产物位于 `desktop/src-tauri/target/<target>/release/bundle/macos/AeroFrame Desktop.app`，`package-desktop.py` 会生成带 SHA256 校验和的 `dist/AeroFrame-Desktop-<label>.zip` 和 `.dmg`。`.github/workflows/desktop.yml` 在 macOS 的两种架构上执行这套构建和 `verify/desktop-smoke.py`；打 `v*` 标签时把安装包附到 GitHub Release。

### 打包与分发

macOS 应用包使用 `codesign --force --deep --sign -` 做 ad-hoc 签名，校验通过后生成 zip 和包含 Applications 快捷方式的 DMG，不依赖 Apple Developer 账号、证书或公证。首次从网络下载后打开时，macOS 可能要求在「系统设置 → 隐私与安全性」中放行。

推送语义化版本标签（例如 `v0.2.0`）时，标签版本会写入应用包版本，构建产物会附到 GitHub Release。PR 和手动构建继续产出 ad-hoc 测试包，供本地验证。

### 自动更新

桌面应用启动时会在后台检查 GitHub Releases，托盘菜单里也有「检查更新」。发现比当前版本新、且带有当前架构 `AeroFrame-Desktop-macos-*.zip` 的发布时，会询问是否更新；确认后下载压缩包、校验 SHA256、解压并替换整个 `AeroFrame Desktop.app`，然后自动重启。选择「本次跳过」只跳过本次启动。更新的是整个桌面应用，内置服务和前端会一起升级，照片与设置数据保留在原位置。

当前更新源是公开仓库 `AaronZSAM101/AeroFrame`，不需要 GitHub token。启动时的自动检查只对版本号不是 `0.0.0` 的构建生效；本地默认构建 `0.0.0` 时可以用托盘菜单手动检查。自动更新依赖 Release 中提供对应 zip 和 `.sha256` 文件；如果仓库以后改为私有，需要在应用里另行增加 GitHub token 支持。

自动更新继续下载 zip 资产；DMG 用于首次安装。

自动更新只作用于 macOS 桌面应用，单文件应用和服务器版仍按各自的发布方式升级。

## 本地直接运行

适合已经拿到二进制文件，或者自己会 `cargo build` 的用户。

默认服务端构建从磁盘读取前端资源，需要指向已经构建好的 `frontend/dist`；上述 `standalone` 构建将网页嵌入程序：

```bash
PHOTOS_DIR=/你的照片目录 PORT=3000 FRONTEND_DIR=./frontend/dist ./photo-viewer
```

然后打开：

```text
http://localhost:3000
```

本地运行默认是 HTTP，不需要证书。

## Podman / Docker 快速运行

最常用的只读运行方式（把 `podman` 换成 `docker` 也一样）：

```bash
podman run -d \
  --name photo-viewer \
  --restart unless-stopped \
  -p 3000:80 \
  -v /你的照片目录:/photos:ro \
  -e PHOTOS_DIR=/photos \
  -e READ_ONLY=true \
  ghcr.io/aaronzsam101/aeroframe:latest
```

打开 `http://localhost:3000`。需要管理照片时去掉 `:ro` 并设置 `READ_ONLY=false`。更多部署方式（Pod / Kubernetes、Podman machine 自启、群晖 NAS 和 HTTPS）见 [AeroFrame Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)。



## 更多文档

更详细的文档在 [AeroFrame Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)：

- [Podman / Docker 运行](https://github.com/AaronZSAM101/AeroFrame/wiki/Podman-and-Docker)
- [群晖 NAS 部署](https://github.com/AaronZSAM101/AeroFrame/wiki/Synology-NAS)
- [环境变量说明](https://github.com/AaronZSAM101/AeroFrame/wiki/Environment-Variables)
- [HTTPS 和公网访问](https://github.com/AaronZSAM101/AeroFrame/wiki/HTTPS-and-Public-Access)
- [常见问题](https://github.com/AaronZSAM101/AeroFrame/wiki/FAQ)
- [开发者附录](https://github.com/AaronZSAM101/AeroFrame/wiki/Development)
