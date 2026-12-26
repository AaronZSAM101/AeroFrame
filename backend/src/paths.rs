//! 用户输入路径的边界检查。
//!
//! 这里不把 `canonicalize` 当前置条件：它只跟随链接给出最终位置，既分不清中间某个
//! 组件是不是符号链接，也无法阻止检查与读取之间的替换。实际策略是：
//! 1. 只接受纯普通组件的相对路径，拒绝 `..`、根路径；
//! 2. 拒绝访问 `.photo_viewer`、`.trash`、`@*` 这些保留目录，以及 macOS/SMB 上的
//!    `._*` AppleDouble 元数据文件与卷级元数据目录；
//! 3. 逐级 `symlink_metadata`，路径里出现任何符号链接即拒绝；
//! 4. 末端必须是普通文件（不打开 FIFO/设备，避免读请求被挂住）；
//! 5. 再 canonicalize 已存在的父目录，确认仍在照片库根内（覆盖根目录自身是链接、
//!    或挂载点把父目录换掉的情况）。
//!
//! 这不是内核级 `openat2(RESOLVE_BENEATH)`：本地写者仍可在最后一步替换目录。
//! 能写照片库的人本来就能直接读这些文件，所以边界定在“不跟随应用数据里的符号链接”。

use std::path::{Component, Path, PathBuf};

use tokio::fs;

use crate::cache_paths;

pub const TRASH_DIR_NAME: &str = ".trash";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    /// 语法上不接受（400）
    Invalid,
    /// 指向保留目录或符号链接（403）
    Denied,
    /// 文件/目录不存在，或末端不是普通文件（404）
    NotFound,
}

/// 各平台 / 文件系统 / 图库软件自动生成的隐藏名字（全小写，精确匹配）。
///
/// 只收确证由系统或软件生成的名字，不按「点开头 = 隐藏」一刀切，避免误杀用户照片。
/// 扫描器按扩展名收文件，所以这里既挡「带图片后缀的元数据文件」，也挡「缩略图缓存
/// 目录」——后者里的 `.jpg` 是真实 JPEG 字节，混进图库就是一批看起来正常的假照片
/// （群晖 `@eaDir/<原名>/SYNOPHOTO_THUMB_*.jpg`、QNAP `@__thumb/*.jpg` 尤其典型）。
const METADATA_NAMES: &[&str] = &[
    // macOS / AFP / SMB：Finder、Spotlight、Time Machine 与卷级元数据
    ".ds_store", ".localized", ".appledouble", "__macosx", ".appledb", ".appledesktop",
    ".documentrevisions-v100", ".fseventsd", ".spotlight-v100", ".temporaryitems",
    ".trashes", ".volumeicon.icns", ".apdisk", ".lsoverride", ".hotfiles.btree", ".vol",
    ".file", ".fbcindex", ".fbcsemaphorefile", ".fbclockfolder",
    ".com.apple.timemachine.donotpresent", ".com.apple.timemachine.supported",
    ".pkinstallsandboxmanager", ".pkinstallsandboxmanager-systemsoftware",
    "network trash folder", "temporary items",
    // Windows：缩略图缓存、文件夹配置、卷回收站与系统卷信息
    "thumbs.db", "ehthumbs.db", "ehthumbs_vista.db", "desktop.ini",
    "$recycle.bin", "system volume information",
    // Linux / freedesktop：KDE 目录配置、缩略图缓存、fsck 恢复目录
    ".directory", ".thumbnails", "lost+found",
    // NAS：群晖回收站、QNAP 系统隐藏目录（HBS 3 的排除列表）
    "#recycle", ".streams", ".@upload_cache", ".@__qini",
    // 云同步 / 照片软件：Dropbox、Android、Adobe Bridge、Picasa
    ".dropbox", ".dropbox.cache", ".dropbox.attr", ".nomedia",
    ".bridgecache", ".bridgecachet", ".bridgelabelsandratings", ".picasa.ini",
];

