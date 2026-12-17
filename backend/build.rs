use std::{env, process::Command};

fn main() {
    embed_frontend();
    embed_windows_icon();
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads");
    println!("cargo:rerun-if-env-changed=PHOTO_VIEWER_VERSION");
    println!("cargo:rerun-if-env-changed=PHOTO_VIEWER_VERSION_SOURCE");

    if let Ok(p) = env::var("DEFAULT_PHOTOS_DIR") {
        println!("cargo:rustc-env=DEFAULT_PHOTOS_DIR={}", p);
    }

    let (version, source) = build_version();
    println!("cargo:rustc-env=PHOTO_VIEWER_VERSION={}", version);
    println!("cargo:rustc-env=PHOTO_VIEWER_VERSION_SOURCE={}", source);
}

fn embed_windows_icon() {
    if env::var_os("CARGO_FEATURE_STANDALONE").is_none()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
    {
        return;
    }
    let icon = std::path::PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../ops/icons/AeroFrame.ico").canonicalize().unwrap();
    println!("cargo:rerun-if-changed={}", icon.display());
    let out = std::path::PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc = out.join("aeroframe.rc");
    let res = out.join("aeroframe.res");
    std::fs::write(&rc, format!("#pragma code_page(65001)\n1 ICON \"{}\"\n", icon.to_string_lossy().replace('\\', "/"))).unwrap();
    let status = Command::new("rc.exe").arg("/nologo").arg("/fo").arg(&res).arg(&rc)
        .status().expect("Windows standalone builds require the Windows SDK resource compiler (rc.exe)");
    assert!(status.success(), "Compiling AeroFrame Windows icon failed");
    println!("cargo:rustc-link-arg-bin=photo-viewer={}", res.display());
}

fn build_version() -> (String, String) {
    if let Ok(version) = env::var("PHOTO_VIEWER_VERSION") {
        let version = version.trim();
        if !version.is_empty() {
            return (version.to_string(), version_source("ghcr"));
        }
    }

    let timestamp = build_timestamp().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let version = match git_short_sha() {
        Some(sha) => format!("local-{timestamp}+{sha}"),
        None => format!("local-{timestamp}"),
    };
    (version, version_source("local"))
}

fn version_source(default: &str) -> String {
    match env::var("PHOTO_VIEWER_VERSION_SOURCE") {
        Ok(source) => {
            let source = source.trim();
            if source.is_empty() {
                default.to_string()
            } else {
                source.to_string()
            }
        }
        Err(_) => default.to_string(),
    }
}

fn build_timestamp() -> Option<String> {
    let output = Command::new("date").arg("+%Y%m%d-%H%M%S").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let timestamp = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if timestamp.is_empty() {
        None
    } else {
        Some(timestamp)
    }
}

fn git_short_sha() -> Option<String> {
    let output = Command::new("git")
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let sha = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if sha.is_empty() {
        None
    } else {
        Some(sha)
    }
}

fn embed_frontend() {
    if env::var_os("CARGO_FEATURE_STANDALONE").is_none() {
        return;
    }
    let root =
        std::path::PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../frontend/dist");
    assert!(
        root.join("index.html").is_file(),
        "Run npm --prefix frontend run build before building standalone"
    );
    fn collect(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, files);
            } else {
                files.push(path);
            }
        }
    }
    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    println!("cargo:rerun-if-changed={}", root.display());
    let mut source =
        String::from("pub fn asset(path: &str) -> Option<&'static [u8]> { match path {\n");
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        let abs = path.canonicalize().unwrap();
        source.push_str(&format!(
            "{:?} => Some(include_bytes!({:?})),\n",
            rel,
            abs.to_str().unwrap()
        ));
    }
    source.push_str("_ => None, }}");
    std::fs::write(
        std::path::PathBuf::from(env::var("OUT_DIR").unwrap()).join("frontend_assets.rs"),
        source,
    )
    .unwrap();
}
