use actix_web::{dev::Service, middleware::Compress, web, App, HttpServer};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tokio::sync::RwLock;

use photo_viewer::{
    cache_paths, culling, exif_edit, file_ops, handlers, hash, livery, models::AppState,
    registration, spots,
};

fn env_flag(name: &str) -> bool {
    matches!(
        std::env::var(name)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

async fn persist_meta_cache_atomic(
    cache_path: &PathBuf,
    snapshot: &HashMap<String, photo_viewer::models::CachedMeta>,
) -> Result<(), String> {
    let buf = serde_json::to_vec_pretty(snapshot)
        .map_err(|e| format!("serialize meta cache failed: {e}"))?;

    let tmp_name = format!(
        ".{}.tmp",
        cache_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("photo_viewer_meta.json")
    );
    let tmp_path = cache_path.with_file_name(tmp_name);

    if let Some(parent) = cache_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("create cache dir failed: {e}"))?;
    }
    tokio::fs::write(&tmp_path, &buf)
        .await
        .map_err(|e| format!("write temp cache failed: {e}"))?;
    tokio::fs::rename(&tmp_path, cache_path)
        .await
        .map_err(|e| format!("atomic rename cache failed: {e}"))?;
    Ok(())
}

/// 桌面壳关闭 stdin 或写入 shutdown 时触发与系统退出信号相同的优雅关闭流程。
///
/// 读取放在普通线程里：收到系统信号退出时，阻塞在 stdin 上的读取不会拖住
/// Tokio 运行时的关闭流程。
fn wait_for_stdin_command() {
    use std::io::BufRead;

    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if line.trim() == "shutdown" => return,
            Ok(_) => {}
        }
    }
}

/// 等待进程退出触发：Unix 下同时监听 CTRL+C 和 SIGTERM（Docker/K8s 兼容），
/// 其他平台仅监听 CTRL+C；桌面壳通过 `--shutdown-on-stdin` 追加 stdin 关闭与
/// `shutdown` 指令。
async fn wait_for_shutdown_signal() {
    if std::env::args().any(|arg| arg == "--shutdown-on-stdin") {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            wait_for_stdin_command();
            let _ = tx.send(());
        });
        tokio::select! {
            _ = wait_for_os_shutdown_signal() => {}
            _ = rx => {
                tracing::info!("Received shutdown command on stdin");
            }
        }
    } else {
        wait_for_os_shutdown_signal().await;
    }
}

/// 等待系统退出信号。
async fn wait_for_os_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    res = tokio::signal::ctrl_c() => {
                        if let Err(e) = res {
                            tracing::warn!("Failed to listen for ctrl-c: {}", e);
                        }
                    },
                    _ = sigterm.recv() => {
                        tracing::info!("Received SIGTERM");
                    },
                }
            }
            Err(e) => {
                tracing::warn!(
                    "Failed to register SIGTERM handler: {}; falling back to ctrl-c only",
                    e
                );
                tokio::signal::ctrl_c().await.ok();
            }
        }
        return;
    }
    #[cfg(not(unix))]
    {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::warn!("Failed to listen for shutdown signal: {}", e);
        }
    }
}

async fn flush_caches_on_shutdown(
    photos_dir: Arc<RwLock<PathBuf>>,
    meta_cache: Arc<RwLock<HashMap<String, photo_viewer::models::CachedMeta>>>,
    exif_overrides: Arc<RwLock<HashMap<String, photo_viewer::models::ExifData>>>,
) {
    // 退出时按当前照片目录推导路径：运行中换过库也不会把缓存写回旧目录
    let current = photos_dir.read().await.clone();
    let cache_path = cache_paths::meta_cache(&current);
    let exif_overrides_path = cache_paths::exif_overrides(&current);

    tracing::info!("Shutdown signal received, flushing meta cache...");
    let snapshot = {
        let guard = meta_cache.read().await;
        guard.clone()
    };

    if let Err(e) = persist_meta_cache_atomic(&cache_path, &snapshot).await {
        tracing::warn!("Failed to flush meta cache on shutdown: {}", e);
    }

    let exif_snapshot = {
        let guard = exif_overrides.read().await;
        guard.clone()
    };
    if let Err(e) =
        exif_edit::persist_exif_overrides_atomic(&exif_overrides_path, &exif_snapshot).await
    {
        tracing::warn!("Failed to flush exif overrides on shutdown: {}", e);
    }
}

