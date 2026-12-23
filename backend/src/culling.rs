//! 筛图标签：每张照片的星级（0-5）和「保留」标记。
//!
//! 标签存在当前照片库的 state 目录下，和 exif_overrides 同级（`cull_tags.json`）。
//! 原始文件与 EXIF 都不改；切库时只保留新库的标签。

use actix_web::{web, HttpResponse};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, LazyLock, Weak},
};
use tokio::fs;

use crate::{
    cache_paths,
    models::{AppState, CullTag, MAX_CULL_RATING},
    paths,
};

/// 工作区只持有当前图库，最后一个工作区离开后可释放整份标签。
#[derive(Default)]
pub struct Library {
    pub tags: tokio::sync::RwLock<HashMap<String, CullTag>>,
    pub files: tokio::sync::Mutex<()>,
    load_error: Option<String>,
    tag_file: Option<PathBuf>,
}

impl Library {
    pub async fn open(root: &Path) -> Arc<Self> {
        static OPEN: LazyLock<tokio::sync::Mutex<HashMap<PathBuf, Weak<Library>>>> =
            LazyLock::new(Default::default);
        let key = fs::canonicalize(root)
            .await
            .unwrap_or_else(|_| root.to_owned());
        let mut open = OPEN.lock().await;
        if let Some(library) = open.get(&key).and_then(Weak::upgrade) {
            return library;
        }
        open.retain(|_, lib| lib.strong_count() > 0);
        let path = cache_paths::cull_tags(root);
        let mut library = Self::default();
        match load_cull_tags(&path).await {
            Ok(tags) => *library.tags.get_mut() = tags,
            Err(error) => {
                tracing::error!("Failed to read {}: {error}", path.display());
                library.load_error = Some(format!("筛图标签读取失败，已暂停写入：{error}"));
            }
        }
        library.tag_file = Some(path);
        let library = Arc::new(library);
        open.insert(key, Arc::downgrade(&library));
        library
    }

    fn tag_path(&self, root: &Path) -> PathBuf {
        self.tag_file
            .clone()
            .unwrap_or_else(|| cache_paths::cull_tags(root))
    }

    pub fn check_writable(&self) -> Result<(), String> {
        match &self.load_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }
}

