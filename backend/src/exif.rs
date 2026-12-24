use crate::models::ExifData;
use crate::process::BoundedCommand;
use serde_json::Value;
use std::{path::Path, process::Command};

/// 将EXIF有理数转换为f64
fn rational_to_f64(r: &exif::Rational) -> f64 {
    if r.denom == 0 {
        0.0
    } else {
        r.num as f64 / r.denom as f64
    }
}

/// 提取GPS坐标
fn gps_coord(field: &exif::Field, ref_field: Option<&exif::Field>) -> Option<f64> {
    if let exif::Value::Rational(ref v) = field.value {
        if v.len() >= 3 {
            let deg = rational_to_f64(&v[0]);
            let min = rational_to_f64(&v[1]);
            let sec = rational_to_f64(&v[2]);
            let mut c = deg + min / 60.0 + sec / 3600.0;
            if let Some(rf) = ref_field {
                let s = rf.display_value().to_string();
                if s.contains('S') || s.contains('W') {
                    c = -c;
                }
            }
            return Some((c * 1_000_000.0).round() / 1_000_000.0);
        }
    }
    None
}

fn has_display_exif(d: &ExifData) -> bool {
    d.date_taken.is_some()
        || d.make.is_some()
        || d.model.is_some()
        || d.lens_model.is_some()
        || d.software.is_some()
        || d.iso.is_some()
        || d.exposure_time.is_some()
        || d.f_number.is_some()
        || d.focal_length.is_some()
        || d.focal_length_35mm.is_some()
        || d.gps_altitude.is_some()
        || d.gps_altitude_ref.is_some()
        || d.gps_lat.is_some()
        || d.gps_lat_ref.is_some()
        || d.gps_lon.is_some()
        || d.gps_lon_ref.is_some()
        || d.gps_date_stamp.is_some()
        || d.gps_time_stamp.is_some()
        || d.gps_version_id.is_some()
        || d.gps_map_datum.is_some()
        || d.flash.is_some()
        || d.white_balance.is_some()
        || d.metering_mode.is_some()
        || d.exposure_bias.is_some()
}

fn value_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn value_u32(v: &Value) -> Option<u32> {
    v.as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| v.as_str()?.trim().parse().ok())
}

fn value_f64(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

fn numeric_mm(raw: &str) -> Option<f64> {
    let mut start = None;
    let mut end = 0usize;
    for (idx, ch) in raw.char_indices() {
        if start.is_none() && (ch.is_ascii_digit() || ch == '.' || ch == '-') {
            start = Some(idx);
        }
        if start.is_some() {
            if ch.is_ascii_digit() || ch == '.' || ch == '-' {
                end = idx + ch.len_utf8();
            } else {
                break;
            }
        }
    }
    raw.get(start?..end)?.parse::<f64>().ok()
}

fn canon_crop_factor(model: &str) -> Option<f64> {
    let m = model.to_ascii_lowercase();
    if m.contains("eos 60d")
        || m.contains("eos 70d")
        || m.contains("eos 80d")
        || m.contains("eos 90d")
        || m.contains("eos 7d")
        || m.contains("eos 7d mark ii")
        || m.contains("eos rebel")
        || m.contains("eos kiss")
        || m.contains("eos m")
        || m.contains("eos r7")
        || m.contains("eos r10")
        || m.contains("eos r50")
        || m.contains("eos r100")
    {
        return Some(1.6);
    }
    if m.contains("eos r")
        || m.contains("eos 6d")
        || m.contains("eos 5d")
        || m.contains("eos 1d x")
        || m.contains("eos-1d x")
    {
        return Some(1.0);
    }
    None
}

fn inferred_crop_factor(make: Option<&str>, model: Option<&str>) -> Option<f64> {
    let make = make.unwrap_or_default().to_ascii_lowercase();
    let model = model?;
    if make.contains("canon") || model.to_ascii_lowercase().contains("canon") {
        return canon_crop_factor(model);
    }
    None
}

fn infer_focal_length_35mm(d: &ExifData) -> Option<String> {
    let focal = numeric_mm(d.focal_length.as_deref()?)?;
    let crop = inferred_crop_factor(d.make.as_deref(), d.model.as_deref())?;
    if !crop.is_finite() || crop <= 0.0 {
        return None;
    }
    Some(format!("{:.1} mm", focal * crop))
}

fn first_string(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(value_string))
}

fn first_u32(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u32> {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(value_u32))
}

fn first_f64(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    keys.iter()
        .find_map(|key| obj.get(*key).and_then(value_f64))
}

