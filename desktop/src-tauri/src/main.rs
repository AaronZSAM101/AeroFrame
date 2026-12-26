#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(any(test, not(target_os = "macos")))]
mod portable;
mod update;

use std::{
    env,
    fs::{File, OpenOptions},
    io::Write,
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const WINDOW_LABEL: &str = "main";
#[cfg(target_os = "macos")]
const SIDECAR_NAME: &str = "aeroframe-server";
const PREFERRED_PORTS: std::ops::RangeInclusive<u16> = 47821..=47840;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

struct RuntimeState {
    stdin: Mutex<Option<ChildStdin>>,
    quitting: AtomicBool,
    failed: AtomicBool,
    logger: Arc<Logger>,
    log_path: PathBuf,
}

struct Logger {
    file: Mutex<Option<File>>,
}

impl Logger {
    fn new(path: &Path) -> Self {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = OpenOptions::new().create(true).append(true).open(path).ok();
        Self {
            file: Mutex::new(file),
        }
    }

    fn line(&self, line: &str) {
        let mut guard = self.file.lock().unwrap();
        if let Some(file) = guard.as_mut() {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn log_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Logs/AeroFrame/app.log");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local)
                .join("AeroFrame")
                .join("logs")
                .join("app.log");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(state) = env::var_os("XDG_STATE_HOME") {
            return PathBuf::from(state).join("aeroframe").join("app.log");
        }
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("aeroframe")
                .join("app.log");
        }
    }
    env::temp_dir().join("aeroframe-desktop.log")
}

#[cfg(not(target_os = "macos"))]
fn sidecar_path(app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let bytes = include_bytes!(concat!(
        "../binaries/aeroframe-server-",
        env!("AF_TARGET"),
        ".exe"
    ));
    #[cfg(not(windows))]
    let bytes = include_bytes!(concat!("../binaries/aeroframe-server-", env!("AF_TARGET")));
    let root = app.path().app_local_data_dir()?.join("runtime");
    Ok(portable::materialize(&root, bytes)?)
}

#[cfg(target_os = "macos")]
fn sidecar_path(_app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let exe = env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| std::io::Error::other("AeroFrame 找不到可执行文件目录"))?;
    let path = dir.join(SIDECAR_NAME);
    if !path.is_file() {
        return Err(format!("未找到 {}", path.display()).into());
    }
    Ok(path)
}

