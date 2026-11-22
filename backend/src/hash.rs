use actix_web::{http::StatusCode, web, HttpResponse};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use tokio::{io::AsyncReadExt, sync::RwLock};
use uuid::Uuid;

use crate::cache_paths;
use crate::models::{AppState, CachedHash, PhotoEntry, SimilarScanJob};
use crate::paths::{self, PathError};
use crate::utils::{
    aspect_milli, collect_photo_entries, compute_ahash, compute_color_sig, compute_dhash,
};

fn path_error_response(error: PathError) -> HttpResponse {
    match error {
        PathError::Invalid => HttpResponse::BadRequest().finish(),
        PathError::Denied => HttpResponse::Forbidden().finish(),
        PathError::NotFound => HttpResponse::NotFound().finish(),
    }
}

/// 分块读取原图计算 SHA256，缓冲区大小固定为 64 KiB。
async fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 对文件进行哈希计算
pub async fn hash_file(subpath: web::Path<String>, state: web::Data<AppState>) -> HttpResponse {
    let path = {
        let pd = state.photos_dir.read().await.clone();
        match paths::resolve_user_file(&pd, subpath.as_str()).await {
            Ok(path) => path,
            Err(error) => return path_error_response(error),
        }
    };
    let permit = match crate::decode::IMAGE_TASK_SLOTS.acquire().await {
        Ok(permit) => permit,
        Err(_) => return HttpResponse::ServiceUnavailable().finish(),
    };
    let sha_hex = match sha256_file(&path).await {
        Ok(hash) => hash,
        Err(_) => return HttpResponse::NotFound().finish(),
    };

    // 感知哈希：8x8 平均哈希 (aHash)。RAW 要起 exiftool 取内嵌预览，别在事件循环线程上干
    let img = match tokio::task::spawn_blocking(move || { let _permit = permit; crate::decode::open_image(&path).map(|img| compute_ahash(&img)) }).await {
        Ok(Some(img)) => img,
        Ok(None) => return HttpResponse::UnprocessableEntity().finish(),
        Err(_) => return HttpResponse::InternalServerError().finish(),
    };
    let ph = img;
    let ph_hex = format!("{:016x}", ph);

    HttpResponse::Ok().json(json!({"sha256": sha_hex, "phash": ph_hex}))
}

/// 比较两张照片
pub async fn compare_photos(
    q: web::Query<HashMap<String, String>>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let Some(a) = q.get("a") else {
        return HttpResponse::BadRequest().body("missing a");
    };
    let Some(b) = q.get("b") else {
        return HttpResponse::BadRequest().body("missing b");
    };
    if !paths::is_user_rel_path(a) || !paths::is_user_rel_path(b) {
        return HttpResponse::BadRequest().body("invalid path");
    }
    // 一次性读取 photos_dir，避免两次读取之间 set_photos_dir 导致 pa/pb 指向不同目录
    let (pa, pb) = {
        let pd = state.photos_dir.read().await;
        match (
            paths::resolve_user_file(&pd, a).await,
            paths::resolve_user_file(&pd, b).await,
        ) {
            (Ok(pa), Ok(pb)) => (pa, pb),
            (Err(error), _) | (_, Err(error)) => {
                if error == PathError::NotFound {
                    return HttpResponse::NotFound().body("file not found");
                }
                return path_error_response(error);
            }
        }
    };
    let permit = match crate::decode::IMAGE_TASK_SLOTS.acquire().await {
        Ok(permit) => permit,
        Err(_) => return HttpResponse::ServiceUnavailable().finish(),
    };
    let sha_a = match sha256_file(&pa).await {
        Ok(hash) => hash,
        Err(_) => return HttpResponse::NotFound().body("a not found"),
    };
    let sha_b = match sha256_file(&pb).await {
        Ok(hash) => hash,
        Err(_) => return HttpResponse::NotFound().body("b not found"),
    };

    // RAW 要起 exiftool 取内嵌预览，两张一起放到阻塞线程里解码
    let (hash_a, hash_b) = match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        (
            crate::decode::open_image(&pa).map(|img| image_hash_from_image(&img)),
            crate::decode::open_image(&pb).map(|img| image_hash_from_image(&img)),
        )
    })
    .await
    {
        Ok((Some(a), Some(b))) => (a, b),
        Ok((None, _)) => return HttpResponse::UnprocessableEntity().body("a unreadable"),
        Ok((_, None)) => return HttpResponse::UnprocessableEntity().body("b unreadable"),
        Err(_) => return HttpResponse::InternalServerError().finish(),
    };
    let same_file = sha_a == sha_b;
    let assessment = assess_similarity(hash_a, hash_b, same_file);
    HttpResponse::Ok().json(json!({
        "sha_a": sha_a,
        "sha_b": sha_b,
        "same_file": same_file,
        "verdict": assessment.verdict,
        "verdict_label": assessment.label,
        "tone": assessment.tone,
        "score": assessment.score,
        "reasons": assessment.reasons,
        "phash_dist": assessment.ahash_dist,
        "ahash_dist": assessment.ahash_dist,
        "dhash_dist": assessment.dhash_dist,
        "color_dist": assessment.color_dist,
        "aspect_dist": assessment.aspect_dist,
        "same_phash": assessment.ahash_dist == 0 && assessment.dhash_dist == 0,
    }))
}

