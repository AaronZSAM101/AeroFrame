//! RAW previews share a native JPEG reader with full-size viewing. ExifTool handles other layouts.
use crate::process::BoundedCommand;
use std::path::Path;
use std::process::Command;

use image::DynamicImage;

/// 当作 RAW 处理的扩展名（小写，不含点）
pub const RAW_EXTS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "dng", "iiq", "kdc", "mrw", "nef", "nrw", "orf", "pef", "raf",
    "raw", "rw2", "sr2", "srf", "x3f",
];

pub fn is_raw(path: &Path) -> bool {
    let ext = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => ext.to_ascii_lowercase(),
        None => return false,
    };
    RAW_EXTS.contains(&ext.as_str())
}

/// 读出一张照片可用于渲染的位图。RAW 走内嵌预览，其余交给 image。
pub static IMAGE_TASK_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

fn decode_reader<R: std::io::BufRead + std::io::Seek>(
    reader: image::io::Reader<R>,
) -> Option<DynamicImage> {
    let format = reader.format()?;
    let mut input = reader.into_inner();
    let start = input.stream_position().ok()?;
    let (width, height) = image::io::Reader::with_format(&mut input, format)
        .into_dimensions()
        .ok()?;
    input.seek(std::io::SeekFrom::Start(start)).ok()?;
    if u64::from(width) * u64::from(height) > 80_000_000 {
        return None;
    }
    let mut reader = image::io::Reader::with_format(input, format);
    let mut limits = image::io::Limits::default();
    limits.max_image_width = Some(20000);
    limits.max_image_height = Some(20000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

pub fn open_image(path: &Path) -> Option<DynamicImage> {
    open_image_as(path, path)
}

fn open_image_as(path: &Path, original: &Path) -> Option<DynamicImage> {
    static SLOTS: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
    static WAKE: std::sync::Condvar = std::sync::Condvar::new();
    let mut active = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    while *active >= 4 {
        active = WAKE.wait(active).unwrap_or_else(|e| e.into_inner());
    }
    *active += 1;
    drop(active);
    struct Permit;
    impl Drop for Permit {
        fn drop(&mut self) {
            *SLOTS.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            WAKE.notify_one();
        }
    }
    let _permit = Permit;

    if !is_raw(original) {
        return decode_reader(
            image::io::Reader::open(path)
                .ok()?
                .with_guessed_format()
                .ok()?,
        );
    }
    if let Some(img) = embedded_preview(path) {
        return Some(img);
    }
    // 扩展名是 RAW 却读不到内嵌预览时按文件内容再试一次：
    // image::open 用扩展名选解码器，`.CR2` 这种它直接拒收，
    // 而导出改名、云盘里塞个 JPEG 的情况其实是有像素的。
    decode_reader(
        image::io::Reader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?,
    )
}

pub(crate) fn decode_jpeg(bytes: &[u8]) -> Option<DynamicImage> {
    decode_reader(image::io::Reader::with_format(
        std::io::Cursor::new(bytes),
        image::ImageFormat::Jpeg,
    ))
}

// Average pixels directly into the output grid. Adam7 passes visit the same grid
// in a different order. At 2400² the sums use at most 88 MiB, RGB uses 17 MiB.
fn png_thumbnail(path: &Path, side: usize) -> Option<DynamicImage> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    decoder.set_limits(png::Limits {
        bytes: 64 * 1024 * 1024,
    });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width as usize, info.height as usize);
    if side == 0 || side > 2400 || w.max(h) > 20000 || w * h > 80_000_000 || w.min(h) == 0 {
        return None;
    }
    let edge = w.max(h);
    let side = side.min(edge);
    let width = ((w * side + edge / 2) / edge).max(1);
    let height = ((h * side + edge / 2) / edge).max(1);
    let channels = reader.output_color_type().0.samples();
    let mut sums = vec![[0u32; 4]; width * height];
    let passes: &[(usize, usize, usize, usize)] = if info.interlaced {
        &[
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
    } else {
        &[(0, 0, 1, 1)]
    };
    for &(x0, y0, dx, dy) in passes {
        if x0 >= w {
            continue;
        }
        for y in (y0..h).step_by(dy) {
            let row = reader.next_row().ok()??;
            if row.data().len() != (w - x0).div_ceil(dx) * channels {
                return None;
            }
            let base = (y * height / h) * width;
            for (x, pixel) in (x0..w).step_by(dx).zip(row.data().chunks_exact(channels)) {
                let bucket = &mut sums[base + x * width / w];
                let rgb = if channels < 3 {
                    [pixel[0]; 3]
                } else {
                    [pixel[0], pixel[1], pixel[2]]
                };
                for c in 0..3 {
                    bucket[c] += u32::from(rgb[c]);
                }
                bucket[3] += 1;
            }
        }
    }
    reader.finish().ok()?;
    let image = image::RgbImage::from_fn(width as u32, height as u32, |x, y| {
        let [r, g, b, n] = sums[y as usize * width + x as usize];
        image::Rgb([r, g, b].map(|v| ((v + n / 2) / n) as u8))
    });
    Some(DynamicImage::ImageRgb8(image))
}

/// Decode at the nearest supported JPEG scale before the final resize.
pub(crate) fn resized_jpeg(path: &Path, side: u16, quality: u8) -> Option<Vec<u8>> {
    resized_jpeg_as(path, path, side, quality)
}

// 回收站使用无扩展名的存储名，原文件名只参与格式判断。
pub(crate) fn resized_jpeg_as(
    path: &Path,
    original: &Path,
    side: u16,
    quality: u8,
) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    let mut scaled = None;
    if is_raw(original) {
        if let Some(bytes) = crate::embedded::preview(path, side as usize) {
            if let Ok(mut decoder) = image::codecs::jpeg::JpegDecoder::new(bytes.as_slice()) {
                let (w, h) = decoder.dimensions();
                if !crate::full_size::valid_dimensions(w as usize, h as usize) {
                    return None;
                }
                // A slightly larger camera JPEG avoids a second lossy encode.
                let passthrough = if side == 400 { 400 } else { 2400 };
                if w.max(h) <= passthrough {
                    return Some(bytes);
                }
                if decoder.scale(side, side).is_ok() {
                    scaled = DynamicImage::from_decoder(decoder).ok();
                }
            }
        }
    }
    if original
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        let (width, height) = image::io::Reader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()?;
        if u64::from(width) * u64::from(height) > 16_000_000 {
            scaled = Some(png_thumbnail(path, side as usize)?);
        }
    }
    let img = scaled.or_else(|| open_image_as(path, original))?;
    let side = u32::from(side);
    let mut buf = Vec::new();
    let output = if img.width().max(img.height()) <= side {
        img
    } else {
        img.thumbnail(side, side)
    };
    output
        .write_to(
            &mut std::io::Cursor::new(&mut buf),
            image::ImageOutputFormat::Jpeg(quality),
        )
        .ok()?;
    Some(buf)
}

