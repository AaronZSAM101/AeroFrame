//! GitHub Releases based update check for the desktop shell.

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::RuntimeState;

const UPDATE_OWNER: &str = "AaronZSAM101";
const UPDATE_REPO: &str = "AeroFrame";
const RELEASE_PAGE_SIZE: usize = 20;
#[cfg(target_os = "macos")]
const APP_BUNDLE_NAME: &str = "AeroFrame Desktop.app";
const WINDOW_TITLE: &str = "AeroFrame 航影";
const WINDOW_TITLE_DOWNLOADING: &str = "AeroFrame 航影 — 正在下载更新";
#[cfg(target_os = "macos")]
const UPDATE_SCRIPT: &str = r#"#!/bin/sh
set -u

PROCESS_ID="$1"
TARGET_APP="$2"
NEW_APP="$3"
WORKING_DIRECTORY="$4"
BACKUP_APP="${TARGET_APP}.aeroframe-update-backup-${PROCESS_ID}"

cleanup_working_directory() {
    rm -rf "$WORKING_DIRECTORY"
}
trap cleanup_working_directory EXIT

launch_target_app() {
    if ! open "$TARGET_APP" >/dev/null 2>&1; then
        "$TARGET_APP/Contents/MacOS/aeroframe-desktop" >/dev/null 2>&1 &
    fi
}

wait_count=0
while kill -0 "$PROCESS_ID" 2>/dev/null; do
    if [ "$wait_count" -ge 240 ]; then
        echo "AeroFrame update: timed out waiting for the app to quit." >&2
        exit 1
    fi
    sleep 0.25
    wait_count=$((wait_count + 1))
done

if [ -e "$BACKUP_APP" ]; then
    launch_target_app
    exit 1
fi

if ! mv "$TARGET_APP" "$BACKUP_APP"; then
    echo "AeroFrame update: failed to move the current app bundle." >&2
    launch_target_app
    exit 1
fi

if ! mv "$NEW_APP" "$TARGET_APP"; then
    echo "AeroFrame update: failed to install the new app bundle." >&2
    if mv "$BACKUP_APP" "$TARGET_APP" 2>/dev/null; then
        rm -rf "$BACKUP_APP"
    fi
    launch_target_app
    exit 1
fi

launch_target_app
rm -rf "$BACKUP_APP"
"#;

static CHECK_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug)]
struct UpdateCandidate {
    version: Version,
    asset_name: String,
    download_url: String,
    size: u64,
    expected_sha256: Option<String>,
    checksum_url: Option<String>,
}

struct CheckRunningGuard;

impl Drop for CheckRunningGuard {
    fn drop(&mut self) {
        CHECK_RUNNING.store(false, Ordering::SeqCst);
    }
}

struct UpdateWorkDir {
    path: PathBuf,
    keep: bool,
}