#[derive(serde::Deserialize)]
pub struct SimilarQuery {
    pub threshold: Option<u32>,
    pub limit: Option<usize>,
    pub max_photos: Option<usize>,
}

#[derive(Clone)]
struct HashEntry {
    subpath: String,
    hash: ImageHash,
}

#[derive(Clone, Copy)]
struct ImageHash {
    phash: u64,
    dhash: u64,
    color_sig: [u8; 12],
    aspect_milli: u32,
}

struct ScanOutput {
    value: serde_json::Value,
    cache: HashMap<String, CachedHash>,
}

struct SimilarAssessment {
    verdict: &'static str,
    label: &'static str,
    tone: &'static str,
    score: u32,
    reasons: Vec<&'static str>,
    ahash_dist: u32,
    dhash_dist: u32,
    color_dist: u32,
    aspect_dist: u32,
}

type ThumbSnapshot = HashMap<String, (u64, u64, Vec<u8>)>;

struct ComputedHash {
    subpath: String,
    mtime: u64,
    size: u64,
    hash: ImageHash,
}

fn scan_workers() -> usize {
    std::env::var("SIMILAR_SCAN_WORKERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(4)
        .clamp(1, 8)
}

/// 全局 Rayon 线程池单例：避免每次扫描都创建/销毁线程。
/// 线程数在第一次调用时由 SIMILAR_SCAN_WORKERS 决定，之后固定不变。
static SCAN_POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();

fn get_scan_pool() -> &'static rayon::ThreadPool {
    SCAN_POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(scan_workers())
            .build()
            .unwrap_or_else(|_| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(4)
                    .build()
                    .expect("Failed to create fallback scan thread pool")
            })
    })
}

fn image_hash_from_image(img: &image::DynamicImage) -> ImageHash {
    ImageHash {
        phash: compute_ahash(img),
        dhash: compute_dhash(img),
        color_sig: compute_color_sig(img),
        aspect_milli: aspect_milli(img),
    }
}

fn cached_image_hash(cached: &CachedHash) -> Option<ImageHash> {
    if cached.dhash == 0 || cached.aspect_milli == 0 || cached.color_sig.iter().all(|v| *v == 0) {
        return None;
    }
    Some(ImageHash {
        phash: cached.phash,
        dhash: cached.dhash,
        color_sig: cached.color_sig,
        aspect_milli: cached.aspect_milli,
    })
}

fn color_distance(a: &[u8; 12], b: &[u8; 12]) -> u32 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs())
        .sum()
}

fn hash_distance(a: ImageHash, b: ImageHash) -> (u32, u32, u32, u32) {
    let ahash_dist = (a.phash ^ b.phash).count_ones();
    let dhash_dist = (a.dhash ^ b.dhash).count_ones();
    let color_dist = color_distance(&a.color_sig, &b.color_sig);
    let aspect_dist = a.aspect_milli.abs_diff(b.aspect_milli);
    (ahash_dist, dhash_dist, color_dist, aspect_dist)
}

