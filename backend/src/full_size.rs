//! Full-resolution RAW development in a cancellable worker process.
use actix_web::{
    body::{BodySize, MessageBody},
    http::header,
    web::{self, Bytes},
    HttpResponse,
};
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    io,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, sync::Semaphore};

use crate::{models::AppState, paths};

const MAX_PIXELS: u64 = 80_000_000;
const MAX_INPUT: u64 = 512 * 1024 * 1024;
const CACHE_BYTES: usize = 96 * 1024 * 1024;
static RAW_SLOT: Semaphore = Semaphore::const_new(1);

/// Short-lived cancellation tokens include early cancellations that race a GET.
#[derive(Default)]
pub struct RawJobs {
    entries: HashMap<String, (Instant, tokio::sync::watch::Sender<bool>)>,
}
impl RawJobs {
    fn prune(&mut self) {
        self.entries.retain(|_, (at, tx)| {
            tx.receiver_count() > 0 || at.elapsed() < Duration::from_secs(120)
        });
    }
    fn register(&mut self, id: &str) -> Result<tokio::sync::watch::Receiver<bool>, ()> {
        self.prune();
        if let Some((_, tx)) = self.entries.get(id) {
            return if tx.receiver_count() == 0 && *tx.borrow() {
                Ok(tx.subscribe())
            } else {
                Err(())
            };
        }
        if self.entries.len() >= 128 {
            return Err(());
        }
        let (tx, rx) = tokio::sync::watch::channel(false);
        self.entries.insert(id.into(), (Instant::now(), tx));
        Ok(rx)
    }
    fn cancel(&mut self, id: &str) {
        self.prune();
        if let Some((_, tx)) = self.entries.get(id) {
            tx.send_replace(true);
        } else if self.entries.len() < 128 {
            let (tx, _) = tokio::sync::watch::channel(true);
            self.entries.insert(id.into(), (Instant::now(), tx));
        }
    }
}
struct JobGuard {
    id: String,
    jobs: Arc<Mutex<RawJobs>>,
}
impl Drop for JobGuard {
    fn drop(&mut self) {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .remove(&self.id);
    }
}
#[derive(serde::Deserialize)]
pub struct FullSizeQuery {
    request_id: Option<String>,
    #[serde(default)]
    camera: bool,
}
#[derive(serde::Deserialize)]
pub struct CancelRequest {
    id: String,
}
/// POST /api/raw/cancel: cancel one active or queued RAW request by its UUID.
pub async fn cancel_raw(
    state: web::Data<AppState>,
    body: web::Json<CancelRequest>,
) -> HttpResponse {
    if uuid::Uuid::parse_str(&body.id).is_err() {
        return HttpResponse::BadRequest().finish();
    }
    state
        .raw_jobs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cancel(&body.id);
    HttpResponse::Ok().finish()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheKey {
    camera: bool,
    path: PathBuf,
    modified: std::time::SystemTime,
    size: u64,
}

/// JPEG results, bounded by total encoded bytes and ordered by recent use.
#[derive(Default)]
pub struct FullSizeCache {
    entries: VecDeque<(CacheKey, Bytes)>,
    bytes: usize,
}

impl FullSizeCache {
    fn get(&mut self, key: &CacheKey) -> Option<Bytes> {
        let index = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(index)?;
        let bytes = entry.1.clone();
        self.entries.push_back(entry);
        Some(bytes)
    }

    fn insert(&mut self, key: CacheKey, data: Bytes) {
        if data.len() > CACHE_BYTES {
            return;
        }
        self.entries
            .retain(|(k, _)| k.path != key.path || k.camera != key.camera);
        self.bytes = self.entries.iter().map(|(_, b)| b.len()).sum();
        while self.bytes + data.len() > CACHE_BYTES {
            if let Some((_, old)) = self.entries.pop_front() {
                self.bytes -= old.len();
            }
        }
        self.bytes += data.len();
        self.entries.push_back((key, data));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
}

pub(crate) fn valid_dimensions(width: usize, height: usize) -> bool {
    width > 0
        && height > 0
        && width <= 20000
        && height <= 20000
        && (width as u64) * (height as u64) <= MAX_PIXELS
}

// Compare matching midtones in display-referred sRGB. Work on a small camera
// JPEG and a sparse sensor sample; the decoded reference is never displayed.
fn camera_histogram(data: &[u8], width: usize, height: usize) -> Option<[u32; 256]> {
    let jpeg = crate::embedded::select(data, None)?;
    if !valid_dimensions(jpeg.width, jpeg.height)
        || (jpeg.width as f64 * height as f64 / (jpeg.height as f64 * width as f64) - 1.).abs()
            > 0.04
    {
        return None;
    }
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(jpeg.data).ok()?;
    decoder.scale(256, 256).ok()?;
    let rgb = image::DynamicImage::from_decoder(decoder).ok()?.into_rgb8();
    Some(luma_histogram(rgb.as_raw()))
}

fn luma_histogram(rgb: &[u8]) -> [u32; 256] {
    let mut bins = [0; 256];
    for p in rgb.chunks_exact(3).step_by((rgb.len() / 300_000).max(1)) {
        let y = (54 * p[0] as usize + 183 * p[1] as usize + 19 * p[2] as usize + 128) >> 8;
        bins[y] += 1;
    }
    bins
}

fn midtones(hist: &[u32; 256]) -> [f32; 5] {
    let total: u32 = hist.iter().sum();
    [40, 50, 60, 70, 80].map(|percent| {
        let mut sum = 0;
        hist.iter()
            .position(|n| {
                sum += n;
                sum * 100 >= total * percent
            })
            .unwrap_or(255) as f32
    })
}

fn match_camera_tone(rgb: &mut [u8], reference: &[u32; 256]) {
    let mut gains = Vec::new();
    for (x, y) in midtones(&luma_histogram(rgb))
        .into_iter()
        .zip(midtones(reference))
    {
        if (16.0..=232.0).contains(&x) && (16.0..=240.0).contains(&y) {
            gains.push(y * (255. - x) / (x * (255. - y)));
        }
    }
    if gains.len() < 3 {
        return;
    }
    gains.sort_by(f32::total_cmp);
    let lift = gains[gains.len() / 2].min(2.2);
    if lift <= 1.05 {
        return;
    }
    // Anchor black and white. Scale all channels together by the brightest
    // channel's gain so saturated highlights stay within gamut.
    let table: [u32; 256] = std::array::from_fn(|v| {
        (65536. * lift / (1. + (lift - 1.) * v as f32 / 255.)).round() as u32
    });
    for pixel in rgb.chunks_exact_mut(3) {
        let gain = table[pixel[0].max(pixel[1]).max(pixel[2]) as usize];
        for channel in pixel {
            *channel = ((*channel as u32 * gain + 32768) >> 16) as u8;
        }
    }
}

/// Write the matching camera JPEG (empty on a miss) or the developed sRGB image.
/// RAW sensor dimensions are checked before allocating the decoded image.
pub fn run_worker(path: &Path, camera: bool) -> Result<(), String> {
    use rawler::{decoders::RawDecodeParams, imgop::develop::RawDevelop, rawsource::RawSource};
    if !crate::decode::is_raw(path) {
        return Err("RAW file required".into());
    }
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_INPUT {
        return Err("RAW file exceeds 512 MiB".into());
    }
    let source = RawSource::new(path).map_err(|e| e.to_string())?;
    let decoder = rawler::get_decoder(&source).map_err(|e| e.to_string())?;
    let params = RawDecodeParams::default();
    let dimensions = decoder
        .raw_image(&source, &params, true)
        .map_err(|e| e.to_string())?;
    if !valid_dimensions(dimensions.width, dimensions.height) {
        return Err("RAW dimensions exceed 80 MP or 20000 pixels per side".into());
    }
    if camera {
        use std::io::Write;
        let shape = dimensions
            .crop_area
            .or(dimensions.active_area)
            .map(|area| (area.d.w, area.d.h))
            .unwrap_or((dimensions.width, dimensions.height));
        if let Some(jpeg) = crate::embedded::select(source.buf(), Some(shape)) {
            let orientation = dimensions.orientation.to_u16();
            if (2..=8).contains(&orientation) {
                let img = crate::decode::decode_jpeg(jpeg.data).ok_or("invalid camera JPEG")?;
                return image::codecs::jpeg::JpegEncoder::new_with_quality(
                    std::io::stdout().lock(),
                    95,
                )
                .encode_image(&orient(img, orientation))
                .map_err(|e| e.to_string());
            }
            std::io::stdout()
                .lock()
                .write_all(jpeg.data)
                .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    drop(dimensions);
    let raw = decoder
        .raw_image(&source, &params, false)
        .map_err(|e| e.to_string())?;
    if !valid_dimensions(raw.width, raw.height) {
        return Err("RAW dimensions exceed limits".into());
    }
    let orientation = raw.orientation.to_u16();
    let developed = RawDevelop::default()
        .develop_intermediate(&raw)
        .map_err(|e| e.to_string())?;
    drop(raw);
    let rgb = developed
        .to_dynamic_image()
        .ok_or("RAW development produced no image")?
        .to_rgb8();
    let (width, height) = rgb.dimensions();
    let mut pixels = rgb.into_raw();
    if let Some(hist) = camera_histogram(source.buf(), width as usize, height as usize) {
        match_camera_tone(&mut pixels, &hist);
    }
    let img = image::DynamicImage::ImageRgb8(
        image::RgbImage::from_raw(width, height, pixels).ok_or("invalid RGB dimensions")?,
    );
    let img = orient(img, orientation);
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::stdout().lock(), 95)
        .encode_image(&img)
        .map_err(|e| e.to_string())
}

fn orient(image: image::DynamicImage, orientation: u16) -> image::DynamicImage {
    match orientation {
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.rotate90().fliph(),
        6 => image.rotate90(),
        7 => image.rotate90().flipv(),
        8 => image.rotate270(),
        _ => image,
    }
}

async fn decode_worker(path: &Path, camera: bool) -> io::Result<Bytes> {
    let mut command = tokio::process::Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command
        .arg("--decode-raw-worker")
        .arg(path)
        .args(camera.then_some("--camera"))
        .env("RAYON_NUM_THREADS", "2")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("RAW worker stdout unavailable"))?;
    let mut data = Vec::new();
    stdout
        .take(CACHE_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .await?;
    if data.len() > CACHE_BYTES {
        return Err(io::Error::other("RAW JPEG exceeds 96 MiB"));
    }
    let status = child.wait().await?;
    if camera && status.success() && data.is_empty() {
        return Ok(Bytes::new());
    }
    if !status.success() || !data.starts_with(&[0xff, 0xd8]) {
        return Err(io::Error::other("full-resolution RAW decoding failed"));
    }
    Ok(Bytes::from(data))
}

/// Dropping the response body drops its future and terminates any active worker.
/// Clients also send explicit cancellation because disconnect detection can be delayed.
/// The JPEG is yielded only when decoding and encoding have both succeeded.
struct RawBody {
    pending: Option<Pin<Box<dyn Future<Output = io::Result<Bytes>>>>>,
}

impl MessageBody for RawBody {
    type Error = io::Error;
    fn size(&self) -> BodySize {
        BodySize::Stream
    }
    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Bytes, Self::Error>>> {
        let Some(pending) = &mut self.pending else {
            return Poll::Ready(None);
        };
        match pending.as_mut().poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(result) => {
                self.pending = None;
                Poll::Ready(Some(result))
            }
        }
    }
}

/// GET /full/:path?camera=true returns a matching camera JPEG or 204.
/// The default develops the sensor data. Path failures have HTTP status codes,
/// worker failures terminate the JPEG stream so clients can retain their preview.
pub async fn serve_full_size(
    subpath: web::Path<String>,
    state: web::Data<AppState>,
    query: web::Query<FullSizeQuery>,
) -> HttpResponse {
    let (root, generation) = {
        let root = state.photos_dir.read().await;
        (
            root.clone(),
            state
                .dir_generation
                .load(std::sync::atomic::Ordering::SeqCst),
        )
    };
    let path = match paths::resolve_user_file(&root, &subpath).await {
        Ok(path) => path,
        Err(error) => return crate::handlers::path_error_response(error),
    };
    if !crate::decode::is_raw(&path) {
        return HttpResponse::UnsupportedMediaType().body("RAW file required");
    }
    let metadata = match tokio::fs::metadata(&path).await {
        Ok(metadata) => metadata,
        Err(_) => return HttpResponse::NotFound().finish(),
    };
    if metadata.len() > MAX_INPUT {
        return HttpResponse::PayloadTooLarge().finish();
    }
    let camera = query.camera;
    let key = CacheKey {
        camera,
        path: path.clone(),
        modified: metadata.modified().unwrap_or(std::time::UNIX_EPOCH),
        size: metadata.len(),
    };
    let current = move |state: &AppState| {
        state
            .dir_generation
            .load(std::sync::atomic::Ordering::SeqCst)
            == generation
    };
    if let Some(bytes) = state.full_size_cache.lock().await.get(&key) {
        return HttpResponse::Ok()
            .content_type("image/jpeg")
            .insert_header((header::CACHE_CONTROL, "private, no-cache"))
            .body(bytes);
    }
    let (job, mut cancelled) = if let Some(id) = &query.request_id {
        if uuid::Uuid::parse_str(id).is_err() {
            return HttpResponse::BadRequest().finish();
        }
        let receiver = match state
            .raw_jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .register(id)
        {
            Ok(receiver) => receiver,
            Err(()) => return HttpResponse::TooManyRequests().finish(),
        };
        (
            Some(JobGuard {
                id: id.clone(),
                jobs: state.raw_jobs.clone(),
            }),
            Some(receiver),
        )
    } else {
        (None, None)
    };
    let pending = async move {
        let _job = job;
        let decode = tokio::time::timeout(Duration::from_secs(90), async {
            let _permit = RAW_SLOT.acquire().await.map_err(io::Error::other)?;
            if !current(&state) {
                return Err(io::Error::other("photo library changed"));
            }
            if let Some(bytes) = state.full_size_cache.lock().await.get(&key) {
                return Ok(bytes);
            }
            let data = decode_worker(&path, camera).await?;
            let unchanged = tokio::fs::metadata(&path)
                .await
                .is_ok_and(|m| m.len() == key.size && m.modified().ok() == Some(key.modified));
            if !current(&state) || !unchanged {
                return Err(io::Error::other("photo changed during RAW decoding"));
            }
            if !data.is_empty() {
                state.full_size_cache.lock().await.insert(key, data.clone());
            }
            Ok(data)
        });
        let cancel = async {
            if let Some(receiver) = &mut cancelled {
                if !*receiver.borrow() {
                    let _ = receiver.changed().await;
                }
            } else {
                std::future::pending::<()>().await;
            }
        };
        let result = tokio::select! {
            result = decode => result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RAW decoding timed out"))?,
            _ = cancel => Err(io::Error::new(io::ErrorKind::Interrupted, "RAW request cancelled")),
        };
        if let Err(error) = &result {
            tracing::warn!("Full-size RAW: {error}");
        }
        result
    };
    if camera {
        return match pending.await {
            Ok(bytes) if !bytes.is_empty() => HttpResponse::Ok()
                .content_type("image/jpeg")
                .insert_header((header::CACHE_CONTROL, "private, no-cache"))
                .body(bytes),
            _ => HttpResponse::NoContent().finish(),
        };
    }
    let body = RawBody {
        pending: Some(Box::pin(pending)),
    };
    HttpResponse::Ok()
        .content_type("image/jpeg")
        .insert_header((header::CACHE_CONTROL, "private, no-cache"))
        .body(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(name: &str) -> CacheKey {
        CacheKey {
            camera: false,
            path: name.into(),
            modified: std::time::UNIX_EPOCH,
            size: 1,
        }
    }
    #[test]
    fn early_cancellation_is_observed_and_duplicate_active_ids_are_rejected() {
        let mut jobs = RawJobs::default();
        jobs.cancel("early");
        let receiver = jobs.register("early").unwrap();
        assert!(*receiver.borrow());
        assert!(jobs.register("early").is_err());
        let running = jobs.register("running").unwrap();
        assert!(!*running.borrow());
        jobs.cancel("running");
        assert!(*running.borrow());
    }

    #[test]
    fn dimension_limits_cover_empty_oversized_and_typical_sensors() {
        assert!(valid_dimensions(8256, 5504));
        assert!(!valid_dimensions(0, 20));
        assert!(!valid_dimensions(20001, 1));
        assert!(!valid_dimensions(10000, 10000));
    }
    #[test]
    fn cache_replaces_versions_and_evicts_the_least_recently_used() {
        let mut cache = FullSizeCache::default();
        cache.insert(key("a"), Bytes::from(vec![1; CACHE_BYTES / 2]));
        cache.insert(key("b"), Bytes::from(vec![2; CACHE_BYTES / 2]));
        assert!(cache.get(&key("a")).is_some());
        cache.insert(key("c"), Bytes::from_static(&[3]));
        assert!(cache.get(&key("b")).is_none());
        let mut changed = key("a");
        changed.size = 2;
        cache.insert(changed.clone(), Bytes::from_static(&[4]));
        assert!(cache.get(&key("a")).is_none());
        assert_eq!(cache.get(&changed).unwrap(), Bytes::from_static(&[4]));
        assert!(cache.bytes <= CACHE_BYTES);
    }
    #[test]
    fn camera_and_developed_jpegs_are_cached_separately() {
        let mut cache = FullSizeCache::default();
        let raw = key("photo");
        let camera = CacheKey {
            camera: true,
            ..raw.clone()
        };
        cache.insert(camera.clone(), Bytes::from_static(b"camera"));
        cache.insert(raw.clone(), Bytes::from_static(b"raw"));
        assert_eq!(cache.get(&camera).unwrap(), "camera");
        assert_eq!(cache.get(&raw).unwrap(), "raw");
    }
    #[test]
    fn all_exif_orientations_preserve_pixels() {
        let image = image::RgbImage::from_fn(3, 2, |x, y| image::Rgb([(y * 3 + x) as u8, 0, 0]));
        let expected = [
            vec![0, 1, 2, 3, 4, 5],
            vec![2, 1, 0, 5, 4, 3],
            vec![5, 4, 3, 2, 1, 0],
            vec![3, 4, 5, 0, 1, 2],
            vec![0, 3, 1, 4, 2, 5],
            vec![3, 0, 4, 1, 5, 2],
            vec![5, 2, 4, 1, 3, 0],
            vec![2, 5, 1, 4, 0, 3],
        ];
        for orientation in 1..=8 {
            let output =
                orient(image::DynamicImage::ImageRgb8(image.clone()), orientation).to_rgb8();
            assert_eq!(
                output.pixels().map(|p| p[0]).collect::<Vec<_>>(),
                expected[orientation as usize - 1]
            );
        }
    }
    #[tokio::test]
    async fn dropping_response_cancels_the_pending_job() {
        struct Dropped(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let guard = Dropped(cancelled.clone());
        let body = RawBody {
            pending: Some(Box::pin(async move {
                let _guard = guard;
                std::future::pending::<()>().await;
                Ok(Bytes::new())
            })),
        };
        drop(body);
        assert!(cancelled.load(std::sync::atomic::Ordering::SeqCst));
    }
}

#[test]
fn camera_tone_preserves_endpoints_hue_and_unreliable_scenes() {
    let mut rgb = [80, 40, 20].repeat(100);
    rgb.extend([0, 0, 0, 255, 200, 180]);
    let original = rgb.clone();
    for reference in [0, 40, 255] {
        match_camera_tone(&mut rgb, &luma_histogram(&[reference; 300]));
        assert_eq!(rgb, original);
    }
    match_camera_tone(&mut rgb, &luma_histogram(&[170; 300]));
    assert!(rgb[0] > 80 && rgb[0] <= 176);
    assert!((rgb[0] as i32 - 2 * rgb[1] as i32).abs() <= 1);
    assert_eq!(rgb[300..], original[300..]);
}