/// 系统生成的元数据名字：扫描器与读写接口共用，命中即不当作照片。
///
/// `._<原名>` 是 AppleDouble 资源分叉文件，在网络盘、NAS 和解压后的 `__MACOSX` 里
/// 常与照片并列出现，连扩展名都和原片一致（例如 `._IMG_1234.JPG`）。只按扩展名
/// 判断会把它们当成真照片，而它们又解不出图像，于是画廊里多出一批假照片。
/// 这套规则同时覆盖其他文件系统的同类产物（见 `METADATA_NAMES` 与下面的模式判断）。
pub fn is_metadata_component(name: &str) -> bool {
    // 大小写折叠：Windows / SMB 共享上会出现 `.DS_Store` 之外的大小写变体
    let folded = name.to_ascii_lowercase();
    let name = folded.as_str();

    // macOS AppleDouble 资源分叉：扩展名与原片完全相同，是最主要的一类假照片
    if name.starts_with("._") || METADATA_NAMES.contains(&name) {
        return true;
    }
    // macOS 自定义文件夹图标：名字实际是 `Icon\r`（回车符），Finder 中隐藏
    if name.strip_suffix('\r') == Some("icon") {
        return true;
    }
    // QNAP 缩略图缓存：@__thumb / @thumbnail 有 `.@__thumb`、`01.@__thumbnail`、
    // `*.@__thumb` 等变体；纯 `@` 开头已由 is_reserved_component 的 `@*` 覆盖
    if name.contains("@__thumb") || name.contains("@thumbnail") || name.starts_with(".@") {
        return true;
    }
    // 群晖 Photo Station 的缩略图/预览是真 JPEG，被单独拷到照片根时也要排除
    if name.starts_with("synophoto_") {
        return true;
    }
    // freedesktop 回收站 `.Trash-<uid>`、macOS 卷标签、QNAP 上传临时项
    if name.starts_with(".trash-")
        || name.starts_with(".disk_label")
        || name.starts_with(".wfm_upload")
        || name.contains("_qtmp_")
    {
        return true;
    }
    // iCloud Drive 仅在线文件的占位符：`.<原名>.icloud`，内容只是 plist
    name.ends_with(".icloud")
}

/// 扫描器与读写接口共用的保留名字规则（应用保留目录 + 系统元数据）。
pub fn is_reserved_component(name: &str) -> bool {
    let folded;
    let name = if cfg!(windows) { folded = name.to_ascii_lowercase(); folded.as_str() } else { name };
    is_metadata_component(name)
        || name == cache_paths::STATE_DIR_NAME
        || name.starts_with(".photo_viewer_")
        || name == TRASH_DIR_NAME
        || name.starts_with('@')
}

/// 用户可寻址的相对路径：全部是普通组件，且不触碰保留目录。
pub fn is_user_rel_path(p: &str) -> bool {
    if p.is_empty() || (cfg!(windows) && p.contains('\\')) {
        return false;
    }
    let mut has_component = false;
    for component in Path::new(p).components() {
        match component {
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                if cfg!(windows) && (name.contains(':') || name.ends_with(['.', ' '])) { return false; }
                if is_reserved_component(&name) {
                    return false;
                }
                has_component = true;
            }
            _ => return false,
        }
    }
    has_component
}

/// 回收站里的名字：只允许 `.trash/<单层名字>`，且不能是隐藏文件（含 manifest）。
pub fn trash_name_from_src(src: &str) -> Option<&str> {
    let mut components = Path::new(src).components();
    match components.next() {
        Some(Component::Normal(dir)) if dir == TRASH_DIR_NAME => {}
        _ => return None,
    }
    let name = match components.next() {
        Some(Component::Normal(name)) => name.to_str()?,
        _ => return None,
    };
    if components.next().is_some() || name.is_empty() || name.starts_with('.') {
        return None;
    }
    Some(name)
}

fn map_io_error(error: &std::io::Error) -> PathError {
    match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => PathError::NotFound,
        _ => PathError::Denied,
    }
}

async fn canonical_root(root: &Path) -> Result<PathBuf, PathError> {
    fs::canonicalize(root).await.map_err(|e| map_io_error(&e))
}

async fn canonical_parent_within(root: &Path, parent: &Path) -> Result<(), PathError> {
    let root = canonical_root(root).await?;
    let parent = fs::canonicalize(parent).await.map_err(|e| map_io_error(&e))?;
    if parent.starts_with(&root) {
        Ok(())
    } else {
        Err(PathError::Denied)
    }
}

/// 把用户路径解析为照片库内的真实文件路径。只读接口与写操作共用同一套规则。
pub async fn resolve_user_file(root: &Path, rel: &str) -> Result<PathBuf, PathError> {
    if !is_user_rel_path(rel) {
        return Err(PathError::Invalid);
    }

    let components: Vec<&str> = rel.split('/').collect();
    let (name_last, parents) = components
        .split_last()
        .ok_or(PathError::Invalid)?;

    let mut current = root.to_path_buf();
    for component in parents {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)
            .await
            .map_err(|e| map_io_error(&e))?;
        if metadata.file_type().is_symlink() {
            return Err(PathError::Denied);
        }
        if !metadata.is_dir() {
            return Err(PathError::NotFound);
        }
    }

    current.push(name_last);
    let metadata = fs::symlink_metadata(&current)
        .await
        .map_err(|e| map_io_error(&e))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(PathError::Denied);
    }

    if let Some(parent) = current.parent() {
        canonical_parent_within(root, parent).await?;
    }
    Ok(current)
}