fn format_seconds(raw: String) -> String {
    if raw.contains('/') || raw.ends_with('s') {
        return raw;
    }

    match raw.parse::<f64>() {
        Ok(v) if v >= 1.0 => format!("{:.1}s", v),
        Ok(v) if v > 0.0 => format!("1/{}s", (1.0 / v).round() as u32),
        _ => raw,
    }
}

fn format_f_number(raw: String) -> String {
    if raw.starts_with("f/") {
        raw
    } else {
        match raw.parse::<f64>() {
            Ok(v) => format!("f/{:.1}", v),
            Err(_) => raw,
        }
    }
}

fn format_ev(raw: String) -> String {
    if raw.contains("EV") {
        raw
    } else {
        match raw.parse::<f64>() {
            Ok(v) => format!("{:+.1} EV", v),
            Err(_) => raw,
        }
    }
}

fn extract_exif_with_exiftool(path: &Path) -> Option<ExifData> {
    let output = Command::new("exiftool")
        .args([
            "-j",
            "-DateTimeOriginal",
            "-CreateDate",
            "-ModifyDate",
            "-Make",
            "-Model",
            "-LensModel",
            "-Lens",
            "-ISO",
            "-ExposureTime",
            "-FNumber",
            "-FocalLength",
            "-FocalLengthIn35mmFormat",
            "-ExifImageWidth",
            "-ExifImageHeight",
            "-ImageWidth",
            "-ImageHeight",
            "-GPSLatitude",
            "-GPSLatitudeRef",
            "-GPSLongitude",
            "-GPSLongitudeRef",
            "-GPSAltitude",
            "-GPSAltitudeRef",
            "-GPSDateStamp",
            "-GPSTimeStamp",
            "-GPSVersionID",
            "-GPSMapDatum",
            "-Flash",
            "-WhiteBalance",
            "-MeteringMode",
            "-ExposureCompensation",
            "-Software",
        ])
        .arg(path)
        .bounded_output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let docs: Vec<Value> = serde_json::from_slice(&output.stdout).ok()?;
    let obj = docs.first()?.as_object()?;
    let mut d = ExifData::default();

    d.date_taken = first_string(obj, &["DateTimeOriginal", "CreateDate", "ModifyDate"]);
    d.make = first_string(obj, &["Make"]);
    d.model = first_string(obj, &["Model"]);
    d.software = first_string(obj, &["Software"]);
    d.lens_model = first_string(obj, &["LensModel", "Lens"]);
    d.iso = first_string(obj, &["ISO"]);
    d.exposure_time = first_string(obj, &["ExposureTime"]).map(format_seconds);
    d.f_number = first_string(obj, &["FNumber"]).map(format_f_number);
    d.focal_length = first_string(obj, &["FocalLength"]);
    d.focal_length_35mm = first_string(obj, &["FocalLengthIn35mmFormat"]);
    if d.focal_length_35mm.is_none() {
        d.focal_length_35mm = infer_focal_length_35mm(&d);
    }
    d.image_width = first_u32(obj, &["ExifImageWidth", "ImageWidth"]);
    d.image_height = first_u32(obj, &["ExifImageHeight", "ImageHeight"]);
    d.gps_altitude = first_f64(obj, &["GPSAltitude"]);
    d.gps_altitude_ref = first_string(obj, &["GPSAltitudeRef"]);
    d.gps_lat = first_f64(obj, &["GPSLatitude"]);
    d.gps_lat_ref = first_string(obj, &["GPSLatitudeRef"]);
    d.gps_lon = first_f64(obj, &["GPSLongitude"]);
    d.gps_lon_ref = first_string(obj, &["GPSLongitudeRef"]);
    d.gps_date_stamp = first_string(obj, &["GPSDateStamp"]);
    d.gps_time_stamp = first_string(obj, &["GPSTimeStamp"]);
    d.gps_version_id = first_string(obj, &["GPSVersionID"]);
    d.gps_map_datum = first_string(obj, &["GPSMapDatum"]);
    d.flash = first_string(obj, &["Flash"]);
    d.white_balance = first_string(obj, &["WhiteBalance"]);
    d.metering_mode = first_string(obj, &["MeteringMode"]);
    d.exposure_bias = first_string(obj, &["ExposureCompensation"]).map(format_ev);

    has_display_exif(&d).then_some(d)
}