impl UpdateWorkDir {
    fn new(parent: &Path) -> Result<Self, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = parent.join(format!(".aeroframe-update-{}-{stamp}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .map_err(|error| format!("无法在安装目录暂存更新，请检查写入权限：{error}"))?;
        Ok(Self { path, keep: false })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for UpdateWorkDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

pub fn spawn_check(app: AppHandle, manual: bool) {
    if CHECK_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let _guard = CheckRunningGuard;
        run_check(&app, manual);
    });
}

fn run_check(app: &AppHandle, manual: bool) {
    let current_version = app.package_info().version.clone();
    // 0.0.0 is the version of unreleased local and pull request builds. Avoid
    // replacing those during development; the tray menu still allows a check.
    if !manual && current_version == Version::new(0, 0, 0) {
        log(
            app,
            "automatic update check skipped for an unreleased 0.0.0 build",
        );
        return;
    }
    if !manual {
        let mut window_found = false;
        for _ in 0..300 {
            if app.get_webview_window("main").is_some() {
                window_found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !window_found {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let Some(asset_name) = expected_asset_name() else {
        log(app, "automatic updates are not available on this platform");
        if manual {
            show_info(app, "当前平台暂不支持自动更新。");
        }
        return;
    };
    let Some(target_app) = current_app_bundle() else {
        log(app, "desktop package not found");
        if manual {
            show_info(app, "请从完整的桌面安装包运行应用后再更新。");
        }
        return;
    };

    let releases = match fetch_releases(&current_version) {
        Ok(releases) => releases,
        Err(error) => {
            log(app, &format!("check failed: {error}"));
            if manual {
                show_error(app, format!("检查更新失败：{error}"));
            }
            return;
        }
    };
    let Some(candidate) = select_update(releases, &current_version, asset_name) else {
        log(
            app,
            &format!("no newer release with {asset_name} (current v{current_version})"),
        );
        if manual {
            show_info(app, format!("当前已是最新版本（v{current_version}）。"));
        }
        return;
    };
    log(
        app,
        &format!(
            "found update v{} (current v{current_version})",
            candidate.version
        ),
    );
    if !confirm_update(app, &candidate, &current_version) {
        log(app, "update skipped by user");
        return;
    }

    let title = app.get_webview_window("main");
    if let Some(window) = &title {
        let _ = window.set_title(&format!(
            "{WINDOW_TITLE_DOWNLOADING} v{}…",
            candidate.version
        ));
    }
    if let Err(error) = download_and_schedule_update(app, &candidate, &target_app) {
        if let Some(window) = &title {
            let _ = window.set_title(WINDOW_TITLE);
        }
        log(app, &format!("update failed: {error}"));
        let log_path = app.state::<RuntimeState>().log_path.clone();
        show_error(
            app,
            format!("更新失败：{error}\n\n日志：{}", log_path.display()),
        );
        return;
    }
    log(
        app,
        &format!(
            "update v{} scheduled; quitting to install",
            candidate.version
        ),
    );
    crate::request_quit(app);
}

fn log(app: &AppHandle, message: &str) {
    let state = app.state::<RuntimeState>();
    state.logger.line(&format!("desktop: update: {message}"));
}

fn show_info(app: &AppHandle, message: impl Into<String>) {
    app.dialog()
        .message(message)
        .title("AeroFrame 更新")
        .kind(MessageDialogKind::Info)
        .blocking_show();
}

fn show_error(app: &AppHandle, message: impl Into<String>) {
    app.dialog()
        .message(message)
        .title("AeroFrame 更新")
        .kind(MessageDialogKind::Error)
        .blocking_show();
}

fn confirm_update(app: &AppHandle, candidate: &UpdateCandidate, current: &Version) -> bool {
    app.dialog()
        .message(format!(
            "发现新版本 v{}（当前 v{current}）。\n\n是否立即下载并更新？更新完成后应用会自动重启。",
            candidate.version
        ))
        .title("AeroFrame 更新")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "立即更新".into(),
            "本次跳过".into(),
        ))
        .kind(MessageDialogKind::Info)
        .blocking_show()
}

fn curl() -> Command {
    let mut command = Command::new("curl");
    command.arg("--disable");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn fetch_releases(current: &Version) -> Result<Vec<Release>, String> {
    // AeroFrame is a public repository, so the release list needs no token.
    // GitHub still requires a User-Agent header for its REST API.
    let url = format!(
        "https://api.github.com/repos/{UPDATE_OWNER}/{UPDATE_REPO}/releases?per_page={RELEASE_PAGE_SIZE}"
    );
    let output = curl()
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--connect-timeout",
            "15",
            "--max-time",
            "30",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "X-GitHub-Api-Version: 2022-11-28",
        ])
        .arg("--header")
        .arg(format!("User-Agent: AeroFrame/{current}"))
        .arg(&url)
        .output()
        .map_err(|error| format!("无法执行 curl：{error}"))?;
    if !output.status.success() {
        return Err(format!(
            "GitHub API 返回错误：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("无法解析 GitHub Release 数据：{error}"))
}

fn parse_release_version(tag: &str) -> Option<Version> {
    let tag = tag.trim();
    let tag = tag
        .strip_prefix('v')
        .or_else(|| tag.strip_prefix('V'))
        .unwrap_or(tag);
    Version::parse(tag).ok()
}

fn select_update(
    releases: Vec<Release>,
    current: &Version,
    asset_name: &str,
) -> Option<UpdateCandidate> {
    // Releases in this repository also contain server and single-file assets.
    // Pick the newest stable release that has the desktop archive and a way to
    // verify it.
    let checksum_name = format!("{asset_name}.sha256");
    let mut best: Option<UpdateCandidate> = None;

    for release in releases {
        if release.draft || release.prerelease {
            continue;
        }
        let Some(version) = parse_release_version(&release.tag_name) else {
            continue;
        };
        if !version.pre.is_empty() || !version.cmp_precedence(current).is_gt() {
            continue;
        }
        let Some(asset) = release.assets.iter().find(|asset| asset.name == asset_name) else {
            continue;
        };
        let expected_sha256 = asset.digest.as_deref().and_then(parse_sha256_digest);
        let checksum_url = release
            .assets
            .iter()
            .find(|candidate| {
                candidate.name == checksum_name
                    || asset_name
                        .strip_suffix(".zip")
                        .is_some_and(|stem| candidate.name == format!("{stem}.sha256"))
            })
            .map(|checksum| checksum.browser_download_url.clone());
        if expected_sha256.is_none() && checksum_url.is_none() {
            continue;
        }
        if best
            .as_ref()
            .is_some_and(|previous| previous.version >= version)
        {
            continue;
        }
        best = Some(UpdateCandidate {
            version,
            asset_name: asset.name.clone(),
            download_url: asset.browser_download_url.clone(),
            size: asset.size,
            expected_sha256,
            checksum_url,
        });
    }
    best
}

fn parse_sha256_digest(digest: &str) -> Option<String> {
    let digest = digest.trim();
    let (algorithm, hash) = digest.split_once(':')?;
    if !algorithm.eq_ignore_ascii_case("sha256") {
        return None;
    }
    let hash = hash.trim();
    is_sha256_hex(hash).then(|| hash.to_ascii_lowercase())
}

fn parse_checksum_file(text: &str) -> Option<String> {
    let hash = text.split_whitespace().next()?;
    is_sha256_hex(hash).then(|| hash.to_ascii_lowercase())
}

fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn curl_download(
    url: &str,
    destination: &Path,
    progress: Option<(&AppHandle, u64)>,
) -> Result<(), String> {
    let mut child = curl()
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
            "--retry-delay",
            "2",
            "--connect-timeout",
            "20",
            "--max-time",
            "600",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--output",
        ])
        .arg(destination)
        .arg("--")
        .arg(url)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("无法执行 curl：{error}"))?;
    if let Some((app, size)) = progress.filter(|(_, size)| *size > 0) {
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            if let (Some(window), Ok(stat)) =
                (app.get_webview_window("main"), fs::metadata(destination))
            {
                let percent = (stat.len().saturating_mul(100) / size).min(100);
                let _ = window.set_title(&format!("{WINDOW_TITLE_DOWNLOADING} {percent}%"));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "下载更新文件失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|error| format!("无法打开更新文件：{error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("无法读取更新文件：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn verify_update_file(
    path: &Path,
    expected_size: u64,
    expected_sha256: &str,
) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("无法读取更新文件信息：{error}"))?;
    if expected_size > 0 && metadata.len() != expected_size {
        return Err("更新文件大小校验失败".to_string());
    }
    let actual_sha256 = sha256_file(path)?;
    if !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
        return Err("更新文件 SHA256 校验失败".to_string());
    }
    Ok(())
}

fn download_and_schedule_update(
    app: &AppHandle,
    candidate: &UpdateCandidate,
    target_app: &Path,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let parent = target_app.parent().ok_or("无法确定应用目录")?;
    #[cfg(not(target_os = "macos"))]
    let parent = target_app;
    let mut work_dir = UpdateWorkDir::new(parent)?;
    let zip_path = work_dir.path().join(&candidate.asset_name);
    curl_download(
        &candidate.download_url,
        &zip_path,
        Some((app, candidate.size)),
    )?;

    let expected_sha256 = match &candidate.expected_sha256 {
        Some(hash) => hash.clone(),
        None => {
            let checksum_url = candidate
                .checksum_url
                .as_deref()
                .ok_or_else(|| "发布缺少 SHA256 校验值".to_string())?;
            let checksum_path = work_dir.path().join("update.sha256");
            curl_download(checksum_url, &checksum_path, None)?;
            let text = fs::read_to_string(&checksum_path)
                .map_err(|error| format!("无法读取 SHA256 校验文件：{error}"))?;
            parse_checksum_file(&text).ok_or_else(|| "SHA256 校验文件格式无效".to_string())?
        }
    };
    verify_update_file(&zip_path, candidate.size, &expected_sha256)?;

    let new_app = extract_update(&zip_path, work_dir.path(), &candidate.version)?;
    schedule_install(app, work_dir.path(), target_app, &new_app)?;
    work_dir.keep();
    Ok(())
}

fn platform_archive(os: &str, arch: &str, translated: bool) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "x86_64") if !translated => Some("AeroFrame-Desktop-macos-x64.zip"),
        ("macos", "aarch64" | "x86_64") => Some("AeroFrame-Desktop-macos-arm64.zip"),
        ("windows", "x86_64") => Some("AeroFrame-Desktop-windows-x64.zip"),
        ("linux", "x86_64") => Some("AeroFrame-Desktop-linux-x64.tar.gz"),
        ("linux", "aarch64") => Some("AeroFrame-Desktop-linux-arm64.tar.gz"),
        _ => None,
    }
}