fn assess_similarity(a: ImageHash, b: ImageHash, same_file: bool) -> SimilarAssessment {
    let (ahash_dist, dhash_dist, color_dist, aspect_dist) = hash_distance(a, b);

    let mut reasons = Vec::new();
    if same_file {
        reasons.push("文件内容完全相同");
    }
    if dhash_dist <= 4 {
        reasons.push("轮廓和边缘几乎一致");
    } else if dhash_dist <= 8 {
        reasons.push("轮廓和边缘接近");
    }
    if ahash_dist <= 6 {
        reasons.push("整体明暗结构接近");
    }
    if color_dist <= 120 {
        reasons.push("颜色分布接近");
    } else if color_dist >= 260 {
        reasons.push("颜色差异明显");
    }
    if aspect_dist <= 80 {
        reasons.push("画幅比例接近");
    } else if aspect_dist >= 180 {
        reasons.push("画幅比例差异较大");
    }

    let score = if same_file {
        100
    } else {
        let shape_score = 100u32.saturating_sub(dhash_dist.saturating_mul(7).min(100));
        let light_score = 100u32.saturating_sub(ahash_dist.saturating_mul(5).min(100));
        let color_score = 100u32.saturating_sub((color_dist / 3).min(100));
        let aspect_score = 100u32.saturating_sub((aspect_dist / 2).min(100));
        (shape_score * 40 + light_score * 25 + color_score * 25 + aspect_score * 10) / 100
    };

    let (verdict, label, tone) = if same_file {
        ("exact", "文件内容完全相同", "same")
    } else if dhash_dist <= 4 && ahash_dist <= 8 && color_dist <= 120 && aspect_dist <= 80 {
        ("near_duplicate", "疑似同一张照片的不同版本", "high")
    } else if dhash_dist <= 7 && ahash_dist <= 12 && color_dist <= 190 && aspect_dist <= 130 {
        ("likely_related", "可能是同一场景或连拍", "medium")
    } else if dhash_dist <= 11 && ahash_dist <= 18 && aspect_dist <= 220 {
        ("composition", "构图相似，但需要人工确认", "low")
    } else {
        ("different", "差异较大", "low")
    };

    SimilarAssessment {
        verdict,
        label,
        tone,
        score,
        reasons,
        ahash_dist,
        dhash_dist,
        color_dist,
        aspect_dist,
    }
}

fn similar_limits(threshold: u32) -> (u32, u32, u32, u32) {
    let dhash_limit = match threshold {
        0..=3 => 4,
        4..=5 => 7,
        _ => 11,
    };
    let ahash_limit = match threshold {
        0..=3 => 8,
        4..=5 => 12,
        _ => 18,
    };
    let color_limit = match threshold {
        0..=3 => 120,
        4..=5 => 190,
        _ => 300,
    };
    let aspect_limit = match threshold {
        0..=3 => 80,
        4..=5 => 130,
        _ => 220,
    };
    (ahash_limit, dhash_limit, color_limit, aspect_limit)
}

fn is_similar_hash(a: ImageHash, b: ImageHash, threshold: u32) -> Option<SimilarAssessment> {
    let assessment = assess_similarity(a, b, false);
    let (ahash_limit, dhash_limit, color_limit, aspect_limit) = similar_limits(threshold);

    if assessment.dhash_dist <= dhash_limit
        && assessment.ahash_dist <= ahash_limit
        && assessment.color_dist <= color_limit
        && assessment.aspect_dist <= aspect_limit
    {
        Some(assessment)
    } else {
        None
    }
}

fn assessment_json(assessment: &SimilarAssessment) -> serde_json::Value {
    json!({
        "verdict": assessment.verdict,
        "verdict_label": assessment.label,
        "tone": assessment.tone,
        "score": assessment.score,
        "reasons": assessment.reasons,
        "phash_dist": assessment.ahash_dist,
        "ahash_dist": assessment.ahash_dist,
        "dhash_dist": assessment.dhash_dist,
        "color_dist": assessment.color_dist,
        "aspect_dist": assessment.aspect_dist,
        "same_phash": assessment.ahash_dist == 0 && assessment.dhash_dist == 0,
    })
}

