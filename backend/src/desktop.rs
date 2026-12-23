use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const ENABLED: bool = cfg!(feature = "standalone");
#[cfg(feature = "standalone")]
include!(concat!(env!("OUT_DIR"), "/frontend_assets.rs"));
#[cfg(not(feature = "standalone"))]
pub fn asset(_: &str) -> Option<&'static [u8]> {
    None
}

pub fn data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("AEROFRAME_DATA_DIR") {
        return PathBuf::from(path);
    }
    #[cfg(target_os = "windows")]
    let root = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let root =
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")));
    root.unwrap_or_else(std::env::temp_dir).join("AeroFrame")
}

pub fn token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

fn persist_setting(name: &str, value: &impl serde::Serialize) -> std::io::Result<()> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    let tmp = dir.join(format!("setting-{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&tmp, bytes)?;
    let result = std::fs::rename(&tmp, dir.join(name));
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

fn library_setting(workspace: &str) -> &'static str {
    if workspace == "culling" {
        "culling-library.json"
    } else {
        "library.json"
    }
}

pub fn remember(path: &Path) -> std::io::Result<()> {
    remember_for("finished", path)
}
pub fn remember_for(workspace: &str, path: &Path) -> std::io::Result<()> {
    persist_setting(library_setting(workspace), &path)
}

pub fn saved_library() -> Option<PathBuf> {
    saved_library_for("finished")
}
pub fn saved_library_for(workspace: &str) -> Option<PathBuf> {
    let path: PathBuf =
        serde_json::from_slice(&std::fs::read(data_dir().join(library_setting(workspace))).ok()?)
            .ok()?;
    path.is_dir().then_some(path)
}

pub fn empty_library(workspace: &str) -> PathBuf {
    data_dir().join(if workspace == "culling" {
        "empty-culling-library"
    } else {
        "empty-library"
    })
}

pub fn remember_workspace(workspace: &str) -> std::io::Result<()> {
    persist_setting("workspace.json", &workspace)
}
pub fn saved_workspace() -> &'static str {
    let saved = std::fs::read(data_dir().join("workspace.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<String>(&bytes).ok());
    if saved.as_deref() == Some("culling") {
        "culling"
    } else {
        "finished"
    }
}

pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    #[cfg(all(feature = "standalone", target_os = "macos"))]
    {
        let out = std::process::Command::new("osascript").args(["-e", "try\nPOSIX path of (choose folder with prompt \"选择 AeroFrame 照片目录\")\non error number -128\nreturn \"\"\nend try"]).output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).to_string());
        }
        let path = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
        return Ok(
            (!path.trim().is_empty()).then(|| PathBuf::from(path.trim_end_matches(['\r', '\n'])))
        );
    }
    #[cfg(all(
        feature = "standalone",
        any(target_os = "windows", target_os = "linux")
    ))]
    {
        return std::panic::catch_unwind(|| {
            rfd::FileDialog::new()
                .set_title("选择 AeroFrame 照片目录")
                .pick_folder()
        })
        .map_err(|_| {
            "System directory picker unavailable; enter a directory path instead".to_string()
        });
    }
    #[allow(unreachable_code)]
    Err("Native directory picker is available in standalone builds".into())
}

pub fn prepare() -> std::io::Result<()> {
    if !ENABLED {
        return Ok(());
    }
    std::fs::create_dir_all(data_dir())?;
    if std::env::var_os("PHOTO_VIEWER_CACHE_DIR").is_none() {
        std::env::set_var("PHOTO_VIEWER_CACHE_DIR", data_dir().join("state"));
    }
    if std::env::var_os("PHOTOS_DIR").is_none() {
        let path = saved_library().or_else(|| {
            if std::env::args().any(|a| a == "--no-browser") {
                return None;
            }
            match pick_folder() {
                Ok(path) => path,
                Err(error) => {
                    eprintln!("{error}");
                    None
                }
            }
        });
        let path = path.unwrap_or_else(|| data_dir().join("empty-library"));
        std::fs::create_dir_all(&path)?;
        remember(&path)?;
        std::env::set_var("PHOTOS_DIR", path);
    }
    Ok(())
}

pub fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let child = std::process::Command::new("open").arg(url).spawn()?;
    #[cfg(target_os = "windows")]
    let child = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn()?;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let child = std::process::Command::new("xdg-open").arg(url).spawn()?;
    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });
    Ok(())
}

pub fn request_allowed(req: &actix_web::HttpRequest) -> bool {
    let Some(host) = req.headers().get("host").and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let Some(port) = host
        .strip_prefix("127.0.0.1:")
        .and_then(|p| p.parse::<u16>().ok())
    else {
        return false;
    };
    if req.app_config().local_addr().port() != port {
        return false;
    }
    let safe = matches!(
        *req.method(),
        actix_web::http::Method::GET | actix_web::http::Method::HEAD
    );
    safe || req
        .headers()
        .get("x-aeroframe-token")
        .and_then(|v| v.to_str().ok())
        == Some(token())
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::test::TestRequest;
    #[test]
    fn local_requests_require_expected_host_and_write_token() {
        let request = TestRequest::get().to_http_request();
        let host = format!("127.0.0.1:{}", request.app_config().local_addr().port());
        assert!(!request_allowed(&request));
        assert!(request_allowed(
            &TestRequest::get()
                .insert_header(("Host", host.clone()))
                .to_http_request()
        ));
        assert!(!request_allowed(
            &TestRequest::post()
                .insert_header(("Host", host.clone()))
                .to_http_request()
        ));
        assert!(request_allowed(
            &TestRequest::post()
                .insert_header(("Host", host.clone()))
                .insert_header(("X-AeroFrame-Token", token()))
                .to_http_request()
        ));
        assert!(!request_allowed(
            &TestRequest::post()
                .insert_header(("Host", "attacker.invalid"))
                .insert_header(("X-AeroFrame-Token", token()))
                .to_http_request()
        ));
        assert!(!request_allowed(
            &TestRequest::get()
                .insert_header(("Host", "attacker.invalid"))
                .insert_header(("X-Forwarded-Host", host))
                .to_http_request()
        ));
    }
    #[cfg(feature = "standalone")]
    #[test]
    fn embedded_frontend_contains_entry_and_disallows_arbitrary_files() {
        assert!(asset("index.html").unwrap().starts_with(b"<!DOCTYPE html>"));
        assert!(asset("../Cargo.toml").is_none());
    }
}
