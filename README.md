# AeroFrame

AeroFrame 是一个轻量的照片浏览和管理工具，面向航空摄影师提供机号搜索、彩绘提醒、拍摄点档案等功能。可在 macOS、Windows、Linux 桌面应用、单文件应用，或 Docker / Podman 服务中运行。

完整的功能、部署、配置和开发文档在 [AeroFrame Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)。

## 构建与发布

打开 [Release](https://github.com/AaronZSAM101/AeroFrame/actions/workflows/desktop.yml) → Run workflow，选择 `main`，在 `version` 输入 `v0.2.0` 或 `v0.2.0-beta.3` 等版本号。工作流自动为本次运行的提交创建标签。已有标签仅在提交一致时复用。留空版本号可在任意分支打包测试，不创建标签、发布版本或推送镜像。

PR 和主分支的 CI 集中执行前端、服务端和桌面壳测试。推送版本标签（如 `v0.2.0-beta.3`）后，Release 的 `dispatch` 任务启动 `build` 任务。已进入 main 的提交共享主分支缓存，其他提交使用标签隔离的缓存。构建会校验标签对应的提交，Beta 关闭后端完整 LTO，正式版保留完整 LTO。

每次发布生成五个平台的桌面包和单文件包，并发布双架构 Docker 镜像。Linux 桌面包复用同架构 Ubuntu 22.04 单文件包中的服务端，在 Ubuntu 24.04 验证窗口和服务启动。

## 快速开始

macOS 本机推荐桌面版；需要单个可执行文件用单文件应用；服务器、NAS 或浏览器访问用 Docker / Podman。

### macOS 桌面版

在 [Releases](https://github.com/AaronZSAM101/AeroFrame/releases) 下载对应芯片的 DMG（推荐）或 zip：

| 平台 | DMG | ZIP |
| --- | --- | --- |
| macOS 11+ Apple Silicon | `AeroFrame-Desktop-macos-arm64.dmg` | `AeroFrame-Desktop-macos-arm64.zip` |
| macOS 11+ Intel | `AeroFrame-Desktop-macos-x64.dmg` | `AeroFrame-Desktop-macos-x64.zip` |

打开 DMG 后将 `AeroFrame Desktop.app` 拖入「应用程序」；使用 zip 时先解压。首次启动如果没有保存过照片目录，会打开目录设置。关闭窗口后应用留在菜单栏，托盘菜单可以检查更新或退出。

桌面版使用 ad-hoc 签名；首次从网络下载后打开时，macOS 可能要求在「系统设置 → 隐私与安全性」中放行。完整说明、自动更新和源码构建见 [桌面应用](https://github.com/AaronZSAM101/AeroFrame/wiki/Desktop-App)。

### Windows 和 Linux 原生桌面测试版

从 [Release 工作流](https://github.com/AaronZSAM101/AeroFrame/actions/workflows/desktop.yml) 下载手动构建或版本标签对应的桌面测试包。完整解压后保留同目录的 `aeroframe-server` 和 `Sources`。

- Windows x64 使用 `AeroFrame-Desktop-windows-x64.zip`，运行 `aeroframe-desktop.exe`，需要 WebView2 Runtime。
- Linux x64 / ARM64 使用 `AeroFrame-Desktop-linux-x64.tar.gz` 或 `AeroFrame-Desktop-linux-arm64.tar.gz`，运行 `./aeroframe-desktop`。构建基于 Ubuntu 24.04，需要 WebKitGTK 4.1、GTK 3 和 Ayatana AppIndicator。

这两个平台关闭主窗口即退出。

### 桌面版更新和浏览

带版本号的桌面应用在启动后检查 GitHub 稳定版，也可从托盘选择「检查更新」。发现适用于本机的新版本时，可以「本次跳过」或「立即更新」。确认后，窗口标题显示下载进度，应用校验大小和 SHA-256，退出并替换后重启。Apple 芯片上的 Intel 版优先获取 arm64 更新。开发构建 `0.0.0` 仅手动检查。

更新需要安装目录可写和 curl。Windows 和 Linux 便携版还需要系统 tar，Windows 使用 PowerShell。请为便携包保留独立目录，更新会替换主程序、内置服务和随包的 Sources。网络不可用时可以继续浏览本地照片。

三端共用 RAW 预览和查看逻辑。100% 查看优先使用与有效画幅相符的相机 JPEG，点击工具栏的「相机 JPEG → RAW」切换到 rawler 开发结果。缺少合适的 JPEG 时自动解码 RAW。传感器解码会参考同一文件中画幅比例接近的相机 JPEG，按亮度分布适度提亮中间调，保留黑白端点。参考不足或亮度已接近时保持原显影结果。此调整只影响查看效果，原片和内嵌 JPEG 保持不变。ExifTool 用于补充预览提取及元数据操作。

查看照片时单击图片以点击位置为中心切换到 100%（照片像素与屏幕物理像素一一对应），再次单击适合窗口。拖动图片可平移。筛图页拖动胶片条上边缘调整缩略图高度，双击分隔条恢复默认高度。

按 Backspace 将当前照片加入待删除列表并前进一张，末张停留。对已标记的照片再次按 Backspace 可撤销。Delete、D 和工具栏按钮仅切换标记。胶片条以红色标记待删除项，未标记照片不受影响。

画廊、待处理和回收站支持 ⌘/Ctrl + 点击逐张加选或取消，Shift + 点击按显示顺序连续加选。⌘/Ctrl + A 全选当前筛选结果中的可选项，包含滚动区域外的照片。Esc 或 ⌘/Ctrl + Shift + A 取消选择。搜索框保留文字编辑快捷键。

「待处理」与「回收站」可切换缩略图和列表，按目录筛选、搜索路径、Shift 连选或全选。点击照片进入预览，左右键切换，Esc 返回。待处理预览中按 Backspace 撤销当前操作。回收站使用最长边 2400 像素的预览，点击「恢复所选」后进入「待处理」核对原路径。

执行按队列顺序处理全部操作。筛选或勾选部分照片时，先点击「核对全部」查看范围。多个操作类型混合时会再次确认。目标重名会显示冲突项，可撤销冲突操作或解决重名后重试。

后台读取元数据时显示读取状态。CR3 文件可直接读取相机、拍摄参数和 GPS 目录，超大 PNG 在 8000 万像素和单边 20000 像素以内逐行生成缩略图和预览。

快速翻图先显示屏幕预览。停留 350 毫秒后，按查看区域和屏幕像素密度补充更清晰的内嵌图，长边上限 2400 像素。100% 查看时切换图源、连续翻图会保持观察点的相对位置。停留后沿翻图方向预取一张相机 JPEG，只有当前照片才触发传感器开发。同一服务内的两个模式选用同一图库时共享评分和文件操作锁，待处理队列仍按模式分开。

### 单文件应用

在 [Releases](https://github.com/AaronZSAM101/AeroFrame/releases) 下载对应平台的 zip：

| 平台 | 文件 |
| --- | --- |
| macOS 11+ Apple Silicon | `AeroFrame-macos-arm64.zip` |
| macOS 11+ Intel | `AeroFrame-macos-x64.zip` |
| Windows 10/11 x64 | `AeroFrame-windows-x64.zip` |
| Linux x64（glibc 2.35+） | `AeroFrame-linux-x64.zip` |
| Linux ARM64（glibc 2.35+） | `AeroFrame-linux-arm64.zip` |

macOS 解压后将 `AeroFrame.app` 拖入「应用程序」；Windows 运行 `AeroFrame.exe`；Linux 运行 `AeroFrame`。首次启动选择照片目录。

macOS 和 Windows 的产物当前未做发布者证书签名，可能出现系统安全提示。完整说明和源码构建见 [单文件应用](https://github.com/AaronZSAM101/AeroFrame/wiki/Single-File-App)。

### Docker / Podman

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

打开 `http://localhost:3000`。需要管理照片时去掉 `:ro` 并设置 `READ_ONLY=false`。完整部署见 [Podman / Docker 运行](https://github.com/AaronZSAM101/AeroFrame/wiki/Podman-and-Docker)，群晖、环境变量和 HTTPS 配置见 [AeroFrame Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)。

项目没有内置账号系统，放到公网前请务必加认证，详见 [HTTPS 和公网访问](https://github.com/AaronZSAM101/AeroFrame/wiki/HTTPS-and-Public-Access)。

## 更多文档

更多功能和部署说明见 [AeroFrame Wiki](https://github.com/AaronZSAM101/AeroFrame/wiki)：

- [功能说明](https://github.com/AaronZSAM101/AeroFrame/wiki/Features)
- [筛图工作流](https://github.com/AaronZSAM101/AeroFrame/wiki/Culling)
- [先选一种部署方式](https://github.com/AaronZSAM101/AeroFrame/wiki/Choosing-a-Deployment)
- [群晖 NAS 部署](https://github.com/AaronZSAM101/AeroFrame/wiki/Synology-NAS)
- [环境变量说明](https://github.com/AaronZSAM101/AeroFrame/wiki/Environment-Variables)
- [HTTPS 和公网访问](https://github.com/AaronZSAM101/AeroFrame/wiki/HTTPS-and-Public-Access)
- [常见问题](https://github.com/AaronZSAM101/AeroFrame/wiki/FAQ)
- [开发者附录](https://github.com/AaronZSAM101/AeroFrame/wiki/Development)（本地运行与构建）