fn load_tls_config(cert_path: &str, key_path: &str) -> Result<rustls::ServerConfig, String> {
    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|_| "failed to install rustls crypto provider".to_string())?;

    let cert_data =
        std::fs::read(cert_path).map_err(|e| format!("failed to read certificate: {e}"))?;
    let key_data = std::fs::read(key_path).map_err(|e| format!("failed to read key: {e}"))?;

    let certs = rustls_pemfile::certs(&mut cert_data.as_slice())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("failed to parse certificates: {e}"))?;
    let key = rustls_pemfile::private_key(&mut key_data.as_slice())
        .map_err(|e| format!("failed to parse private key: {e}"))?
        .ok_or_else(|| "no private key found in key file".to_string())?;

    rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("invalid TLS certificate/key pair: {e}"))
}

fn photos_dir_from_env() -> PathBuf {
    if let Ok(p) = std::env::var("PHOTOS_DIR") {
        PathBuf::from(p)
    } else if let Some(path) = photo_viewer::desktop::saved_library_for("finished") {
        path
    } else if let Some(p) = option_env!("DEFAULT_PHOTOS_DIR") {
        PathBuf::from(p)
    } else {
        PathBuf::from("/photos")
    }
}

async fn initialize_workspace(
    photos_dir: PathBuf,
    read_only: bool,
    workspace: &'static str,
) -> AppState {
    if photos_dir == photo_viewer::desktop::empty_library(workspace) {
        let _ = std::fs::create_dir_all(&photos_dir);
    }
    let state_dir = cache_paths::state_dir(&photos_dir);
    match std::fs::create_dir_all(&state_dir) {
        Ok(_) => tracing::info!("    State/缓存 → {}", state_dir.display()),
        Err(e) => tracing::warn!(
            "    State/缓存 → {} 建不出来：{}（分批与元数据缓存会在写盘时报错）",
            state_dir.display(),
            e
        ),
    }

    let state = AppState {
        workspace,
        photos_dir: Arc::new(RwLock::new(photos_dir.clone())),
        read_only,
        thumb_cache: Arc::new(RwLock::new(HashMap::new())),
        preview_cache: Arc::new(RwLock::new(HashMap::new())),
        full_size_cache: Arc::new(tokio::sync::Mutex::new(Default::default())),
        raw_jobs: Arc::new(std::sync::Mutex::new(Default::default())),
        stage_completed: Default::default(),
        staged_ops: Arc::new(RwLock::new(Vec::new())),
        meta_cache: Arc::new(RwLock::new(HashMap::new())),
        meta_extract_inflight: Arc::new(RwLock::new(HashMap::new())),
        phash_cache: Arc::new(RwLock::new(HashMap::new())),
        similar_jobs: Arc::new(RwLock::new(HashMap::new())),
        phash_warmup_running: Arc::new(std::sync::Mutex::new(false)),
        exif_overrides: Arc::new(RwLock::new(HashMap::new())),
        library: Arc::new(std::sync::RwLock::new(
            culling::Library::open(&photos_dir).await,
        )),
        reg_detect: Arc::new(RwLock::new(HashMap::new())),
        spots: Arc::new(RwLock::new(HashMap::new())),
        livery_watch: Arc::new(RwLock::new(HashMap::new())),
        livery_feed: Arc::new(RwLock::new(HashMap::new())),

        dir_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        last_scan: Arc::new(RwLock::new(photo_viewer::models::ScanStatus::default())),
    };

    // 尝试从磁盘加载持久化的 meta_cache（位于照片根目录下 .photo_viewer/meta.json）
    let cache_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::meta_cache(&pd)
    };
    let cache_load_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::preferred_existing(cache_file.clone(), cache_paths::legacy_meta_cache(&pd))
    };
    if cache_load_file.exists() {
        match tokio::fs::read_to_string(&cache_load_file).await {
            Ok(s) => {
                match serde_json::from_str::<HashMap<String, photo_viewer::models::CachedMeta>>(&s)
                {
                    Ok(map) => {
                        let mut cache_guard = state.meta_cache.write().await;
                        for (k, v) in map {
                            cache_guard.insert(k, v);
                        }
                        tracing::info!(
                            "Loaded meta_cache from {} ({} entries)",
                            cache_load_file.display(),
                            cache_guard.len()
                        );
                    }
                    Err(e) => tracing::warn!("Failed to parse meta cache: {}", e),
                }
            }
            Err(e) => tracing::warn!("Failed to read meta cache file: {}", e),
        }
    }

    // 感知哈希缓存（用于相似照片扫描，避免每次重算全量原图）
    let hash_cache_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::preferred_existing(
            cache_paths::hash_cache(&pd),
            cache_paths::legacy_hash_cache(&pd),
        )
    };
    if hash_cache_file.exists() {
        match tokio::fs::read_to_string(&hash_cache_file).await {
            Ok(s) => {
                match serde_json::from_str::<HashMap<String, photo_viewer::models::CachedHash>>(&s)
                {
                    Ok(map) => {
                        let mut guard = state.phash_cache.write().await;
                        *guard = map;
                        tracing::info!(
                            "Loaded hash cache from {} ({} entries)",
                            hash_cache_file.display(),
                            guard.len()
                        );
                    }
                    Err(e) => tracing::warn!("Failed to parse hash cache: {}", e),
                }
            }
            Err(e) => tracing::warn!("Failed to read hash cache file: {}", e),
        }
    }

    // 人工编辑后的 EXIF 覆盖值（位于照片根目录下 .photo_viewer/exif_overrides.json）
    let exif_override_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::exif_overrides(&pd)
    };
    let exif_override_load_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::preferred_existing(
            exif_override_file.clone(),
            cache_paths::legacy_exif_overrides(&pd),
        )
    };
    {
        let overrides = exif_edit::load_exif_overrides(&exif_override_load_file).await;
        if !overrides.is_empty() {
            let mut guard = state.exif_overrides.write().await;
            *guard = overrides;
            tracing::info!(
                "Loaded exif overrides from {} ({} entries)",
                exif_override_load_file.display(),
                guard.len()
            );
        }
    }

    // 机身文字识别出的机号（.photo_viewer/reg_detect.json）：只用来补文件名读不出的空缺
    let reg_detect_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::reg_detect(&pd)
    };
    {
        let detected = registration::load_detect(&reg_detect_file).await;
        if !detected.is_empty() {
            let mut guard = state.reg_detect.write().await;
            *guard = detected;
            tracing::info!(
                "Loaded reg detections from {} ({} entries)",
                reg_detect_file.display(),
                guard.len()
            );
        }
    }

    // 手写拍摄点档案（.photo_viewer/spots.json）：老照片没坐标，只能人自己补
    let spots_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::spots(&pd)
    };
    {
        let archive = spots::load_spots(&spots_file).await;
        if !archive.is_empty() {
            let mut guard = state.spots.write().await;
            *guard = archive;
            tracing::info!(
                "Loaded spot archive from {} ({} entries)",
                spots_file.display(),
                guard.len()
            );
        }
    }

    // 彩绘关注清单（.photo_viewer/watchlist.json）：数据源没标注的机号靠它认
    let watchlist_file = {
        let pd = state.photos_dir.read().await.clone();
        cache_paths::watchlist(&pd)
    };
    {
        let watched = livery::load_watchlist(&watchlist_file).await;
        if !watched.is_empty() {
            let mut guard = state.livery_watch.write().await;
            *guard = watched;
            tracing::info!(
                "Loaded livery watchlist from {} ({} entries)",
                watchlist_file.display(),
                guard.len()
            );
        }
    }

    // 后台周期性保存 meta_cache 到磁盘，避免丢失（每 60 秒，且原子写入）。
    // 清理失效条目用的 FS 扫描每 5 分钟才做一次：列表请求本身也在扫盘，
    // 两次扫描同时在网络盘上跑会把手机端首屏拖到几十秒（实测 3s → 30s）。
    // 扫描不完整（有错误/被截断）时不动缓存，避免把读不到的目录判成“文件已删除”。
    // 只读模式下不写盘：缓存只留在内存里，进程退出即丢弃。
    if !read_only {
        let meta_cache = state.meta_cache.clone();
        let photos_dir_for_flush = state.photos_dir.clone();
        tokio::spawn(async move {
            // 记录 (缓存文件, 内容)：切换照片目录后即使内容相同也要写到新库的缓存文件
            let mut last_saved: Option<(PathBuf, Vec<u8>)> = None;
            let mut last_prune_scan: Option<std::time::Instant> = None;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;

                // 1. 重新扫描 FS，获取当前实际存在的文件集合
                let need_prune = last_prune_scan
                    .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(300));
                if need_prune {
                    let current_photos_dir = photos_dir_for_flush.read().await.clone();
                    let outcome = tokio::task::spawn_blocking(move || {
                        photo_viewer::utils::collect_photo_entries(current_photos_dir, None)
                    })
                    .await
                    .unwrap_or_default();
                    if !outcome.errors.is_empty() {
                        tracing::warn!(
                            "periodic cache flush: scan skipped {} paths, entries kept",
                            outcome.errors.len()
                        );
                    }

                    // 2. 清除已不存在文件的缓存条目
                    if outcome.errors.is_empty() && !outcome.truncated {
                        let live: std::collections::HashSet<String> =
                            outcome.entries.into_iter().map(|e| e.subpath).collect();
                        let mut cache = meta_cache.write().await;
                        let before = cache.len();
                        cache.retain(|k, _| live.contains(k));
                        if cache.len() != before {
                            tracing::info!(
                                "periodic cache flush: dropped {} stale entries",
                                before - cache.len()
                            );
                        }
                    }
                    last_prune_scan = Some(std::time::Instant::now());
                }

                // 3. 拍快照并判断是否需要写盘。路径每次重新推导，
                //    运行时切换照片目录后不会再写回旧目录。
                let cache_path =
                    cache_paths::meta_cache(&photos_dir_for_flush.read().await.clone());
                let snapshot = {
                    let guard = meta_cache.read().await;
                    guard.clone()
                };

                let current = match serde_json::to_vec_pretty(&snapshot) {
                    Ok(buf) => buf,
                    Err(e) => {
                        tracing::warn!("Failed to serialize meta cache: {}", e);
                        continue;
                    }
                };

                if last_saved
                    .as_ref()
                    .is_some_and(|(path, bytes)| path == &cache_path && bytes == &current)
                {
                    continue;
                }

                match persist_meta_cache_atomic(&cache_path, &snapshot).await {
                    Ok(()) => {
                        last_saved = Some((cache_path, current));
                    }
                    Err(e) => {
                        tracing::warn!("Failed to persist meta cache: {}", e);
                    }
                }
            }
        });
    }

    state
}