fn expected_asset_name() -> Option<&'static str> {
    let translated = cfg!(all(target_os = "macos", target_arch = "x86_64"))
        && Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.optional.arm64"])
            .output()
            .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"1");
    platform_archive(env::consts::OS, env::consts::ARCH, translated)
}

#[cfg(target_os = "macos")]
fn current_app_bundle() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let macos_dir = exe.parent()?;
    let contents_dir = macos_dir.parent()?;
    let app_dir = contents_dir.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS"
        || contents_dir.file_name()?.to_str()? != "Contents"
        || app_dir.extension()?.to_str()? != "app"
    {
        return None;
    }
    Some(app_dir.to_path_buf())
}

#[cfg(not(target_os = "macos"))]
fn current_app_bundle() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?;
    let ext = env::consts::EXE_SUFFIX;
    (exe.file_name()?.to_str()? == format!("aeroframe-desktop{ext}")
        && dir.join(format!("aeroframe-server{ext}")).is_file())
    .then(|| dir.to_owned())
}

#[cfg(target_os = "macos")]
fn extract_update(
    zip_path: &Path,
    work_dir: &Path,
    expected_version: &Version,
) -> Result<PathBuf, String> {
    let extract_dir = work_dir.join("extracted");
    fs::create_dir_all(&extract_dir).map_err(|error| format!("无法创建解压目录：{error}"))?;
    let status = Command::new("/usr/bin/ditto")
        .arg("-x")
        .arg("-k")
        .arg(zip_path)
        .arg(&extract_dir)
        .status()
        .map_err(|error| format!("无法运行 ditto：{error}"))?;
    if !status.success() {
        return Err("无法解压更新文件".to_string());
    }

    let app = extract_dir.join(APP_BUNDLE_NAME);
    if !app.is_dir()
        || !app.join("Contents/MacOS/aeroframe-desktop").is_file()
        || !app.join("Contents/MacOS/aeroframe-server").is_file()
    {
        return Err("更新包内容不完整".to_string());
    }

    let version = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .map_err(|error| format!("无法读取更新包版本：{error}"))?;
    if !version.status.success() {
        return Err("无法读取更新包版本".to_string());
    }
    let version_text = String::from_utf8_lossy(&version.stdout);
    let parsed = Version::parse(version_text.trim())
        .map_err(|error| format!("更新包版本号无效：{error}"))?;
    if parsed != *expected_version {
        return Err(format!("更新包版本为 {parsed}，期望 {expected_version}"));
    }
    let signed = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&app)
        .status()
        .is_ok_and(|s| s.success());
    if !signed {
        return Err("更新包签名校验失败".into());
    }
    Ok(app)
}