fn update_job<F>(job: &Arc<Mutex<SimilarScanJob>>, f: F)
where
    F: FnOnce(&mut SimilarScanJob),
{
    if let Ok(mut guard) = job.lock() {
        f(&mut guard);
    }
}

async fn persist_hash_cache(
    cache_path: PathBuf,
    cache: HashMap<String, CachedHash>,
    read_only: bool,
) {
    if read_only {
        // 只读实例只在内存里维护哈希缓存
        return;
    }
    match serde_json::to_vec_pretty(&cache) {
        Ok(buf) => {
            let tmp_path = cache_path.with_file_name(format!(
                ".{}.tmp",
                cache_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("photo_viewer_hash_cache.json")
            ));
            if let Some(parent) = cache_path.parent() {
                if let Err(e) = tokio::fs::create_dir_all(parent).await {
                    tracing::warn!("Failed to create hash cache dir: {}", e);
                    return;
                }
            }
            if let Err(e) = tokio::fs::write(&tmp_path, buf).await {
                tracing::warn!("Failed to write hash cache: {}", e);
                return;
            }
            if let Err(e) = tokio::fs::rename(&tmp_path, &cache_path).await {
                tracing::warn!("Failed to persist hash cache: {}", e);
            }
        }
        Err(e) => tracing::warn!("Failed to serialize hash cache: {}", e),
    }
}

fn compute_entry_hash(entry: &PhotoEntry, thumbs: &ThumbSnapshot) -> Option<ImageHash> {
    if let Some((mtime, size, data)) = thumbs.get(&entry.subpath) {
        if *mtime == entry.mtime && *size == entry.size {
            if let Ok(img) = image::load_from_memory(data) {
                return Some(image_hash_from_image(&img));
            }
        }
    }

    crate::decode::open_image(&entry.path)
        .map(|img| image_hash_from_image(&img))
}

fn compute_missing_hashes(
    pending: Vec<PhotoEntry>,
    thumbs: ThumbSnapshot,
    job: Option<Arc<Mutex<SimilarScanJob>>>,
    processed_base: usize,
) -> (Vec<ComputedHash>, usize) {
    if pending.is_empty() {
        return (Vec::new(), 0);
    }

    let processed = AtomicUsize::new(0);
    let unreadable = AtomicUsize::new(0);

    let run = || {
        use rayon::prelude::*;
        pending
            .into_par_iter()
            .filter_map(|entry| {
                let hash = compute_entry_hash(&entry, &thumbs);
                let done = processed.fetch_add(1, Ordering::Relaxed) + 1;
                if done % 4 == 0 {
                    let unreadable_now = unreadable.load(Ordering::Relaxed);
                    update_job_opt(&job, |j| {
                        j.processed = processed_base + done;
                        j.unreadable = unreadable_now;
                    });
                }

                match hash {
                    Some(hash) => Some(ComputedHash {
                        subpath: entry.subpath,
                        mtime: entry.mtime,
                        size: entry.size,
                        hash,
                    }),
                    None => {
                        unreadable.fetch_add(1, Ordering::Relaxed);
                        None
                    }
                }
            })
            .collect::<Vec<_>>()
    };

    // 使用全局单例线程池，避免每次扫描都创建/销毁线程
    let computed = get_scan_pool().install(run);
    let processed_total = processed.load(Ordering::Relaxed);
    let unreadable_total = unreadable.load(Ordering::Relaxed);
    update_job_opt(&job, |j| {
        j.processed = processed_base + processed_total;
        j.unreadable = unreadable_total;
    });
    (computed, unreadable_total)
}