/// 写目标的父目录检查：允许最后几层目录还不存在（执行时创建），但已存在的部分
/// 必须是真实目录，且 canonicalize 后仍在照片库根内。
pub async fn validate_destination(root: &Path, rel: &str) -> Result<(), PathError> {
    if !is_user_rel_path(rel) {
        return Err(PathError::Invalid);
    }

    let components: Vec<&str> = rel.split('/').collect();
    let Some((_name, parents)) = components.split_last() else {
        return Err(PathError::Invalid);
    };

    let mut current = root.to_path_buf();
    for component in parents {
        current.push(component);
        match fs::symlink_metadata(&current).await {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(PathError::Denied);
                }
                if !metadata.is_dir() {
                    return Err(PathError::NotFound);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // 这一层会被 create_dir_all 新建；更深的组件不可能已经存在
                return Ok(());
            }
            Err(e) => return Err(map_io_error(&e)),
        }
    }

    canonical_parent_within(root, &current).await
}

/// 回收站文件：名字必须是单层普通名字，文件必须是普通文件（不跟随链接）。
pub async fn resolve_trash_file(trash_dir: &Path, src: &str) -> Result<PathBuf, PathError> {
    let name = trash_name_from_src(src).ok_or(PathError::Invalid)?;
    let path = trash_dir.join(name);
    let metadata = fs::symlink_metadata(&path)
        .await
        .map_err(|e| map_io_error(&e))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(PathError::Denied);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, remove_dir_all, write};
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use uuid::Uuid;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("photo-viewer-paths-{}", Uuid::new_v4().simple()));
            create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = remove_dir_all(&self.0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_reject_aliases_and_alternate_streams() {
        for path in ["Album/.PHOTO_VIEWER/meta.json", "Album/.TrAsH/x", "Album/photo.jpg:stream", "Album./photo.jpg", "Album /photo.jpg"] {
            assert!(!is_user_rel_path(path), "{path}");
        }
    }

    #[test]
    fn user_paths_reject_reserved_and_escaping_forms() {
        assert!(is_user_rel_path("Alpha/a.jpg"));
        assert!(is_user_rel_path("A/B/c.jpg"));

        assert!(!is_user_rel_path(""));
        assert!(!is_user_rel_path("/etc/passwd"));
        assert!(!is_user_rel_path("../outside.jpg"));
        assert!(!is_user_rel_path("Alpha/../Beta/a.jpg"));
        assert!(!is_user_rel_path(".photo_viewer/meta.json"));
        assert!(!is_user_rel_path("Alpha/.photo_viewer/meta.json"));
        assert!(!is_user_rel_path(".trash/0123456789abcdef0123456789abcdef"));
        assert!(!is_user_rel_path("@eaDir/thumb.jpg"));
    }

    #[test]
    fn macos_metadata_names_are_reserved_everywhere() {
        for name in [
            "._IMG_1234.JPG",
            "._hidden",
            "__MACOSX",
            ".AppleDouble",
            ".DS_Store",
            ".apdisk",
        ] {
            assert!(is_metadata_component(name), "{name}");
            assert!(is_reserved_component(name), "{name}");
            assert!(!is_user_rel_path(name), "{name}");
            assert!(!is_user_rel_path(&format!("Album/{name}")), "{name}");
            assert!(!is_user_rel_path(&format!("Album/{name}/x.jpg")), "{name}");
        }
        assert!(!is_metadata_component("IMG_1234.JPG"));
        assert!(is_user_rel_path("Album/IMG_1234.JPG"));
    }

    #[test]
    fn metadata_names_cover_other_filesystems_and_nas_caches() {
        let names = [
            // macOS / AFP
            "._IMG_1234.JPG", ".DS_Store", "__MACOSX", ".AppleDouble", ".Spotlight-V100",
            ".fseventsd", ".Trashes", ".apdisk", ".LSOverride", "Icon\r",
            // Windows
            "Thumbs.db", "ehthumbs_vista.db", "desktop.ini", "$RECYCLE.BIN",
            "System Volume Information",
            // Linux / freedesktop
            ".directory", ".thumbnails", "lost+found", ".Trash-1000",
            // 群晖（@eaDir 本身已由 @* 覆盖）与 QNAP 缩略图缓存
            "#recycle", "SYNOPHOTO_THUMB_XL.jpg", ".@__thumb", "@__thumb",
            "01.@__thumbnail", ".@__qini", ".@upload_cache", ".streams",
            // 云同步 / 照片软件
            ".dropbox.cache", ".nomedia", ".BridgeCache", ".picasa.ini",
            ".IMG_1234.JPG.icloud",
        ];
        for name in names {
            assert!(is_metadata_component(name), "{name}");
            assert!(is_reserved_component(name), "{name}");
            assert!(!is_user_rel_path(&format!("Album/{name}")), "{name}");
        }
    }

    #[test]
    fn ordinary_names_are_not_treated_as_metadata() {
        // 不按「点开头 = 隐藏」一刀切，也不按常见缩略图尺寸前缀猜测
        for name in [
            "IMG_1234.JPG", "DSC_0001.NEF", "Photo 2026.jpg", ".hidden.jpg",
            "default2026-01-30 21.52.27.jpg", "s1002026-01-30 21.52.27.jpg",
        ] {
            assert!(!is_metadata_component(name), "{name}");
            assert!(!is_reserved_component(name), "{name}");
            assert!(is_user_rel_path(&format!("Album/{name}")), "{name}");
        }
    }

    #[tokio::test]
    async fn legacy_state_files_are_not_user_addressable() {
        let tmp = TempDir::new();
        for name in [".photo_viewer_meta.json", ".photo_viewer_hash_cache.json", ".photo_viewer_exif_overrides.json"] {
            write(tmp.0.join(name), "private state").unwrap();
            assert!(!is_user_rel_path(name));
            assert_eq!(resolve_user_file(&tmp.0, name).await, Err(PathError::Invalid));
            assert_eq!(validate_destination(&tmp.0, name).await, Err(PathError::Invalid));
        }
    }

    #[test]
    fn trash_names_must_be_one_plain_component() {
        let hex = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            trash_name_from_src(&format!(".trash/{hex}")),
            Some(hex)
        );
        assert_eq!(trash_name_from_src(".trash/.manifest.json"), None);
        assert_eq!(trash_name_from_src(".trash/a/b"), None);
        assert_eq!(trash_name_from_src(&format!("Photos/{hex}")), None);
        assert_eq!(trash_name_from_src(&format!("{hex}")), None);
    }

    #[tokio::test]
    async fn resolve_accepts_a_regular_nested_file() {
        let tmp = TempDir::new();
        create_dir_all(tmp.0.join("Alpha")).unwrap();
        write(tmp.0.join("Alpha/a.jpg"), "a").unwrap();

        let path = resolve_user_file(&tmp.0, "Alpha/a.jpg").await.unwrap();
        assert_eq!(path, tmp.0.join("Alpha/a.jpg"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn resolve_refuses_symlinked_files_and_directories() {
        let tmp = TempDir::new();
        let outside = TempDir::new();
        write(outside.0.join("secret.jpg"), "secret").unwrap();
        symlink(outside.0.join("secret.jpg"), tmp.0.join("link.jpg")).unwrap();
        symlink(&outside.0, tmp.0.join("linkdir")).unwrap();

        assert_eq!(
            resolve_user_file(&tmp.0, "link.jpg").await.unwrap_err(),
            PathError::Denied
        );
        assert_eq!(
            resolve_user_file(&tmp.0, "linkdir/secret.jpg")
                .await
                .unwrap_err(),
            PathError::Denied
        );
    }

    #[tokio::test]
    async fn resolve_refuses_directories_and_missing_files() {
        let tmp = TempDir::new();
        create_dir_all(tmp.0.join("Alpha")).unwrap();

        assert_eq!(
            resolve_user_file(&tmp.0, "Alpha").await.unwrap_err(),
            PathError::Denied
        );
        assert_eq!(
            resolve_user_file(&tmp.0, "Alpha/gone.jpg").await.unwrap_err(),
            PathError::NotFound
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn missing_parents_are_fine_for_destinations_but_symlinks_are_not() {
        let tmp = TempDir::new();
        let outside = TempDir::new();
        symlink(&outside.0, tmp.0.join("linkdir")).unwrap();

        assert!(validate_destination(&tmp.0, "Alpha/Beta/new.jpg").await.is_ok());
        assert_eq!(
            validate_destination(&tmp.0, "linkdir/new.jpg").await.unwrap_err(),
            PathError::Denied
        );
        assert_eq!(
            validate_destination(&tmp.0, "../new.jpg").await.unwrap_err(),
            PathError::Invalid
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn trash_resolution_only_accepts_regular_files() {
        let tmp = TempDir::new();
        let trash = tmp.0.join(".trash");
        create_dir_all(&trash).unwrap();
        let hex = "0123456789abcdef0123456789abcdef";
        write(trash.join(hex), "bytes").unwrap();
        symlink(tmp.0.join("target"), trash.join("symlinked")).unwrap();

        assert!(resolve_trash_file(&trash, &format!(".trash/{hex}"))
            .await
            .is_ok());
        assert_eq!(
            resolve_trash_file(&trash, ".trash/symlinked")
                .await
                .unwrap_err(),
            PathError::Denied
        );
        assert_eq!(
            resolve_trash_file(&trash, ".trash/symlinked/../../x")
                .await
                .unwrap_err(),
            PathError::Invalid
        );
    }
}