fn choose_port() -> std::io::Result<u16> {
    for port in PREFERRED_PORTS.clone() {
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return Ok(port);
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

fn open_append(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn stop_sidecar(state: &RuntimeState) {
    if let Some(mut stdin) = state.stdin.lock().unwrap().take() {
        let _ = stdin.write_all(b"shutdown\n");
    }
}

fn fatal(app: &AppHandle, message: impl Into<String>) {
    let message = message.into();
    let state = app.state::<RuntimeState>();
    state.logger.line(&format!("desktop: {message}"));
    if state.quitting.load(Ordering::SeqCst) || state.failed.swap(true, Ordering::SeqCst) {
        return;
    }
    stop_sidecar(&state);
    let text = format!("{message}\n\n日志：{}", state.log_path.display());
    let app = app.clone();
    std::thread::spawn(move || {
        app.dialog()
            .message(text)
            .title("AeroFrame")
            .kind(MessageDialogKind::Error)
            .blocking_show();
        app.exit(1);
    });
}

fn request_quit(app: &AppHandle) {
    let state = app.state::<RuntimeState>();
    if state.failed.load(Ordering::SeqCst) || state.quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    state.logger.line("desktop: quitting");
    stop_sidecar(&state);
}

fn build_tray(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let show = MenuItem::with_id(app, "show-window", "显示主窗口", true, None::<&str>)?;
    let check_update = MenuItem::with_id(app, "check-update", "检查更新", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 AeroFrame", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &check_update, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("AeroFrame 航影")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show-window" => show_main_window(app),
            "check-update" => update::spawn_check(app.clone(), true),
            "quit" => request_quit(app),
            _ => {}
        });

    #[cfg(target_os = "macos")]
    {
        let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?;
        builder = builder.icon_templated(icon);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let icon = app
            .default_window_icon()
            .cloned()
            .ok_or_else(|| std::io::Error::other("AeroFrame 缺少应用图标"))?;
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

fn open_main_window(app: &AppHandle, url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let url: tauri::Url = url.parse()?;
    WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::External(url))
        .on_new_window(|url, _| {
            use tauri::webview::NewWindowResponse;
            if !url
                .as_str()
                .starts_with("https://github.com/AaronZSAM101/AeroFrame/")
            {
                return NewWindowResponse::Allow;
            }
            #[cfg(target_os = "macos")]
            let opener = "/usr/bin/open";
            #[cfg(windows)]
            let opener = "explorer.exe";
            #[cfg(target_os = "linux")]
            let opener = "xdg-open";
            if Command::new(opener).arg(url.as_str()).spawn().is_ok() {
                NewWindowResponse::Deny
            } else {
                NewWindowResponse::Allow
            }
        })
        .title("AeroFrame 航影")
        .inner_size(1280.0, 840.0)
        .min_inner_size(960.0, 620.0)
        .center()
        .build()?;
    app.state::<RuntimeState>()
        .logger
        .line("desktop: main window created");
    Ok(())
}

fn supervise(app: AppHandle, mut child: Child, port: u16, logger: Arc<Logger>) {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let started = Instant::now();
    let mut window_requested = false;
    let mut shutdown_started: Option<Instant> = None;

    loop {
        let (quitting, failed) = {
            let state = app.state::<RuntimeState>();
            (
                state.quitting.load(Ordering::SeqCst),
                state.failed.load(Ordering::SeqCst),
            )
        };

        match child.try_wait() {
            Ok(Some(status)) => {
                if failed {
                    return;
                }
                if quitting {
                    app.exit(0);
                } else {
                    let code = status
                        .code()
                        .map(|code| code.to_string())
                        .unwrap_or_else(|| "未知".to_string());
                    fatal(
                        &app,
                        format!("AeroFrame 本地服务意外退出（退出码：{code}）"),
                    );
                }
                return;
            }
            Ok(None) => {}
            Err(error) => {
                if failed {
                    return;
                }
                if quitting {
                    app.exit(0);
                } else {
                    fatal(&app, format!("无法检查 AeroFrame 本地服务状态：{error}"));
                }
                return;
            }
        }

        if quitting || failed {
            let start = *shutdown_started.get_or_insert_with(Instant::now);
            if start.elapsed() > SHUTDOWN_TIMEOUT {
                logger.line("desktop: AeroFrame 本地服务未在超时内退出，强制结束");
                let _ = child.kill();
                let _ = child.wait();
                if !failed {
                    app.exit(0);
                }
                return;
            }
        } else if !window_requested {
            if started.elapsed() > STARTUP_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                fatal(&app, "AeroFrame 本地服务启动超时");
                return;
            }
            if TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok() {
                window_requested = true;
                logger.line(&format!("desktop: sidecar ready at 127.0.0.1:{port}"));
                let url = format!("http://127.0.0.1:{port}");
                let app_for_window = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Err(error) = open_main_window(&app_for_window, &url) {
                        fatal(&app_for_window, format!("无法打开主窗口：{error}"));
                    }
                });
            }
        }

        std::thread::sleep(Duration::from_millis(100));
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let log_path = log_path();
    let logger = Arc::new(Logger::new(&log_path));
    logger.line(&format!(
        "desktop: starting AeroFrame Desktop (log: {})",
        log_path.display()
    ));
    app.manage(RuntimeState {
        stdin: Mutex::new(None),
        quitting: AtomicBool::new(false),
        failed: AtomicBool::new(false),
        logger: logger.clone(),
        log_path: log_path.clone(),
    });

    let port = match choose_port() {
        Ok(port) => port,
        Err(error) => {
            fatal(
                app.handle(),
                format!("无法选择 AeroFrame 本地服务端口：{error}"),
            );
            return Ok(());
        }
    };
    if !PREFERRED_PORTS.contains(&port) {
        logger.line(&format!(
            "desktop: preferred ports busy, using 127.0.0.1:{port}"
        ));
    }
    let sidecar = match sidecar_path(app.handle()) {
        Ok(path) => path,
        Err(error) => {
            fatal(
                app.handle(),
                format!("无法启动 AeroFrame 本地服务：{error}"),
            );
            return Ok(());
        }
    };
    logger.line(&format!(
        "desktop: starting {} on 127.0.0.1:{port}",
        sidecar.display()
    ));

    // 本地服务日志直接追加到文件，不依赖父进程保持管道打开；
    // 父进程退出时本地服务仍能记录退出过程并完成缓存落盘。
    let (stdout, stderr) = match (open_append(&log_path), open_append(&log_path)) {
        (Ok(stdout), Ok(stderr)) => (Stdio::from(stdout), Stdio::from(stderr)),
        _ => {
            logger.line("desktop: 无法打开本地服务日志，改用空输出");
            (Stdio::null(), Stdio::null())
        }
    };

    let mut command = Command::new(&sidecar);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = match command
        .args(["--no-browser", "--shutdown-on-stdin"])
        .env("PORT", port.to_string())
        .stdin(Stdio::piped())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            fatal(
                app.handle(),
                format!("无法启动 AeroFrame 本地服务：{error}"),
            );
            return Ok(());
        }
    };
    let Some(stdin) = child.stdin.take() else {
        let _ = child.kill();
        fatal(app.handle(), "AeroFrame 本地服务没有可用的标准输入");
        return Ok(());
    };
    app.state::<RuntimeState>()
        .stdin
        .lock()
        .unwrap()
        .replace(stdin);

    let app_for_supervisor = app.handle().clone();
    let logger_for_supervisor = logger.clone();
    std::thread::spawn(move || supervise(app_for_supervisor, child, port, logger_for_supervisor));

    if let Err(error) = build_tray(app) {
        #[cfg(target_os = "macos")]
        fatal(app.handle(), format!("无法创建托盘图标：{error}"));
        #[cfg(not(target_os = "macos"))]
        logger.line(&format!("desktop: tray unavailable: {error}"));
    }
    update::spawn_check(app.handle().clone(), false);

    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(setup)
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<RuntimeState>();
                if !state.quitting.load(Ordering::SeqCst) && !state.failed.load(Ordering::SeqCst) {
                    api.prevent_close();
                    #[cfg(target_os = "macos")]
                    let _ = window.hide();
                    #[cfg(not(target_os = "macos"))]
                    request_quit(window.app_handle());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building AeroFrame")
        .run(|app, event| match event {
            RunEvent::ExitRequested { .. } | RunEvent::Exit => {
                app.state::<RuntimeState>()
                    .quitting
                    .store(true, Ordering::SeqCst);
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_main_window(app),
            _ => {}
        });
}