fn warm_phash_cache_entries(
    entries: Vec<PhotoEntry>,
    mut cache: HashMap<String, CachedHash>,
    thumbs: ThumbSnapshot,
) -> (HashMap<String, CachedHash>, usize, usize) {
    let mut reused = 0usize;
    let mut seen = HashSet::new();
    let mut pending = Vec::new();

    for entry in entries {
        seen.insert(entry.subpath.clone());
        if let Some(cached_hash) = cache.get(&entry.subpath) {
            if cached_hash.mtime == entry.mtime
                && cached_hash.size == entry.size
                && cached_image_hash(cached_hash).is_some()
            {
                reused += 1;
                continue;
            }
        }
        pending.push(entry);
    }

    let (computed_hashes, _unreadable) = compute_missing_hashes(pending, thumbs, None, reused);
    let computed = computed_hashes.len();
    for item in computed_hashes {
        cache.insert(
            item.subpath,
            CachedHash {
                mtime: item.mtime,
                size: item.size,
                phash: item.hash.phash,
                dhash: item.hash.dhash,
                color_sig: item.hash.color_sig,
                aspect_milli: item.hash.aspect_milli,
            },
        );
    }

    cache.retain(|k, _| seen.contains(k));
    (cache, computed, reused)
}

pub fn spawn_phash_warmup(state: AppState, entries: Vec<PhotoEntry>) {
    if entries.is_empty() {
        return;
    }

    {
        let Ok(mut running) = state.phash_warmup_running.lock() else {
            return;
        };
        if *running {
            return;
        }
        *running = true;
    }

    tokio::spawn(async move {
        let photos_dir = state.photos_dir.read().await.clone();
        let generation = state.dir_generation.load(Ordering::SeqCst);
        let cache_path = cache_paths::hash_cache(&photos_dir);
        let cache_snapshot = state.phash_cache.read().await.clone();
        let thumb_snapshot = state.thumb_cache.read().await.clone();
        let cache_handle = state.phash_cache.clone();
        let running_handle = state.phash_warmup_running.clone();
        let read_only = state.read_only;
        let generation_handle = state.dir_generation.clone();
        let total = entries.len();

        tracing::info!("Starting phash warmup for {} photos", total);
        let result = tokio::task::spawn_blocking(move || {
            warm_phash_cache_entries(entries, cache_snapshot, thumb_snapshot)
        })
        .await;

        if let Ok((new_cache, computed, reused)) = result {
            if generation_handle.load(Ordering::SeqCst) == generation {
                {
                    let mut guard = cache_handle.write().await;
                    *guard = new_cache.clone();
                }
                persist_hash_cache(cache_path, new_cache, read_only).await;
                tracing::info!(
                    "Finished phash warmup: {} computed, {} cached",
                    computed,
                    reused
                );
            }
        }

        if let Ok(mut running) = running_handle.lock() {
            *running = false;
        };
    });
}

/// 在当前照片目录内扫描相似照片。
pub async fn find_similar_photos(
    q: web::Query<SimilarQuery>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let threshold = q.threshold.unwrap_or(5).min(16);
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let max_photos = q.max_photos.unwrap_or(2000).clamp(2, 10000);
    let photos_dir = state.photos_dir.read().await.clone();
    let generation = state.dir_generation.load(Ordering::SeqCst);
    let cache_path = cache_paths::hash_cache(&photos_dir);
    let cache_snapshot = state.phash_cache.read().await.clone();
    let thumb_snapshot = state.thumb_cache.read().await.clone();

    let result = match web::block(move || {
        let outcome = collect_photo_entries(photos_dir, Some(max_photos));
        if !outcome.errors.is_empty() {
            tracing::warn!(
                "similar scan skipped {} unreadable paths",
                outcome.errors.len()
            );
        }
        scan_similar_photos(
            outcome.entries,
            outcome.truncated,
            cache_snapshot,
            thumb_snapshot,
            None,
            false,
            threshold,
            limit,
            max_photos,
        )
    })
    .await
    {
        Ok(r) => r,
        Err(e) => return HttpResponse::InternalServerError().body(e.to_string()),
    };

    match result {
        Ok(output) => {
            // 扫描期间切换目录：这批结果属于旧库，不写回共享缓存
            if state.dir_generation.load(Ordering::SeqCst) == generation {
                {
                    let mut guard = state.phash_cache.write().await;
                    *guard = output.cache.clone();
                }
                persist_hash_cache(cache_path, output.cache, state.read_only).await;
            }
            HttpResponse::Ok().json(output.value)
        }
        Err((status, msg)) => HttpResponse::build(status).body(msg),
    }
}