// CR3 stores the camera, exposure and GPS directories as separate TIFF boxes.
// Wrap child directories in a root IFD so the shared EXIF reader resolves tag contexts.
fn cr3_directories(file: &mut std::fs::File) -> Option<Vec<exif::Exif>> {
    use std::io::Read;
    let mut prefix = Vec::new();
    file.take(128 * 1024).read_to_end(&mut prefix).ok()?;
    if prefix.get(4..12)? != b"ftypcrx " {
        return None;
    }
    let directory = |name: &[u8], pointer: Option<u16>| -> Option<exif::Exif> {
        let offset = memchr::memmem::find(&prefix, name)?.checked_sub(4)?;
        let size = u32::from_be_bytes(prefix.get(offset..offset + 4)?.try_into().ok()?) as usize;
        let mut tiff = prefix.get(offset + 8..offset.checked_add(size)?)?.to_vec();
        if tiff.get(..4)? != b"II*\0" {
            return None;
        }
        if let Some(tag) = pointer {
            let original: [u8; 4] = tiff.get(4..8)?.try_into().ok()?;
            let root = tiff.len() as u32;
            tiff[4..8].copy_from_slice(&root.to_le_bytes());
            tiff.extend_from_slice(&1u16.to_le_bytes());
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&4u16.to_le_bytes());
            tiff.extend_from_slice(&1u32.to_le_bytes());
            tiff.extend_from_slice(&original);
            tiff.extend_from_slice(&0u32.to_le_bytes());
        }
        partial_exif(exif::Reader::new().continue_on_error(true).read_raw(tiff))
    };
    let mut dirs = vec![directory(b"CMT1", None)?, directory(b"CMT2", Some(0x8769))?];
    dirs.extend(directory(b"CMT4", Some(0x8825)));
    Some(dirs)
}

fn partial_exif(result: Result<exif::Exif, exif::Error>) -> Option<exif::Exif> {
    result.or_else(|e| e.distill_partial_result(|_| {})).ok()
}

// Read the leading TIFF directories only. Some cameras use a different magic
// number, or store the EXIF directory inside a JPEG in the RAW container.
fn raw_directories(
    path: &Path,
    file: &mut std::fs::File,
) -> Option<(Vec<exif::Exif>, Option<(u32, u32)>)> {
    use std::io::{Read, Seek, SeekFrom};
    if path.extension()?.eq_ignore_ascii_case("cr3") {
        return Some((cr3_directories(file)?, None));
    }
    let mut data = Vec::new();
    file.take(1024 * 1024).read_to_end(&mut data).ok()?;
    let word = |b: &[u8]| -> Option<u32> { Some(u32::from_be_bytes(b.try_into().ok()?)) };
    if data.starts_with(b"FUJIFILMCCD-RAW ") {
        let start = word(data.get(84..88)?)? as usize;
        let exif = partial_exif(
            exif::Reader::new()
                .continue_on_error(true)
                .read_from_container(&mut std::io::Cursor::new(data.get(start..)?)),
        )?;
        // RAF crop dimensions are stored as height, width, separately from the preview.
        let crop = (|| {
            file.seek(SeekFrom::Start(word(data.get(92..96)?)? as u64))
                .ok()?;
            let mut entries = Vec::new();
            file.take(65536).read_to_end(&mut entries).ok()?;
            let mut rest = entries.get(4..)?;
            for _ in 0..word(entries.get(..4)?)?.min(4000) {
                let tag = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?);
                let len = u16::from_be_bytes(rest.get(2..4)?.try_into().ok()?) as usize;
                if tag == 0x111 && len == 4 {
                    let v = word(rest.get(4..8)?)?;
                    return Some((v & 0xffff, v >> 16));
                }
                rest = rest.get(4 + len..)?;
            }
            None
        })();
        return Some((vec![exif], crop));
    }
    let panasonic = data.starts_with(b"IIU\0");
    match data.get(..4)? {
        b"IIRO" | b"IIRS" | b"IIU\0" => data[2..4].copy_from_slice(&[42, 0]),
        b"MMOR" | b"MMSR" => data[2..4].copy_from_slice(&[0, 42]),
        b"II*\0" | b"MM\0*" => (),
        _ => return None,
    }
    let read = |data| partial_exif(exif::Reader::new().continue_on_error(true).read_raw(data));
    let root = read(data.clone())?;
    let tag = |id| root.get_field(exif::Tag(exif::Context::Tiff, id), exif::In::PRIMARY);
    let number = |id| tag(id)?.value.get_uint(0);
    let crop = if panasonic {
        Some((
            number(7)?.checked_sub(number(5)?)?,
            number(6)?.checked_sub(number(4)?)?,
        ))
    } else if root
        .get_field(exif::Tag::PixelXDimension, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .is_some_and(|w| w >= 400)
    {
        None
    } else {
        // The first directory of NEF and DNG often describes a tiny thumbnail.
        let mut largest = None;
        if let Some(offsets) = tag(0x14a) {
            for offset in (0..8).filter_map(|i| offsets.value.get_uint(i)) {
                if offset < 8 || offset as usize >= data.len() {
                    continue;
                }
                let bytes = if root.little_endian() {
                    offset.to_le_bytes()
                } else {
                    offset.to_be_bytes()
                };
                data[4..8].copy_from_slice(&bytes);
                if let Some(dir) = read(data.clone()) {
                    let value = |key| dir.get_field(key, exif::In::PRIMARY)?.value.get_uint(0);
                    if let (Some(w), Some(h)) =
                        (value(exif::Tag::ImageWidth), value(exif::Tag::ImageLength))
                    {
                        if crate::full_size::valid_dimensions(w as usize, h as usize)
                            && largest.is_none_or(|(x, y)| w * h > x * y)
                        {
                            largest = Some((w, h));
                        }
                    }
                }
            }
        }
        largest
    };
    Some((vec![root], crop))
}

