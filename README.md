# AeroFrame

AeroFrame 是一个轻量的照片浏览和管理工具，并且对于航空摄影师提供了一些客制化的服务。

本项目前后端分离：`backend/` 是 Rust + actix-web 服务，`frontend/` 是 TypeScript + React + antd 单页应用。构建镜像时前端会打包成静态文件并和后端一起放进一个容器，适合在本机、NAS、家庭服务器上浏览大量照片。桌面端复用同一套服务与前端，提供原生窗口和菜单栏托盘。服务器镜像、单文件应用和桌面应用由同一仓库里的独立 workflow 分别构建；服务器镜像不包含桌面外壳依赖。

## 目录

- [它能做什么](#它能做什么)
- [先选一种部署方式](#先选一种部署方式)
- [单文件应用](#单文件应用)
- [桌面应用](#桌面应用)
- [本地直接运行](#本地直接运行)
- [Podman / Docker 运行](#podman--docker-运行)
- [群晖 NAS 部署](#群晖-nas-部署)
- [环境变量说明](#环境变量说明)
- [HTTPS 和公网访问](#https-和公网访问)
- [常见问题](#常见问题)
- [开发者附录](#开发者附录)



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
- 支持彩绘提醒：读外部机场排班数据源，按机号命中「我的关注」和拍摄目标，点机号直接跳到相册搜索。不配数据源时只用本地关注表，详见环境变量一节。
- 支持只读模式，只浏览不允许改文件。

### 部署和访问

- 支持本地运行，也支持 Podman / Docker / 群晖 NAS 部署。
- 支持 macOS 桌面应用，窗口关闭后托盘常驻。
- 桌面应用启动时从 GitHub Releases 检查新版本，也可以在托盘菜单手动检查。
- 支持 HTTP，本地使用不需要证书。
- 支持配置证书后直接启用 HTTPS。
- 推荐在群晖或公网环境中使用反向代理和 HTTPS 证书。

目前还没有内置账号系统。放到公网前，请务必使用群晖反向代理、oauth2-proxy、Authentik、Caddy、Nginx 等方式加认证。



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



## Podman / Docker 运行

下面命令里的 `podman` 可以换成 `docker`。

### 方式一：直接用镜像运行

项目已经在 GitHub Packages 中生成容器镜像：

```text
ghcr.io/aaronzsam101/aeroframe:latest
```

镜像页面：[AaronZSAM101/AeroFrame](https://github.com/AaronZSAM101/AeroFrame/pkgs/container/aeroframe)

镜像里默认监听容器内 `80` 端口，所以最简单的端口映射是 `3000:80`。

只浏览，不允许改照片：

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

允许在网页里删除、移动、复制、重命名：

```bash
podman run -d \
  --name photo-viewer \
  --restart unless-stopped \
  -p 3000:80 \
  -v /你的照片目录:/photos \
  -e PHOTOS_DIR=/photos \
  -e READ_ONLY=false \
  ghcr.io/aaronzsam101/aeroframe:latest
```

打开：

```text
http://localhost:3000
```

这里有两个“只读”概念，容易混：

- `READ_ONLY=true`：photo-viewer 自己的只读模式。前端会隐藏管理按钮，后端也会拒绝写操作。
- 挂载里的 `:ro`：容器层面的文件只读。即使 `READ_ONLY=false`，只要挂载是 `:ro`，容器也改不了照片。

想管理照片时，两边都要允许：

- `READ_ONLY=false`
- 挂载不要加 `:ro`

### 方式二：用 Pod / Kubernetes YAML

仓库里有一个示例文件：`photo-viewer-pod.yaml`。

使用前先改两处：

- `hostPath.path`：改成你的照片目录。
- `READ_ONLY`：只浏览用 `"true"`，需要管理照片用 `"false"`。

示例 YAML 默认使用 GitHub Packages 镜像：

```text
ghcr.io/aaronzsam101/aeroframe:latest
```

如果你 clone 代码后自己修改并重新构建镜像，需要把 `photo-viewer-pod.yaml` 里的 `image` 改成你自己构建出来的镜像名。例如：

```yaml
image: localhost/aeroframe:latest
```

或者：

```yaml
image: aeroframe:latest
```

启动：

```bash
podman play kube photo-viewer-pod.yaml
```

查看状态：

```bash
podman pod ps
podman ps --pod
```

看日志：

```bash
podman logs photo-viewer-pod-photo-viewer
```

停止并移除：

```bash
podman play kube --down photo-viewer-pod.yaml
```

Podman Desktop 也可以通过图形界面导入或创建 Pod。

### 让服务自己活过来

`photo-viewer-pod.yaml` 里已经写好了三层自愈，改动代码或换机器时不用重新理解一遍：

1. `restartPolicy: Always`：容器进程退出后由 Podman 重启（`podman play kube` 不给这个字段时默认也是 Always，写出来是为了显式）。
2. `livenessProbe`：Podman 会把它翻译成容器健康检查 —— `curl -f http://localhost:80/api/config`，连续失败 3 次就重启容器。所以运行镜像里必须有 `curl`，`Containerfile` 已经装了。用 `podman ps` 能看到 `(healthy)`。`readinessProbe` Podman 不实现，留着是给真正的 Kubernetes 用的。
3. VM 里的 `podman-restart.service`：**这个开关出厂是 disabled**。不打开它，机器重启、`podman machine` 重新起来之后，`restart: always` 不会帮你把容器拉回来。

macOS 上前两条不够用，因为 `podman machine` 本身不会随登录启动。仓库提供了 `ops/macos/`：

```bash
bash ops/macos/boot.sh          # 先手动跑一次，确认能起来
```

脚本是幂等的：machine 没跑就启动、顺手打开 `podman-restart.service`、等 Synology Drive 把图库挂上、已经有健康服务就什么都不做。

**当前部署选择不注册开机任务**：相册不需要 24 小时在线，机器重启后手动跑一次上面那条 `bash ops/macos/boot.sh` 就够了 —— 它把 `podman machine start`、VM 里的重启开关、等图库挂载、`play kube` 四步合成一步，不用记顺序。要真的开机自启，再往下注册 LaunchAgent：

```bash
sed -e "s|__REPO__|$(pwd)|g" -e "s|__HOME__|$HOME|g" \
  ops/macos/com.aaron.photo-viewer.launchagent.plist \
  > "$HOME/Library/LaunchAgents/com.aaron.photo-viewer.plist"
launchctl bootstrap "gui/$(id -u)" "$HOME/Library/LaunchAgents/com.aaron.photo-viewer.plist"
```

之后每次登录跑一次，另外每 15 分钟当一次看门狗；日志在 `~/Library/Logs/photo-viewer-boot.log`。不想要了就：

```bash
launchctl bootout "gui/$(id -u)/com.aaron.photo-viewer"
rm "$HOME/Library/LaunchAgents/com.aaron.photo-viewer.plist"
```

注意看门狗会把手动 `podman stop` 掉的服务在 15 分钟内拉回来，要长期停用就先 `bootout`。

群晖 Container Manager 用同样的 YAML 时，在容器常规设置里勾“自动重启”即可，DSM 会自己处理开机拉起。

### 方式三：用图形界面创建容器

在 Podman Desktop、Docker Desktop 或群晖 Container Manager 中，核心配置都一样：

镜像：

```text
ghcr.io/aaronzsam101/aeroframe:latest
```

如果界面让你选择平台或架构，群晖用户请选择：

```text
linux/amd64
```

端口：

```text
宿主机 3000 -> 容器 80
```

卷挂载：

```text
/你的照片目录 -> /photos
```

环境变量：

```text
PHOTOS_DIR=/photos
READ_ONLY=true 或 false
```

如果图形界面要求填写容器端口，请填 `80`，除非你额外设置了 `PORT=3000`。



## 群晖 NAS 部署

特别提醒：群晖用户按 `amd64` / `linux/amd64` 镜像部署。Container Manager 如果出现平台或架构选项，请选 `linux/amd64`。

推荐路线：

```text
浏览器 HTTPS
  -> 群晖 DSM 反向代理 / 证书
  -> photo-viewer 容器 HTTP
  -> /photos 照片目录
```

这样 photo-viewer 不需要自己管理证书，群晖负责 HTTPS 和证书续期。

### 1. 准备照片共享文件夹

在群晖上，建议把照片放在真正的共享文件夹里，例如：

```text
/volume1/photo
/volume1/Aviation
/volume1/docker/photo-viewer/photos
```

注意：

- Container Manager 挂载的目录需要是容器能访问的共享文件夹。
- 不建议挂一个软链接目录。容器里看到软链接后，软链接指向的真实位置未必也被挂进去了，容易出现“能看到名字但打不开文件”。
- 排查真实路径时，不要只看 `ls -l` 的软链接结果；用 `mount` 看实际挂载点和共享文件夹位置更可靠。

### 2. 用 Container Manager 创建容器

在 Container Manager 里创建容器时，填这些配置。

镜像：

```text
ghcr.io/aaronzsam101/aeroframe:latest
```

端口：

```text
本地端口 3000 -> 容器端口 80
```

卷：

```text
/volume1/你的照片共享文件夹 -> /photos
```

环境变量：

```text
PHOTOS_DIR=/photos
READ_ONLY=false
```

如果只想浏览，不想在网页里出现删除、移动、重命名这些功能：

```text
READ_ONLY=true
```

### 3. 确认群晖挂载权限

这里也有两个“只读”概念：

- photo-viewer 的 `READ_ONLY` 控制网页里的增删改功能。
- 群晖 Container Manager 的卷权限控制容器是否真的能改文件。

如果群晖里把卷挂成只读，那么即使 `READ_ONLY=false`，网页上点删除、移动、重命名也会失败，因为容器没有写权限。

想允许管理照片时：

- `READ_ONLY=false`
- Container Manager 的 `/photos` 卷不要选只读
- 群晖共享文件夹权限也要允许容器运行用户读写

想只浏览时：

- `READ_ONLY=true`
- 群晖卷可以设为只读，这样更保险

### 4. 配置 HTTPS

推荐用 DSM 反向代理：

1. `控制面板 -> 安全性 -> 证书`，申请或导入证书。
2. `控制面板 -> 登录门户 -> 高级 -> 反向代理服务器`，新增规则。

来源：

```text
协议: HTTPS
主机名: photo.yourdomain.com
端口: 443
```

目标：

```text
协议: HTTP
主机名: 127.0.0.1
端口: 3000
```

然后在证书设置里，把 `photo.yourdomain.com` 绑定到对应证书。

访问：

```text
https://photo.yourdomain.com
```

### 5. 如果想让容器自己启 HTTPS

不推荐作为首选，但支持。

把证书和私钥放到群晖目录，例如：

```text
/volume1/docker/photo-viewer/certs/fullchain.pem
/volume1/docker/photo-viewer/certs/privkey.pem
```

额外挂载：

```text
/volume1/docker/photo-viewer/certs -> /certs:ro
```

环境变量：

```text
PHOTOS_DIR=/photos
HOST=0.0.0.0
PORT=3443
HTTPS_CERT_PATH=/certs/fullchain.pem
HTTPS_KEY_PATH=/certs/privkey.pem
READ_ONLY=false
```

端口：

```text
本地端口 3443 -> 容器端口 3443
```

访问：

```text
https://你的NAS地址:3443
```



## 环境变量说明

| 变量 | 默认值 | 说明 |
---|---|---
| `PHOTOS_DIR` | `/photos` | 容器或程序内部看到的照片目录 |
| `FRONTEND_DIR` | 未设置时依次探测 `frontend/dist`、`../frontend/dist`、`/app/frontend/dist` | 前端构建产物目录，后端从这里读取 `index.html` 和 `/assets/*` |
| `PORT` | 本地程序默认 `3000`，镜像默认 `80` | 服务监听端口 |
| `HOST` | 本地程序默认 `127.0.0.1`，镜像默认 `0.0.0.0` | 服务监听地址 |
| `READ_ONLY` | `false` | photo-viewer 只读模式，设为 `true` 后禁用写操作 |
| `PHASH_WARMUP` | `false` | 打开照片列表后是否自动后台预热相似照片缓存；默认关闭，避免只是浏览时持续扫原图 |
| `SIMILAR_SCAN_WORKERS` | `4` | 相似照片扫描的后端并发数；NAS 上可调成 `2`，本地机器可用默认值 |
| `ALLOW_RUNTIME_DIR_CHANGE` | `false` | 是否允许通过管理接口在运行时切换照片目录 |
| `PHOTO_VIEWER_CACHE_DIR` | 未设置 | 把元数据缓存、pHash 缓存和缩略图从这个目录下的子目录里读写，而不是写在照片库里的 `.photo_viewer`。照片目录挂在云盘 / FUSE 上时用 |
| `HTTPS_CERT_PATH` | 未设置 | HTTPS 证书 PEM 路径 |
| `HTTPS_KEY_PATH` | 未设置 | HTTPS 私钥 PEM 路径 |
| `AIRFRAME_URL` | 未设置 | 彩绘提醒的排班数据源根地址（它家的机场计划服务）。不设就不 externally 请求，提醒只剩本地关注表 |
| `AIRFRAME_PASSWORD` | 未设置 | 上面那台的整站密码，走 `POST /access/login` 换 cookie。只从环境变量读，密码不落进照片库目录 |
| `LIVERY_FEED_URL` | 未设置 | `AIRFRAME_URL` 的别名，两者都设时以 `AIRFRAME_URL` 为准 |
| `LIVERY_FEED_TOKEN` | 未设置 | 数据源换成 Bearer 鉴权时用，跟密码二选一 |
| `LIVERY_DEFAULT_AIRPORT` | `SHA` | 彩绘提醒默认看哪座城市的排班，`/api/config` 的 `defaultAirport` 就是它。用户在本机自己选过一次之后就一直跟着用户，这个值只兜底；不是三位字母时退回 `SHA` |

`HTTPS_CERT_PATH` 和 `HTTPS_KEY_PATH` 必须同时设置。只设置其中一个时，程序会拒绝启动，避免你误以为已经启用 HTTPS。

### 把缓存挪出照片库

默认所有状态都写在 `<照片库>/.photo_viewer/`：`meta.json`（EXIF 缓存）、`hash_cache.json`（相似照片的 pHash）、`exif_overrides.json`（手动补的拍摄时间等覆盖值）和 `thumbs/`（缩略图）。2939 张照片的库大概是 3.6 MB 的 JSON 加 93 MB 缩略图。

照片目录挂在云盘 / FUSE 上时，写这些文件既慢，又会被同步客户端抢着传。设一个外部目录：

```yaml
- name: PHOTO_VIEWER_CACHE_DIR
  value: /fast-cache
```

实际落盘的位置是 `/fast-cache/<照片库路径转义>-<哈希>/`：每个照片库一份，运行时切库也不会两个库的缓存互相盖。启动横幅里的 `State/缓存 → ...` 就是它，目录建不出来会直接 warn。

搬家和备份用 `ops/backup-state.sh`（它拿容器里的后端算目标路径，不在脚本里复刻命名规则）：

```bash
ops/backup-state.sh migrate /fast-cache   # 先搬，默认不带 93MB 缩略图
ops/backup-state.sh backup                # 定期备份到 ~/photo-viewer-backups，保留最近 10 份
```

`migrate` 传的那个目录会同时当成宿主路径和容器内路径 —— Podman 虚拟机看不见 macOS 的任意路径，所以要么挑一条两边写法完全一致的路径（`photo-viewer-pod.yaml` 里 `cache-volume` 那段注释就是这个写法），要么就别搬。不加 `--with-thumbs` 的话，93 MB 缩略图由新位置自己重建，第一次浏览会边看边生成。

这一步是可选项：缓存留在库里只是脏一点、跟着云盘多同步 96 MB，功能上没有任何问题。

`exif_overrides.json` 是唯一不可再生的数据 —— 手动补的拍摄时间、机型都在里面，丢了只能重新填，务必定期 `backup`。回收站 `.trash` 属于照片库本身，不在缓存里，也别跟着删。



## HTTPS 和公网访问

本地使用不需要 HTTPS：

```text
http://localhost:3000
```

NAS 或公网建议使用 HTTPS。推荐优先级：

1. 群晖 DSM 反向代理管理 HTTPS 证书。
2. Caddy / Nginx / oauth2-proxy 管理 HTTPS 和认证。
3. photo-viewer 自己读取证书启 HTTPS。

本项目目前没有内置登录系统，因此，只要能访问网页的人，就能浏览照片；如果 `READ_ONLY=false` 且文件挂载可写，还能管理照片。所以公网使用时请务必加认证。

### 只是自己看，最省事的一档

不用另起 oauth2-proxy / Authentik 这类服务：DSM「登录门户 → 反向代理规则」里给这条规则勾上验证方式 Basic，浏览器就会自己弹账号密码框，photo-viewer 一行代码都不用改；Caddy 的等价写法是一行 `basic_auth`。

想确认它没漏到公网，只看两件事：路由器和 DSM 上没有把 3000 转出去的端口映射、也没有指向这台机器的 DDNS 记录。手机在外网想看，用 Tailscale / WireGuard 进内网，比给它配一套账号系统便宜得多。

本地自签名证书示例：

```bash
openssl req -x509 -newkey rsa:2048 -nodes \
  -keyout localhost-key.pem \
  -out localhost-cert.pem \
  -days 365 \
  -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost,IP:127.0.0.1"

HTTPS_CERT_PATH=./localhost-cert.pem \
HTTPS_KEY_PATH=./localhost-key.pem \
PHOTOS_DIR=/path/to/photos \
PORT=3443 \
cargo run --release --manifest-path backend/Cargo.toml
```

打开：

```text
https://localhost:3443
```

自签名证书会触发浏览器安全提示。NAS 上建议使用可信 CA 签发的证书，或者让 DSM 反向代理处理证书。



## 常见问题

**Q：网页能打开，但看不到照片？**  
A：先检查 `PHOTOS_DIR` 是否是 `/photos`，再检查宿主机照片目录是否正确挂载到了容器的 `/photos`。

**Q：在群晖上挂载软链接目录，为什么读不到照片？**  
A：容器只看得到你挂进去的目录。软链接指向的真实目录如果没有被挂进容器，文件就会打不开。请挂真实共享文件夹，排查时用 `mount` 看真实挂载点。

**Q：我设置了 `READ_ONLY=false`，为什么还是删不掉或移动不了？**  
A：`READ_ONLY=false` 只是允许 photo-viewer 发起写操作。群晖或 Docker 的卷如果是只读，或者共享文件夹权限不允许写，操作仍然会失败。

**Q：我只是想安全浏览照片，应该怎么设？**  
A：设置 `READ_ONLY=true`，并把照片目录用只读方式挂载，例如 `/photos:ro`。这样前端隐藏管理入口，容器层也不能改文件。

**Q：换端口怎么做？**  
A：如果用镜像默认配置，容器端口是 `80`，改宿主机端口即可，例如 `8080:80`。如果你设置了 `PORT=3000`，就要映射到容器端口 `3000`。

**Q：HEIC 支持吗？**  
A：暂不支持。当前支持 JPG、PNG、WebP、TIFF。

**Q：能直接暴露到公网吗？**  
A：不建议。项目没有内置账号系统，请放在 DSM 反向代理、oauth2-proxy、Authentik、Caddy、Nginx 等认证入口后面。



## 开发者附录

### 支持的图片格式

JPG、PNG、WebP、TIFF、RAW（CR2 / CR3 / NEF / ARW / DNG / ORF / RW2 等，取内嵌预览图）

### API 端点

| 路由 | 说明 |
---|---
| `GET /` | 前端页面 |
| `GET /view/:path` | 可刷新查看器路由 |
| `GET /api/config` | 前端配置 |
| `GET /api/photos?sort=` | 照片列表 JSON；响应头 `x-scan-errors` / `x-scan-truncated` 报告部分扫描失败与截断 |
| `GET /api/scan/status` | 最近一次目录扫描的错误、截断与计数 |
| `GET /api/folders` | 照片库内的目录列表 |
| `POST /api/cache/refresh` | 清空缩略图 / 预览图内存缓存 |
| `GET /photos/:path` | 原图 |
| `GET /thumb/:path` | 缩略图 |
| `GET /preview/:path` | 预览图 |
| `POST /api/stage` | 暂存文件操作 |
| `GET /api/stage/list` | 待执行操作列表 |
| `POST /api/stage/remove/{id}` | 撤销一个待执行操作 |
| `POST /api/stage/clear` | 清空待执行操作 |
| `POST /api/stage/apply` | 应用暂存操作 |
| `GET /api/trash/list` | 回收站列表 |
| `GET /api/hash/:path` | 计算 SHA256 和感知哈希 |
| `GET /api/compare?a=&b=` | 对比两张照片 |
| `GET /api/similar?threshold=&limit=&max_photos=` | 扫描当前照片目录，查找相似照片 |
| `POST /api/similar/jobs?threshold=&limit=&max_photos=` | 创建后台相似照片扫描任务 |
| `GET /api/similar/jobs/:id` | 查看后台扫描进度和结果 |
| `GET /api/exif/lens/:path` | 读取照片的镜头型号 |
| `POST /api/exif/update` | 保存手动 EXIF 覆盖值 |
| `POST /api/reg/ocr` | 用机身文字识别补这张照片的机号（容器里没 tesseract 时返回 503） |
| `GET /api/spots` | 拍摄点档案：文件夹 → 坐标 |
| `POST /api/spots` | 保存一个拍摄点档案 |
| `POST /api/spots/delete` | 删除一个拍摄点档案 |
| `POST /api/spot/apply` | 把所在文件夹的档案坐标补进这张照片的 EXIF 覆盖层 |
| `GET /api/livery/feed?airport=&day=&refresh=` | 排班提醒：按机场三字码 + `YYYY-MM-DD` 取，机场和日期都先卡格式再拼 URL |
| `GET /api/livery/watch` | 关注表（本机手写的机号清单） |
| `POST /api/livery/watch` | 记一台：`{registration, name, note?, documented?}`，机号按数据源那套规则规整 |
| `POST /api/livery/watch/delete` | 删掉一台 |
| `GET /api/admin/allow_set_dir` | 是否允许运行时切换照片目录 |
| `POST /api/admin/set_photos_dir` | 运行时切换照片目录 |

`sort` 可选值：

```text
date-asc / date-desc / name-asc / name-desc / size-desc
```

查看器路由会把当前状态写入 URL 查询参数，例如 `sort`、`view`、`scale`、`q`、`collapse`、`open`、`closed`。

### 本地开发

后端：

```bash
cd backend
cargo check
PHOTOS_DIR=/path/to/photos PORT=3000 FRONTEND_DIR=../frontend/dist cargo run
```

前端：

```bash
cd frontend
npm ci
npm run dev        # Vite 开发服务器，接口按 vite.config.ts 代理到后端
npm run build      # tsc -b 类型检查 + Vite 产物输出到 frontend/dist
```

前后端分离运行时需要两份进程：后端提供 `/api`、`/photos`、`/thumb`、`/preview`，前端页面从 `frontend/dist`（或 Vite dev server）加载。

构建 release：

```bash
cd frontend && npm run build
cd ../backend && cargo build --release
PHOTOS_DIR=/path/to/photos PORT=3000 FRONTEND_DIR=../frontend/dist ./target/release/photo-viewer
```

### 验证改动

后端单元测试：

```bash
cd backend && cargo test
```

前端纯函数单元测试（分组、路径、分批状态、格式化）：

```bash
cd frontend && npm test        # vitest，无浏览器依赖
```

功能与交互回归（需要 Podman，全部在容器里跑，不碰 3000 端口的生产实例）：

```bash
./verify/suite.sh localhost/aeroframe:latest
```

它会起三个临时实例（只读挂真实图库 + 可写挂临时卷 + 一份从真实库只读抽出来的 18 张样本库），跑 parity / batch4-ui / conflict-ui / mobile-ui / similar / livery 六套断言，最后打印通过或失败的套件。彩绘提醒那一套刻意不给排班数据源，只验「没配时怎么说」和本地关注表的读写闭环。细节和已知坑见 [verify/README.md](verify/README.md)。

镜像装到生产之后再冒烟一次：

```bash
podman run --rm --shm-size=1g --network podman \
  -v "$PWD/verify:/work" -w /work --add-host=host.containers.internal:host-gateway \
  -e CHROME_PATH=/usr/lib/chromium/chromium -e OUT_DIR=/work/out \
  --entrypoint node docker.io/zenika/alpine-chrome:with-node prod-smoke.mjs
```

### 构建镜像

```bash
podman build -t aeroframe .
```

Docker 用户：

```bash
docker build -t aeroframe .
```

### Containerfile 说明

镜像是三阶段构建：

- frontend 阶段基于 `node:22-alpine`，用 `npm ci` 安装依赖并执行 `npm run build` 产出 `frontend/dist`。
- builder 阶段基于 Rust 镜像编译后端二进制。
- runtime 阶段基于 `debian:trixie-slim`，只放运行所需文件：后端二进制 + `frontend/dist`，由 `FRONTEND_DIR=/app/frontend/dist` 指向。
- 前端资源不落进二进制，运行时由 actix-web 直接从磁盘读取，并对未知路径回退到 `index.html`（SPA 路由）。

镜像默认值：

```text
PHOTOS_DIR=/photos
FRONTEND_DIR=/app/frontend/dist
PORT=80
HOST=0.0.0.0
READ_ONLY=false
```

### 项目结构

```text
photo-viewer/
├── Containerfile
├── photo-viewer-pod.yaml
├── backend/
│   ├── Cargo.toml
│   ├── Cargo.lock
│   ├── build.rs
│   └── src/
│       ├── main.rs
│       ├── lib.rs
│       ├── models.rs
│       ├── paths.rs
│       ├── handlers.rs
│       ├── file_ops.rs
│       ├── exif.rs
│       ├── exif_edit.rs
│       ├── hash.rs
│       └── utils.rs
└── frontend/
    ├── package.json
    ├── vite.config.ts
    ├── index.html
    └── src/
        ├── api/           # axios 实例与各接口封装
        ├── components/    # 头部、卡片、查看器、模态框
        ├── pages/         # GalleryPage
        ├── store/         # Redux Toolkit slice
        ├── styles/        # 主题变量与布局
        ├── types/         # 与后端 JSON 对应的类型
        ├── config/        # 前端常量
        └── utils/         # 分组、格式化、图片加载（含 *.test.ts 单元测试）
```

重构前的原生 JS 前端 `static/` 已删除，前端只保留 `frontend/`。

桌面外壳在 `desktop/`：

```text
desktop/
├── package.json
└── src-tauri/
    ├── Cargo.toml
    ├── build.rs
    ├── tauri.conf.json
    ├── Info.plist
    ├── icons/
    └── src/main.rs
```

`verify/` 是验收工具：无头浏览器跑的功能/交互/性能套件和运行脚本 `verify/suite.sh`，改代码后要重新跑，详见 [verify/README.md](verify/README.md)。

### 技术栈

后端：

- Rust
- actix-web（rustls 支持 HTTPS）
- Tokio
- Rayon
- image
- kamadak-exif

前端：

- TypeScript + React
- antd 组件库
- Vite
- Redux Toolkit + react-redux
- axios
- Intersection Observer 懒加载缩略图
- 并发受限的图片加载队列

桌面外壳：

- Tauri 2
- 系统 WebView

### 性能设计

- 图片列表扫描时按 `mtime` 和 `size` 缓存 EXIF 元数据。
- 相似照片扫描会复用照片目录扫描逻辑，并把结果写入后台任务进度。
- 如设置 `PHASH_WARMUP=true`，打开照片列表后会复用同一次目录扫描结果，在后台预热相似照片所需的感知哈希缓存；默认关闭，避免普通浏览时持续读取原图。
- 运行时状态统一存放在照片根目录的 `.photo_viewer/` 下：
  - `meta.json`：照片 EXIF / 排序元数据缓存。
  - `hash_cache.json`：相似照片扫描的感知哈希缓存，按 `mtime` 和 `size` 复用。
  - `exif_overrides.json`：手动编辑的 EXIF 覆盖值；这是用户数据，不应被“刷新缓存”删除。
- 首次计算感知哈希时会用有限并发加速，默认 `SIMILAR_SCAN_WORKERS=4`；如果缩略图已经在内存缓存中，会优先用缩略图计算，减少原图解码成本。
- 缩略图、预览图、单图哈希、双图比较和 OCR 共用最多 4 个并发前台图片任务，缓存命中直接返回。后台扫描也通过统一解码入口限制为最多 4 个并发解码；单张图像最多 8000 万像素、单边 20000 像素，解码器分配预算为 256 MiB。
- ExifTool / Tesseract 每次调用最多执行 25 秒，超时后终止并回收进程；输出文件受大小限制，临时文件在调用结束后删除。
- 原图下载按 64 KiB 分块传输，传输长度取自打开的文件句柄。
- 缩略图和预览图会缓存在内存中。
- 前端使用 Intersection Observer，只加载接近视口的图片。
- 图片加载队列限制并发，避免浏览器一次性加载太多图片。
- 默认服务端构建由 actix-web 从 `FRONTEND_DIR` 读取前端静态资源；`standalone` 构建通过构建脚本内嵌前端文件。