fn scan_similar_photos(
    entries: Vec<PhotoEntry>,
    truncated: bool,
    mut cache: HashMap<String, CachedHash>,
    thumbs: ThumbSnapshot,
    job: Option<Arc<Mutex<SimilarScanJob>>>,
    prune_cache: bool,
    threshold: u32,
    limit: usize,
    max_photos: usize,
) -> Result<ScanOutput, (StatusCode, String)> {
    let scanned = entries.len();
    update_job_opt(&job, |j| {
        j.total = scanned;
        j.scanned = scanned;
        j.truncated = truncated;
    });

    let mut hashes = Vec::new();
    let mut cached = 0usize;
    let mut seen = HashSet::new();
    let mut pending = Vec::new();

    for entry in entries {
        seen.insert(entry.subpath.clone());

        if let Some(cached_hash) = cache.get(&entry.subpath) {
            if cached_hash.mtime == entry.mtime && cached_hash.size == entry.size {
                let Some(hash) = cached_image_hash(cached_hash) else {
                    pending.push(entry);
                    continue;
                };
                cached += 1;
                hashes.push(HashEntry {
                    subpath: entry.subpath,
                    hash,
                });
                update_job_opt(&job, |j| {
                    j.processed = hashes.len();
                    j.hashed = hashes.len();
                    j.cached = cached;
                });
                continue;
            }
        }

        pending.push(entry);
    }

    let (computed_hashes, unreadable) =
        compute_missing_hashes(pending, thumbs, job.clone(), cached);
    for item in computed_hashes {
        cache.insert(
            item.subpath.clone(),
            CachedHash {
                mtime: item.mtime,
                size: item.size,
                phash: item.hash.phash,
                dhash: item.hash.dhash,
                color_sig: item.hash.color_sig,
                aspect_milli: item.hash.aspect_milli,
            },
        );
        hashes.push(HashEntry {
            subpath: item.subpath,
            hash: item.hash,
        });
    }
    update_job_opt(&job, |j| {
        j.processed = scanned;
        j.hashed = hashes.len();
        j.cached = cached;
        j.unreadable = unreadable;
    });

    if prune_cache {
        cache.retain(|k, _| seen.contains(k));
    }

    let mut pairs = Vec::new();
    'outer: for i in 0..hashes.len() {
        for j in (i + 1)..hashes.len() {
            if let Some(assessment) = is_similar_hash(hashes[i].hash, hashes[j].hash, threshold) {
                let mut pair = json!({
                    "a": hashes[i].subpath,
                    "b": hashes[j].subpath,
                });
                if let (Some(pair_obj), Some(assessment_obj)) = (
                    pair.as_object_mut(),
                    assessment_json(&assessment).as_object(),
                ) {
                    for (key, value) in assessment_obj {
                        pair_obj.insert(key.clone(), value.clone());
                    }
                }
                pairs.push(pair);
                update_job_opt(&job, |j| j.pairs = pairs.clone());
                if pairs.len() >= limit {
                    break 'outer;
                }
            }
        }
    }

    let value = json!({
        "threshold": threshold,
        "limit": limit,
        "max_photos": max_photos,
        "scanned": scanned,
        "processed": scanned,
        "hashed": hashes.len(),
        "cached": cached,
        "unreadable": unreadable,
        "truncated": truncated,
        "pairs": pairs,
    });

    Ok(ScanOutput { value, cache })
}

fn update_job_opt<F>(job: &Option<Arc<Mutex<SimilarScanJob>>>, f: F)
where
    F: FnOnce(&mut SimilarScanJob),
{
    if let Some(job) = job {
        update_job(job, f);
    }
}