#[cfg(not(target_os = "macos"))]
fn extract_update(
    archive: &Path,
    work_dir: &Path,
    _expected_version: &Version,
) -> Result<PathBuf, String> {
    let mut unpack = Command::new("tar");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        unpack.creation_flags(0x08000000);
    }
    let status = unpack
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(work_dir)
        .arg("AeroFrame")
        .status()
        .map_err(|e| format!("无法启动 tar 解压更新：{e}"))?;
    let dir = work_dir.join("AeroFrame");
    let ext = env::consts::EXE_SUFFIX;
    if !status.success()
        || !dir.join("Sources/AeroFrame-source.tar.gz").is_file()
        || !["aeroframe-desktop", "aeroframe-server"]
            .iter()
            .all(|name| dir.join(format!("{name}{ext}")).is_file())
    {
        return Err("更新包内容不完整".into());
    }
    Ok(dir)
}

fn schedule_install(
    app: &AppHandle,
    work_dir: &Path,
    target_app: &Path,
    new_app: &Path,
) -> Result<(), String> {
    let log_path = app.state::<RuntimeState>().log_path.clone();
    let (stdout, stderr) = match (
        OpenOptions::new().create(true).append(true).open(&log_path),
        OpenOptions::new().create(true).append(true).open(&log_path),
    ) {
        (Ok(stdout), Ok(stderr)) => (Stdio::from(stdout), Stdio::from(stderr)),
        _ => (Stdio::null(), Stdio::null()),
    };

    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("powershell.exe");
        cmd.creation_flags(0x08000000)
            .env("AF_UPDATE_PID", std::process::id().to_string())
            .env("AF_UPDATE_TARGET", target_app)
            .env("AF_UPDATE_NEW", new_app)
            .env("AF_UPDATE_WORK", work_dir)
            .args(["-NoProfile", "-NonInteractive", "-Command", UPDATE_SCRIPT]);
        cmd
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", UPDATE_SCRIPT, "aeroframe-update"])
            .arg(std::process::id().to_string())
            .arg(target_app)
            .arg(new_app)
            .arg(work_dir);
        cmd
    };
    let child = command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|error| format!("无法启动更新程序：{error}"))?;
    drop(child);
    Ok(())
}