fn configure_workspace_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(web::resource("/").route(web::get().to(handlers::serve_frontend)))
        .service(web::resource("/view").route(web::get().to(handlers::serve_frontend)))
        .service(web::resource("/view/{path:.*}").route(web::get().to(handlers::serve_frontend)))
        .service(web::resource("/assets/{path:.*}").route(web::get().to(handlers::serve_asset)))
        .service(
            web::resource("/api/admin/pick_folder").route(web::post().to(handlers::pick_folder)),
        )
        .service(
            web::resource("/api/admin/workspace")
                .route(web::post().to(handlers::remember_workspace)),
        )
        .service(web::resource("/api/config").route(web::get().to(handlers::app_config)))
        .service(
            web::resource("/api/cache/refresh").route(web::post().to(handlers::refresh_caches)),
        )
        .service(web::resource("/api/photos").route(web::get().to(handlers::list_photos)))
        .service(web::resource("/api/scan/status").route(web::get().to(handlers::scan_status)))
        .service(web::resource("/api/folders").route(web::get().to(handlers::list_folders)))
        .service(
            web::resource("/api/raw/cancel")
                .route(web::post().to(photo_viewer::full_size::cancel_raw)),
        )
        .service(web::resource("/api/cull").route(web::post().to(culling::update_cull)))
        .service(web::resource("/photos/{subpath:.*}").route(web::get().to(handlers::serve_photo)))
        .service(
            web::resource("/full/{subpath:.*}")
                .route(web::get().to(photo_viewer::full_size::serve_full_size)),
        )
        .service(
            web::resource("/preview/{subpath:.*}").route(web::get().to(handlers::serve_preview)),
        )
        .service(web::resource("/thumb/{subpath:.*}").route(web::get().to(handlers::serve_thumb)))
        .service(web::resource("/api/stage").route(web::post().to(file_ops::stage_op)))
        .service(web::resource("/api/stage/list").route(web::get().to(file_ops::list_stage)))
        .service(web::resource("/api/stage/clear").route(web::post().to(file_ops::clear_stage)))
        .service(web::resource("/api/stage/apply").route(web::post().to(file_ops::apply_reviewed)))
        .service(
            web::resource("/api/stage/remove/{id}").route(web::post().to(file_ops::remove_staged)),
        )
        .service(
            web::resource("/api/stage/progress").route(web::get().to(file_ops::stage_progress)),
        )
        .service(
            web::resource("/api/trash/image/{name}").route(web::get().to(file_ops::trash_image)),
        )
        .service(web::resource("/api/trash/list").route(web::get().to(file_ops::list_trash)))
        .service(web::resource("/api/hash/{subpath:.*}").route(web::get().to(hash::hash_file)))
        .service(web::resource("/api/compare").route(web::get().to(hash::compare_photos)))
        .service(web::resource("/api/similar").route(web::get().to(hash::find_similar_photos)))
        .service(
            web::resource("/api/similar/jobs").route(web::post().to(hash::start_similar_scan_job)),
        )
        .service(
            web::resource("/api/similar/jobs/{id}")
                .route(web::get().to(hash::get_similar_scan_job)),
        )
        .service(
            web::resource("/api/exif/lens/{subpath:.*}")
                .route(web::get().to(handlers::lens_model_for_photo)),
        )
        .service(web::resource("/api/exif/update").route(web::post().to(exif_edit::update_exif)))
        .service(web::resource("/api/reg/ocr").route(web::post().to(handlers::ocr_photo_reg)))
        .service(
            web::resource("/api/spots")
                .route(web::get().to(spots::list_spots))
                .route(web::post().to(spots::save_spot)),
        )
        .service(web::resource("/api/spots/delete").route(web::post().to(spots::delete_spot)))
        .service(web::resource("/api/spot/apply").route(web::post().to(spots::apply_spot)))
        .service(web::resource("/api/livery/feed").route(web::get().to(livery::feed)))
        .service(
            web::resource("/api/livery/watch")
                .route(web::get().to(livery::list_watchlist))
                .route(web::post().to(livery::add_watch)),
        )
        .service(
            web::resource("/api/livery/watch/delete").route(web::post().to(livery::remove_watch)),
        )
        .service(
            web::resource("/api/admin/allow_set_dir")
                .route(web::get().to(handlers::allow_runtime_dir_change)),
        )
        .service(
            web::resource("/api/admin/set_photos_dir")
                .route(web::post().to(handlers::set_photos_dir)),
        )
        .default_service(web::route().to(handlers::serve_spa));
}