pub fn extract_exif(path: &Path) -> (ExifData, i64) {
    use std::io::Seek;
    let Ok(mut file) = std::fs::File::open(path) else {
        return (ExifData::default(), 0);
    };
    let raw = crate::decode::is_raw(path);
    let (dirs, raw_shape) = raw
        .then(|| raw_directories(path, &mut file))
        .flatten()
        .filter(|(dirs, _)| {
            dirs.iter().any(|e| {
                e.get_field(exif::Tag::Model, exif::In::PRIMARY).is_some()
                    && e.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
                        .is_some()
            }) || dirs.len() > 1
        })
        .unwrap_or_else(|| {
            let _ = file.rewind();
            let exif = partial_exif(
                exif::Reader::new()
                    .continue_on_error(true)
                    .read_from_container(&mut std::io::BufReader::new(file)),
            );
            (exif.into_iter().collect(), None)
        });
    let get_any = |tag| {
        dirs.iter()
            .find_map(|e| e.get_field(tag, exif::In::PRIMARY))
            .or_else(|| dirs.iter().flat_map(|e| e.fields()).find(|f| f.tag == tag))
    };
    // 移除null字节和周围的引号/空格
    let clean = |s: String| -> String {
        s.chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim_matches(|c: char| c == '"' || c == ' ' || c == ',')
            .to_string()
    };
    let get_str = |tag| get_any(tag).map(|f| clean(f.display_value().to_string()));
    let mut d = ExifData::default();

    d.date_taken = get_str(exif::Tag::DateTimeOriginal).or_else(|| get_str(exif::Tag::DateTime));
    d.make = get_str(exif::Tag::Make);
    d.model = get_str(exif::Tag::Model);
    d.software = get_str(exif::Tag::Software);
    d.lens_model = get_str(exif::Tag::LensModel).or_else(|| get_str(exif::Tag::LensSpecification));
    d.iso = get_str(exif::Tag::PhotographicSensitivity);
    if d.iso.is_none()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rw2"))
    {
        d.iso = get_any(exif::Tag(exif::Context::Tiff, 0x17))
            .and_then(|f| f.value.get_uint(0))
            .map(|value| value.to_string());
    }

    // 曝光时间 → "1/250s" or "2s"
    if let Some(f) = get_any(exif::Tag::ExposureTime) {
        if let exif::Value::Rational(ref v) = f.value {
            if let Some(r) = v.first() {
                let val = rational_to_f64(r);
                d.exposure_time = Some(if val >= 1.0 {
                    format!("{:.1}s", val)
                } else {
                    format!("1/{}s", (1.0 / val).round() as u32)
                });
            }
        }
    }

    // f 值
    if let Some(f) = get_any(exif::Tag::FNumber) {
        if let exif::Value::Rational(ref v) = f.value {
            if let Some(r) = v.first() {
                d.f_number = Some(format!("f/{:.1}", rational_to_f64(r)));
            }
        }
    }

    // 焦距
    if let Some(f) = get_any(exif::Tag::FocalLength) {
        if let exif::Value::Rational(ref v) = f.value {
            if let Some(r) = v.first() {
                d.focal_length = Some(format!("{:.1} mm", rational_to_f64(r)));
            }
        }
    }

    d.focal_length_35mm =
        get_any(exif::Tag::FocalLengthIn35mmFilm).map(|f| format!("{} mm", f.display_value()));
    if d.focal_length_35mm.is_none() {
        d.focal_length_35mm = infer_focal_length_35mm(&d);
    }

    // 图像尺寸
    fn read_u32(f: &exif::Field) -> Option<u32> {
        match &f.value {
            exif::Value::Long(v) => v.first().copied(),
            exif::Value::Short(v) => v.first().map(|&x| x as u32),
            _ => None,
        }
    }
    d.image_width = get_any(exif::Tag::PixelXDimension)
        .or_else(|| get_any(exif::Tag::ImageWidth))
        .and_then(read_u32);
    d.image_height = get_any(exif::Tag::PixelYDimension)
        .or_else(|| get_any(exif::Tag::ImageLength))
        .and_then(read_u32);

    if let Some((w, h)) =
        raw_shape.filter(|&(w, h)| crate::full_size::valid_dimensions(w as usize, h as usize))
    {
        if d.image_width.unwrap_or_default() <= w {
            d.image_width = Some(w);
            d.image_height = Some(h);
        }
    }
    if raw && d.image_width.is_some_and(|w| w < 400) {
        d.image_width = None;
        d.image_height = None;
    }

    // GPS
    d.gps_lat_ref = get_str(exif::Tag::GPSLatitudeRef);
    d.gps_lat = get_any(exif::Tag::GPSLatitude)
        .and_then(|f| gps_coord(f, get_any(exif::Tag::GPSLatitudeRef)));
    d.gps_lon_ref = get_str(exif::Tag::GPSLongitudeRef);
    d.gps_lon = get_any(exif::Tag::GPSLongitude)
        .and_then(|f| gps_coord(f, get_any(exif::Tag::GPSLongitudeRef)));
    d.gps_altitude_ref = get_str(exif::Tag::GPSAltitudeRef);
    d.gps_altitude = get_any(exif::Tag::GPSAltitude).and_then(|f| {
        if let exif::Value::Rational(ref v) = f.value {
            v.first().map(rational_to_f64).map(|alt| {
                let below_sea_level = get_any(exif::Tag::GPSAltitudeRef)
                    .map(|rf| rf.display_value().to_string())
                    .map(|s| s.contains("below") || s.trim() == "1")
                    .unwrap_or(false);
                if below_sea_level {
                    -alt
                } else {
                    alt
                }
            })
        } else {
            None
        }
    });
    d.gps_date_stamp = get_str(exif::Tag::GPSDateStamp);
    d.gps_time_stamp = get_str(exif::Tag::GPSTimeStamp);
    d.gps_version_id = get_str(exif::Tag::GPSVersionID);
    d.gps_map_datum = get_str(exif::Tag::GPSMapDatum);

    // 闪光灯
    d.flash = get_str(exif::Tag::Flash);

    // 白平衡
    d.white_balance =
        get_any(exif::Tag::WhiteBalance).map(|f| match f.display_value().to_string().trim() {
            "0" => "Auto".into(),
            "1" => "Manual".into(),
            s => s.to_string(),
        });

    // 曝光补偿
    if let Some(f) = get_any(exif::Tag::ExposureBiasValue) {
        if let exif::Value::SRational(ref v) = f.value {
            if let Some(r) = v.first() {
                let val = r.num as f64 / r.denom as f64;
                d.exposure_bias = Some(format!("{:+.1} EV", val));
            }
        }
    }

    // 测光方式
    d.metering_mode = get_str(exif::Tag::MeteringMode);

    if !has_display_exif(&d) {
        if let Some(fallback) = extract_exif_with_exiftool(path) {
            let sort_key = date_to_sort_key(fallback.date_taken.as_deref());
            return (fallback, sort_key);
        }
    } else if d.focal_length_35mm.is_none() {
        if let Some(fallback) = extract_exif_with_exiftool(path) {
            d.focal_length_35mm = fallback.focal_length_35mm;
        }
    }

    // 排序用的时间戳
    let sort_key = date_to_sort_key(d.date_taken.as_deref());

    (d, sort_key)
}

/// 将日期字符串 "2023:07:14 15:30:22" 转换为排序用的i64: 20230714153022
pub fn date_to_sort_key(s: Option<&str>) -> i64 {
    let s = match s {
        Some(s) => s.trim_matches('"'),
        None => return 0,
    };
    s.chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// ExifTool 的可选功能在进程启动后首次探测时确定。
pub fn exiftool_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        std::process::Command::new("exiftool")
            .arg("-ver")
            .bounded_output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}