// Only replace files owned by the portable package. Other files may share this directory.
#[cfg(target_os = "linux")]
const UPDATE_SCRIPT: &str = r#"#!/bin/sh
set -u
pid=$1
target=$2
new=$3
work=$4
backup="$work/backup"
tries=0
while kill -0 "$pid" 2>/dev/null; do
    tries=$((tries+1))
    [ "$tries" -lt 240 ] || exit 1
    sleep 0.25
done
cd "$target" || exit 1
names="aeroframe-desktop aeroframe-server Sources"
rollback() {
    for name in $names; do
        if [ -e "$backup/$name" ]; then
            if [ -e "$name" ]; then mv "$name" "$new/$name" || exit 1; fi
            mv "$backup/$name" "$name" || exit 1
        fi
    done
    ./aeroframe-desktop </dev/null >/dev/null 2>&1 &
    exit 1
}
mkdir "$backup" || exit 1
for name in $names; do
    if [ -e "$name" ]; then mv "$name" "$backup/$name" || rollback; fi
    mv "$new/$name" "$name" || rollback
done
./aeroframe-desktop </dev/null >/dev/null 2>&1 &
child=$!
sleep 1
kill -0 "$child" 2>/dev/null || rollback
rm -rf "$work"
"#;

#[cfg(windows)]
const UPDATE_SCRIPT: &str = r#"
$ProcessId = [int]$env:AF_UPDATE_PID
$Target = $env:AF_UPDATE_TARGET
$New = $env:AF_UPDATE_NEW
$Work = $env:AF_UPDATE_WORK
$ErrorActionPreference = 'Stop'
$running = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
if ($running -and !$running.WaitForExit(60000)) { exit 1 }
$backup = [IO.Directory]::CreateDirectory((Join-Path $Work 'backup')).FullName
$names = @('aeroframe-desktop.exe','aeroframe-server.exe','Sources')
$exe = Join-Path $Target $names[0]
try {
    foreach ($name in $names) {
        $old = Join-Path $Target $name
        if (Test-Path -LiteralPath $old) {
            Move-Item -LiteralPath $old -Destination $backup
        }
        Move-Item -LiteralPath (Join-Path $New $name) -Destination $Target
    }
    $child = Start-Process -FilePath $exe -WorkingDirectory $Target -PassThru
    if ($child.WaitForExit(1000)) { throw 'Application exited during startup' }
} catch {
    Write-Warning $_
    foreach ($name in $names) {
        $saved = Join-Path $backup $name
        $dest = Join-Path $Target $name
        if (Test-Path -LiteralPath $saved) {
            if (Test-Path -LiteralPath $dest) { Move-Item -LiteralPath $dest -Destination $New }
            Move-Item -LiteralPath $saved -Destination $Target
        }
    }
    Start-Process -FilePath $exe -WorkingDirectory $Target
    exit 1
}
Remove-Item -LiteralPath $Work -Recurse -Force
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, digest: Option<&str>) -> Asset {
        Asset {
            name: name.to_string(),
            browser_download_url: format!("https://example.invalid/{name}"),
            size: 123,
            digest: digest.map(str::to_string),
        }
    }

    fn release(tag: &str, draft: bool, prerelease: bool, assets: Vec<Asset>) -> Release {
        Release {
            tag_name: tag.to_string(),
            draft,
            prerelease,
            assets,
        }
    }

    #[test]
    fn parses_prefixed_tag_versions() {
        assert_eq!(parse_release_version("v0.2.0"), Some(Version::new(0, 2, 0)));
        assert_eq!(parse_release_version("0.2.0"), Some(Version::new(0, 2, 0)));
        assert_eq!(parse_release_version("not-a-version"), None);
    }

    #[test]
    fn selects_the_newest_stable_release_with_a_verified_platform_asset() {
        let current = Version::new(0, 1, 0);
        let releases = vec![
            release(
                "v0.4.0",
                false,
                true,
                vec![asset("app.zip", Some("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"))],
            ),
            release(
                "v0.3.0",
                true,
                false,
                vec![asset("app.zip", Some("sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"))],
            ),
            release(
                "v0.2.1",
                false,
                false,
                vec![
                    asset("app.zip", Some("sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc")),
                    asset("app.zip.sha256", None),
                ],
            ),
            release(
                "v0.2.0",
                false,
                false,
                vec![asset("app.zip", Some("sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"))],
            ),
            release(
                "v0.1.0",
                false,
                false,
                vec![asset("app.zip", Some("sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"))],
            ),
            release("v0.5.0", false, false, vec![]),
        ];
        let candidate = select_update(releases, &current, "app.zip").unwrap();
        assert_eq!(candidate.version, Version::new(0, 2, 1));
        assert_eq!(candidate.asset_name, "app.zip");
    }

    #[test]
    fn accepts_a_checksum_asset_when_the_digest_is_missing() {
        let current = Version::new(0, 1, 0);
        let releases = vec![release(
            "v0.2.0",
            false,
            false,
            vec![asset("app.zip", None), asset("app.zip.sha256", None)],
        )];
        let candidate = select_update(releases, &current, "app.zip").unwrap();
        assert_eq!(candidate.version, Version::new(0, 2, 0));
        assert!(candidate.expected_sha256.is_none());
        assert!(candidate.checksum_url.is_some());
    }

    #[test]
    fn rejects_releases_without_integrity_information() {
        let current = Version::new(0, 1, 0);
        let releases = vec![release(
            "v0.2.0",
            false,
            false,
            vec![asset("app.zip", None)],
        )];
        assert!(select_update(releases, &current, "app.zip").is_none());
    }

    #[test]
    fn parses_github_digests_and_checksum_files() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sha256_digest(&format!("sha256:{hash}")),
            Some(hash.to_string())
        );
        assert_eq!(parse_sha256_digest("sha512:abc"), None);
        assert_eq!(
            parse_checksum_file(&format!("{hash}  app.zip\n")),
            Some(hash.to_string())
        );
        assert_eq!(parse_checksum_file("not a checksum"), None);
    }

    #[test]
    fn verifies_size_and_checksum_before_installation() {
        let temp = UpdateWorkDir::new(&env::temp_dir()).unwrap();
        let file = temp.path().join("test.zip");
        fs::write(&file, b"abc").unwrap();
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify_update_file(&file, 3, hash).unwrap();
        assert!(verify_update_file(&file, 4, hash).is_err());
        fs::write(&file, b"xyz").unwrap();
        assert!(verify_update_file(&file, 3, hash).is_err());
    }

    #[test]
    fn portable_assets_and_rosetta() {
        for (os, arch, translated, suffix) in [
            ("macos", "x86_64", true, "macos-arm64.zip"),
            ("macos", "x86_64", false, "macos-x64.zip"),
            ("windows", "x86_64", false, "windows-x64.zip"),
            ("linux", "aarch64", false, "linux-arm64.tar.gz"),
            ("linux", "x86_64", false, "linux-x64.tar.gz"),
        ] {
            assert!(platform_archive(os, arch, translated)
                .unwrap()
                .ends_with(suffix));
        }
        assert!(platform_archive("linux", "unknown", false).is_none());
    }

    #[test]
    fn skips_prerelease_tags_and_accepts_packaged_mac_checksum() {
        let releases = ["v0.2.0", "v0.3.0-beta.1"].map(|tag| {
            release(
                tag,
                false,
                false,
                vec![asset("app.zip", None), asset("app.sha256", None)],
            )
        });
        let update = select_update(releases.into(), &Version::new(0, 1, 0), "app.zip").unwrap();
        assert_eq!(update.version, Version::new(0, 2, 0));
    }

    #[test]
    fn platform_asset_name_matches_the_build_architecture() {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        assert_eq!(
            expected_asset_name(),
            Some("AeroFrame-Desktop-macos-arm64.zip")
        );
        assert!(expected_asset_name().is_some());
    }
}