#[actix_web::main]
async fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--decode-raw-worker")) {
        let result = std::env::args_os()
            .nth(2)
            .ok_or_else(|| "RAW path required".to_string())
            .and_then(|path| {
                photo_viewer::full_size::run_worker(
                    std::path::Path::new(&path),
                    std::env::args_os().nth(3).as_deref() == Some(std::ffi::OsStr::new("--camera")),
                )
            });
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    // ops/backup-state.sh 用它算出缓存目录，避免脚本自己复刻一遍命名规则
    if std::env::args().nth(1).as_deref() == Some("--print-state-dir") {
        println!(
            "{}",
            cache_paths::state_dir(&photos_dir_from_env()).display()
        );
        return;
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "photo_viewer=info".into()),
        )
        .init();

    photo_viewer::desktop::prepare().expect("Failed to initialize AeroFrame settings");
    let photos_dir = photos_dir_from_env();
    let port = std::env::var("PORT").unwrap_or_else(|_| {
        if photo_viewer::desktop::ENABLED {
            "0"
        } else {
            "3000"
        }
        .to_string()
    });
    let host = if photo_viewer::desktop::ENABLED {
        "127.0.0.1".to_string()
    } else {
        std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string())
    };
    let addr = format!("{}:{}", host, port);
    let tls_config_paths = match (
        std::env::var("HTTPS_CERT_PATH").ok(),
        std::env::var("HTTPS_KEY_PATH").ok(),
    ) {
        (Some(cert_path), Some(key_path)) => Some((cert_path, key_path)),
        (None, None) => None,
        _ => panic!("HTTPS_CERT_PATH and HTTPS_KEY_PATH must be set together"),
    };
    let use_https = tls_config_paths.is_some();
    let read_only = env_flag("READ_ONLY");

    let frontend_dir = handlers::resolve_frontend_dir();

    if !photos_dir.exists() {
        eprintln!(
            "⚠  Photos directory does not exist: {}",
            photos_dir.display()
        );
        eprintln!("   Mount your photo folder with -v /your/photos:/photos");
    }
    if !photo_viewer::desktop::ENABLED && !frontend_dir.join("index.html").exists() {
        tracing::warn!(
            "Frontend build not found in {} (set FRONTEND_DIR or build frontend/)",
            frontend_dir.display()
        );
    }

    tracing::info!("📷  Photo Viewer {}", env!("PHOTO_VIEWER_VERSION"));
    tracing::info!("    Photos → {}", photos_dir.display());
    tracing::info!("    Frontend → {}", frontend_dir.display());
    tracing::info!(
        "    Listening on {}://{}",
        if use_https { "https" } else { "http" },
        addr
    );
    tracing::info!("    Read-only mode → {}", read_only);

    let state = initialize_workspace(photos_dir, read_only, "finished").await;
    let culling_dir = std::env::var_os("CULLING_PHOTOS_DIR")
        .map(PathBuf::from)
        .or_else(|| photo_viewer::desktop::saved_library_for("culling"))
        .unwrap_or_else(|| photo_viewer::desktop::empty_library("culling"));
    tracing::info!("    Culling photos → {}", culling_dir.display());
    let culling_state = initialize_workspace(culling_dir, read_only, "culling").await;
    let state_data = web::Data::new(state.clone());
    let culling_data = web::Data::new(culling_state.clone());
    let frontend_data = web::Data::new(handlers::FrontendConfig {
        dir: frontend_dir.clone(),
    });

    let app_factory = {
        let state_data = state_data.clone();
        let culling_data = culling_data.clone();
        let frontend_data = frontend_data.clone();
        move || {
            App::new()
                .wrap_fn(|req, srv| {
                    let allowed = !photo_viewer::desktop::ENABLED
                        || photo_viewer::desktop::request_allowed(req.request());
                    let future = srv.call(req);
                    async move {
                        if !allowed {
                            return Err(actix_web::error::ErrorForbidden(
                                "local application access required",
                            ));
                        }
                        future.await
                    }
                })
                // 局域网/手机端的瓶颈是带宽：JSON 列表和 JS bundle 压缩后小一个数量级。
                // 中间件按 content-type 自动跳过 image/*（JPEG/PNG 已自带压缩）。
                .wrap(Compress::default())
                .app_data(state_data.clone())
                .app_data(frontend_data.clone())
                .service(
                    web::scope("/finished")
                        .app_data(state_data.clone())
                        .configure(configure_workspace_routes),
                )
                .service(
                    web::scope("/culling")
                        .app_data(culling_data.clone())
                        .configure(configure_workspace_routes),
                )
                .configure(configure_workspace_routes)
        }
    };

    let server = HttpServer::new(app_factory)
        .disable_signals()
        .shutdown_timeout(10);
    let server = if use_https {
        let (cert_path, key_path) = tls_config_paths.expect("TLS paths checked above");
        let tls_config = load_tls_config(&cert_path, &key_path)
            .expect("Failed to load HTTPS certificate or key");
        server
            .bind_rustls_0_23(addr.as_str(), tls_config)
            .expect("Failed to bind")
    } else {
        server.bind(addr.as_str()).expect("Failed to bind")
    };
    if photo_viewer::desktop::ENABLED {
        let url = format!(
            "{}://{}",
            if use_https { "https" } else { "http" },
            server.addrs()[0]
        );
        println!("AeroFrame: {url}");
        if !std::env::args().any(|a| a == "--no-browser") {
            if let Err(error) = photo_viewer::desktop::open_browser(&url) {
                tracing::warn!("Open {url} in your browser: {error}");
            }
        }
    }
    let server = server.run();
    let handle = server.handle();

    // 优雅退出时执行最后一次落盘
    let shutdown_states = [state, culling_state];
    actix_web::rt::spawn(async move {
        wait_for_shutdown_signal().await;
        if !read_only {
            for state in shutdown_states {
                flush_caches_on_shutdown(state.photos_dir, state.meta_cache, state.exif_overrides)
                    .await;
            }
        }
        handle.stop(true).await;
    });

    if let Err(e) = server.await {
        tracing::error!("Server error: {}", e);
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    use actix_web::{http::StatusCode, test};

    #[actix_web::test]
    async fn shared_library_keeps_tags_across_queues_and_reopen() {
        let dir = std::env::temp_dir().join(format!("shared-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for file in ["a.jpg", "b.jpg"] {
            std::fs::write(dir.join(file), b"test").unwrap();
        }
        let a = web::Data::new(initialize_workspace(dir.clone(), false, "culling").await);
        let b = web::Data::new(initialize_workspace(dir.join("."), false, "finished").await);
        assert!(Arc::ptr_eq(&a.library(), &b.library()));
        let response = culling::update_cull(
            a.clone(),
            web::Json(culling::CullUpdateRequest {
                src: "a.jpg".into(),
                rating: Some(5),
                keep: Some(true),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        for (src, dst) in [("b.jpg", "c.jpg"), ("a.jpg", "d.jpg")] {
            let body = serde_json::json!({"kind":"rename","src":src,"dst":dst}).to_string();
            assert_eq!(
                file_ops::stage_op(b.clone(), body.into()).await.status(),
                StatusCode::CREATED
            );
            assert!(a.staged_ops.read().await.is_empty());
            assert_eq!(
                file_ops::apply_stage(b.clone()).await.status(),
                StatusCode::OK
            );
            let key = if src == "a.jpg" { "d.jpg" } else { "a.jpg" };
            let tags = culling::load_cull_tags(&cache_paths::cull_tags(&dir))
                .await
                .unwrap();
            assert_eq!(
                tags[key],
                photo_viewer::CullTag {
                    rating: 5,
                    keep: true
                }
            );
            assert_eq!(*a.library().tags.read().await, tags);
        }
        let old = Arc::downgrade(&a.library());
        drop(a);
        drop(b);
        assert!(old.upgrade().is_none());
        assert!(culling::Library::open(&dir).await.tags.read().await["d.jpg"].keep);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[actix_web::test]
    async fn workspace_routes_isolate_libraries_and_pending_operations() {
        let root =
            std::env::temp_dir().join(format!("aeroframe-workspaces-{}", uuid::Uuid::new_v4()));
        let finished_dir = root.join("finished");
        let culling_dir = root.join("culling");
        std::fs::create_dir_all(&finished_dir).unwrap();
        std::fs::create_dir_all(&culling_dir).unwrap();
        std::fs::write(finished_dir.join("final.jpg"), b"photo").unwrap();
        std::fs::write(culling_dir.join("raw.CR3"), b"photo").unwrap();
        let finished = web::Data::new(initialize_workspace(finished_dir, false, "finished").await);
        let culling = web::Data::new(initialize_workspace(culling_dir, false, "culling").await);
        let app = test::init_service(
            App::new()
                .app_data(finished.clone())
                .app_data(web::Data::new(handlers::FrontendConfig {
                    dir: handlers::resolve_frontend_dir(),
                }))
                .service(
                    web::scope("/finished")
                        .app_data(finished.clone())
                        .configure(configure_workspace_routes),
                )
                .service(
                    web::scope("/culling")
                        .app_data(culling.clone())
                        .configure(configure_workspace_routes),
                )
                .configure(configure_workspace_routes),
        )
        .await;
        for (workspace, expected) in [("finished", "final.jpg"), ("culling", "raw.CR3")] {
            let response: Vec<serde_json::Value> = test::call_and_read_body_json(
                &app,
                test::TestRequest::get()
                    .uri(&format!("/{workspace}/api/photos"))
                    .to_request(),
            )
            .await;
            assert_eq!(response.len(), 1);
            assert_eq!(response[0]["filename"], expected);
        }
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri("/culling/api/stage")
                .set_json(serde_json::json!({"kind":"delete", "src":"raw.CR3"}))
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(finished.staged_ops.read().await.len(), 0);
        assert_eq!(culling.staged_ops.read().await.len(), 1);
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri("/culling/api/missing")
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(root).unwrap();
    }
}