pub async fn start_similar_scan_job(
    q: web::Query<SimilarQuery>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let threshold = q.threshold.unwrap_or(5).min(16);
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let max_photos = q.max_photos.unwrap_or(2000).clamp(2, 10000);
    let id = Uuid::new_v4().to_string();
    let job = Arc::new(Mutex::new(SimilarScanJob {
        id: id.clone(),
        status: "queued".to_string(),
        threshold,
        limit,
        max_photos,
        scanned: 0,
        processed: 0,
        hashed: 0,
        cached: 0,
        unreadable: 0,
        total: 0,
        truncated: false,
        pairs: Vec::new(),
        error: None,
    }));

    {
        let mut jobs = state.similar_jobs.write().await;
        jobs.insert(id.clone(), job.clone());
        if jobs.len() > 10 {
            let remove_ids: Vec<String> = jobs.keys().take(jobs.len() - 10).cloned().collect();
            for remove_id in remove_ids {
                if remove_id != id {
                    jobs.remove(&remove_id);
                }
            }
        }
    }

    let photos_dir = state.photos_dir.read().await.clone();
    let generation = state.dir_generation.load(Ordering::SeqCst);
    let cache_path = cache_paths::hash_cache(&photos_dir);
    let cache_snapshot = state.phash_cache.read().await.clone();
    let thumb_snapshot = state.thumb_cache.read().await.clone();
    let cache_handle: Arc<RwLock<HashMap<String, CachedHash>>> = state.phash_cache.clone();
    let generation_handle = state.dir_generation.clone();
    let read_only = state.read_only;

    tokio::spawn(async move {
        update_job(&job, |j| j.status = "running".to_string());
        let job_for_scan = job.clone();
        let scan_result = web::block(move || {
            let outcome = collect_photo_entries(photos_dir, Some(max_photos));
            if !outcome.errors.is_empty() {
                tracing::warn!(
                    "similar job skipped {} unreadable paths",
                    outcome.errors.len()
                );
            }
            scan_similar_photos(
                outcome.entries,
                outcome.truncated,
                cache_snapshot,
                thumb_snapshot,
                Some(job_for_scan),
                false,
                threshold,
                limit,
                max_photos,
            )
        })
        .await;

        match scan_result {
            Ok(Ok(output)) => {
                if generation_handle.load(Ordering::SeqCst) == generation {
                    {
                        let mut guard = cache_handle.write().await;
                        *guard = output.cache.clone();
                    }
                    persist_hash_cache(cache_path, output.cache, read_only).await;
                }
                update_job(&job, |j| {
                    j.status = "done".to_string();
                    j.pairs = output
                        .value
                        .get("pairs")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                });
            }
            Ok(Err((_, msg))) => {
                update_job(&job, |j| {
                    j.status = "error".to_string();
                    j.error = Some(msg);
                });
            }
            Err(e) => {
                update_job(&job, |j| {
                    j.status = "error".to_string();
                    j.error = Some(e.to_string());
                });
            }
        }
    });

    HttpResponse::Accepted().json(json!({ "id": id }))
}

pub async fn get_similar_scan_job(
    id: web::Path<String>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let job = {
        let jobs = state.similar_jobs.read().await;
        jobs.get(&*id).cloned()
    };
    let Some(job) = job else {
        return HttpResponse::NotFound().finish();
    };

    let snapshot = match job.lock() {
        Ok(j) => j.clone(),
        Err(_) => return HttpResponse::InternalServerError().finish(),
    };
    HttpResponse::Ok().json(json!(snapshot))
}

#[cfg(test)]
mod streaming_hash_tests {
    use super::*;

    #[tokio::test]
    async fn streaming_hash_matches_whole_file_across_chunk_boundaries() {
        let path = std::env::temp_dir().join(format!("pv-hash-{}", Uuid::new_v4()));
        for size in [0, 3, 65536, 65537, 150000] {
            let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            tokio::fs::write(&path, &bytes).await.unwrap();
            assert_eq!(sha256_file(&path).await.unwrap(), hex::encode(Sha256::digest(&bytes)));
        }
        tokio::fs::remove_file(&path).await.unwrap();
        assert_eq!(sha256_file(&path).await.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    }
}