fn embedded_preview(path: &Path) -> Option<DynamicImage> {
    if let Some(img) = crate::embedded::preview(path, 1440).and_then(|data| decode_jpeg(&data)) {
        return Some(img);
    }
    for tag in [
        "-PreviewImage",
        "-JpgFromRaw",
        "-OtherImage",
        "-ThumbnailImage",
    ] {
        if let Some(img) = exiftool_binary(path, tag).and_then(|bytes| decode_jpeg(&bytes)) {
            return Some(img);
        }
    }
    None
}

fn exiftool_binary(path: &Path, tag: &str) -> Option<Vec<u8>> {
    let output = Command::new("exiftool")
        .arg("-b")
        .arg("-q")
        .arg(tag)
        .arg(path)
        .bounded_output()
        .ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    Some(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_oversized_dimensions_before_decoding() {
        let path = std::env::temp_dir().join(format!("pv-size-{}.png", uuid::Uuid::new_v4()));
        image::DynamicImage::new_rgb8(20001, 1).save(&path).unwrap();
        assert!(open_image(&path).is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn streaming_rgba_preserves_area_averages_and_limits() {
        let path = std::env::temp_dir().join(format!("pv-png-{}.png", uuid::Uuid::new_v4()));
        image::RgbaImage::from_fn(8, 4, |x, y| {
            image::Rgba([(x * 10) as u8, (y * 20) as u8, 80, 255])
        })
        .save(&path)
        .unwrap();
        let img = png_thumbnail(&path, 2).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (2, 1));
        assert_eq!(img.get_pixel(1, 0).0, [55, 30, 80]);
        assert!(png_thumbnail(&path, 2401).is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn recognises_raw_by_extension() {
        assert!(is_raw(Path::new("a/b/x.CR3")));
        assert!(is_raw(Path::new("shot.dng")));
        assert!(!is_raw(Path::new("shot.jpg")));
        assert!(!is_raw(Path::new("noextension")));
    }
}