pub async fn load_cull_tags(path: &Path) -> std::io::Result<HashMap<String, CullTag>> {
    match fs::read(path).await {
        Ok(data) => Ok(serde_json::from_slice(&data)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(error) => Err(error),
    }
}

/// 原子写：先写同目录下唯一命名的临时文件，再 rename 替换正式文件。
/// 中途失败会清理临时文件，正式文件保持上一份完整快照。
pub async fn persist_cull_tags_atomic(
    path: &Path,
    snapshot: &HashMap<String, CullTag>,
) -> Result<(), String> {
    let buf = serde_json::to_vec_pretty(snapshot)
        .map_err(|e| format!("serialize cull tags failed: {e}"))?;

    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("cull_tags.json");
    let tmp = path.with_file_name(format!(
        ".{file_name}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("create cull tags dir failed: {e}"))?;
    }
    if let Err(e) = fs::write(&tmp, &buf).await {
        let _ = fs::remove_file(&tmp).await;
        return Err(format!("write temp cull tags failed: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, path).await {
        let _ = fs::remove_file(&tmp).await;
        return Err(format!("atomic rename cull tags failed: {e}"));
    }
    Ok(())
}

/// 调用方持有目录读锁和当前图库的 files 锁。
pub async fn persist_cull_tags(
    state: &AppState,
    photos_dir: &Path,
    generation: u64,
) -> Result<(), String> {
    let library = state.library();
    library.check_writable()?;
    // 目录已切换就别把新库的标签写回旧库的状态文件（反之亦然）
    if state.dir_generation.load(Ordering::SeqCst) != generation {
        return Ok(());
    }
    let snapshot = library.tags.read().await.clone();
    persist_cull_tags_atomic(&library.tag_path(photos_dir), &snapshot).await
}

#[derive(Debug, Deserialize)]
pub struct CullUpdateRequest {
    pub src: String,
    /// 缺省表示这次不修改星级
    #[serde(default)]
    pub rating: Option<i64>,
    /// 缺省表示这次不修改保留标记
    #[serde(default)]
    pub keep: Option<bool>,
}

impl CullUpdateRequest {
    fn validate(&self) -> Result<(), String> {
        if self.rating.is_none() && self.keep.is_none() {
            return Err("rating or keep is required".to_string());
        }
        if let Some(rating) = self.rating {
            if !(0..=MAX_CULL_RATING as i64).contains(&rating) {
                return Err(format!("rating must be between 0 and {MAX_CULL_RATING}"));
            }
        }
        Ok(())
    }

    /// 把本次请求的字段合并进标签表，返回合并后的完整标签。
    /// 两个字段都回到默认值时移除条目，保持文件只存有内容的标签。
    fn apply(&self, tags: &mut HashMap<String, CullTag>) -> CullTag {
        let entry = tags.entry(self.src.clone()).or_default();
        if let Some(rating) = self.rating {
            entry.rating = rating as u8;
        }
        if let Some(keep) = self.keep {
            entry.keep = keep;
        }
        let updated = *entry;
        if updated.is_empty() {
            tags.remove(&self.src);
        }
        updated
    }
}

/// `POST /api/cull`：更新一张照片的筛图标签（只改请求里给出的字段）。
pub async fn update_cull(
    state: web::Data<AppState>,
    req: web::Json<CullUpdateRequest>,
) -> HttpResponse {
    if state.read_only {
        return HttpResponse::Forbidden().body("read-only mode enabled");
    }
    if let Err(message) = req.validate() {
        return HttpResponse::BadRequest().body(message);
    }

    // Hold the library stable while resolving the photo and committing its tags.
    let photos_dir = state.photos_dir.read().await;
    let library = state.library();
    let _files = library.files.lock().await;
    if let Err(error) = library.check_writable() {
        return HttpResponse::InternalServerError().body(error);
    }
    if let Err(error) = paths::resolve_user_file(&photos_dir, &req.src).await {
        return crate::handlers::path_error_response(error);
    }
    let mut tags = library.tags.write().await;
    let mut snapshot = tags.clone();
    let updated = req.apply(&mut snapshot);
    if let Err(error) = persist_cull_tags_atomic(&library.tag_path(&photos_dir), &snapshot).await {
        return HttpResponse::InternalServerError().body(error);
    }
    *tags = snapshot;

    HttpResponse::Ok().json(serde_json::json!({
        "src": req.src,
        "rating": updated.rating,
        "keep": updated.keep,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::{create_dir_all, read_dir, remove_dir_all},
        path::PathBuf,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "photo-viewer-cull-{}",
                uuid::Uuid::new_v4().simple()
            ));
            create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn tags_round_trip_through_the_state_file() {
        let tmp = TempDir::new();
        let path = cache_paths::cull_tags(&tmp.0);
        let mut map = HashMap::new();
        map.insert(
            "Alpha/a.jpg".to_string(),
            CullTag {
                rating: 5,
                keep: true,
            },
        );
        map.insert(
            "Beta/b.jpg".to_string(),
            CullTag {
                rating: 2,
                keep: false,
            },
        );

        persist_cull_tags_atomic(&path, &map).await.expect("write");
        assert_eq!(load_cull_tags(&path).await.unwrap(), map);

        // 再写一份不同的快照，确认 rename 替换正式文件后仍是完整 JSON
        map.remove("Beta/b.jpg");
        persist_cull_tags_atomic(&path, &map)
            .await
            .expect("replace");
        assert_eq!(load_cull_tags(&path).await.unwrap(), map);

        let leftovers: Vec<String> = read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "临时文件不应残留：{leftovers:?}");
    }

    #[tokio::test]
    async fn failed_persistence_keeps_the_confirmed_memory_state() {
        let tmp = TempDir::new();
        std::fs::write(tmp.0.join("a.jpg"), b"photo").unwrap();
        // A file where the state directory belongs forces an atomic write failure.
        std::fs::write(tmp.0.join(cache_paths::STATE_DIR_NAME), b"blocked").unwrap();
        let state = crate::file_ops::tests::test_state(&tmp.0);
        let previous = CullTag {
            rating: 2,
            keep: true,
        };
        state
            .library()
            .tags
            .write()
            .await
            .insert("a.jpg".into(), previous);
        let response = update_cull(
            web::Data::new(state.clone()),
            web::Json(CullUpdateRequest {
                src: "a.jpg".into(),
                rating: Some(5),
                keep: Some(false),
            }),
        )
        .await;
        assert_eq!(
            response.status(),
            actix_web::http::StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            state.library().tags.read().await.get("a.jpg"),
            Some(&previous)
        );
    }

    #[tokio::test]
    async fn corrupt_tags_remain_recoverable() {
        let tmp = TempDir::new();
        let file = cache_paths::cull_tags(&tmp.0);
        create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{broken").unwrap();
        let library = Library::open(&tmp.0).await;
        assert!(library.check_writable().is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"{broken");
    }

    #[tokio::test]
    async fn readonly_requests_leave_memory_and_disk_untouched() {
        let tmp = TempDir::new();
        let mut state = crate::file_ops::tests::test_state(&tmp.0);
        state.read_only = true;
        let response = update_cull(
            web::Data::new(state.clone()),
            web::Json(CullUpdateRequest {
                src: "a.jpg".into(),
                rating: Some(5),
                keep: Some(true),
            }),
        )
        .await;
        assert_eq!(response.status(), actix_web::http::StatusCode::FORBIDDEN);
        assert!(state.library().tags.read().await.is_empty());
        assert!(!cache_paths::state_dir(&tmp.0).exists());
    }

    #[test]
    fn rating_boundaries_follow_the_contract() {
        let request = |rating| CullUpdateRequest {
            src: "a.jpg".to_string(),
            rating: Some(rating),
            keep: None,
        };
        assert!(request(0).validate().is_ok());
        assert!(request(5).validate().is_ok());
        assert!(request(-1).validate().is_err());
        assert!(request(6).validate().is_err());
    }

    #[test]
    fn at_least_one_field_is_required() {
        let req = CullUpdateRequest {
            src: "a.jpg".to_string(),
            rating: None,
            keep: None,
        };
        assert!(req.validate().is_err());
        assert!(CullUpdateRequest {
            src: "a.jpg".to_string(),
            rating: None,
            keep: Some(true),
        }
        .validate()
        .is_ok());
    }

    #[test]
    fn defaults_fill_missing_json_fields() {
        let tag: CullTag = serde_json::from_str("{}").unwrap();
        assert_eq!(tag, CullTag::default());
        assert_eq!(tag.rating, 0);
        assert!(!tag.keep);

        let tag: CullTag = serde_json::from_str(r#"{"rating":5}"#).unwrap();
        assert_eq!(
            tag,
            CullTag {
                rating: 5,
                keep: false,
            }
        );
    }

    #[test]
    fn patching_one_field_keeps_the_other() {
        let mut tags = HashMap::new();
        tags.insert(
            "a.jpg".to_string(),
            CullTag {
                rating: 4,
                keep: false,
            },
        );

        let updated = CullUpdateRequest {
            src: "a.jpg".to_string(),
            rating: None,
            keep: Some(true),
        }
        .apply(&mut tags);
        assert_eq!(
            updated,
            CullTag {
                rating: 4,
                keep: true
            }
        );
        assert_eq!(tags["a.jpg"], updated);

        let cleared = CullUpdateRequest {
            src: "a.jpg".to_string(),
            rating: Some(0),
            keep: Some(false),
        }
        .apply(&mut tags);
        assert_eq!(cleared, CullTag::default());
        assert!(!tags.contains_key("a.jpg"));
    }
}
