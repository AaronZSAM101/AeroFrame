//! Shared camera JPEG selection for RAW thumbnails, previews and actual-size viewing.
use std::{io::Read, path::Path};

pub(crate) struct Jpeg<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
}

// Walk segment lengths before looking for EOI, since APP1 can contain a nested thumbnail.
// Accept only 8-bit sequential or progressive JPEG, never lossless sensor strips.
fn parse(data: &[u8]) -> Option<Jpeg<'_>> {
    let mut pos = 2;
    let mut shape = None;
    for _ in 0..128 {
        if *data.get(pos)? != 0xff {
            return None;
        }
        pos += 1;
        while *data.get(pos)? == 0xff {
            pos += 1;
        }
        let marker = data[pos];
        pos += 1;
        let len = u16::from_be_bytes(data.get(pos..pos + 2)?.try_into().ok()?) as usize;
        if len < 2 {
            return None;
        }
        let segment = data.get(pos..pos + len)?;
        pos += len;
        match marker {
            0xc0..=0xc2 if shape.is_none() && *segment.get(2)? == 8 => {
                let h = u16::from_be_bytes(segment.get(3..5)?.try_into().ok()?) as usize;
                let w = u16::from_be_bytes(segment.get(5..7)?.try_into().ok()?) as usize;
                if !crate::full_size::valid_dimensions(w, h) {
                    return None;
                }
                shape = Some((w, h));
            }
            0xda => {
                let (width, height) = shape?;
                let end = pos + memchr::memmem::find(&data[pos..], &[0xff, 0xd9])? + 2;
                return Some(Jpeg {
                    data: &data[..end],
                    width,
                    height,
                });
            }
            0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => (),
            _ => return None,
        }
    }
    None
}

pub(crate) fn select(data: &[u8], exact: Option<(usize, usize)>) -> Option<Jpeg<'_>> {
    select_for(data, exact, 1440)
}

fn select_for(data: &[u8], exact: Option<(usize, usize)>, target: usize) -> Option<Jpeg<'_>> {
    memchr::memmem::find_iter(data, &[0xff, 0xd8, 0xff])
        .take(512)
        .filter_map(|offset| parse(&data[offset..]))
        .filter(|j| match exact {
            Some(shape) => (j.width, j.height) == shape,
            None => j.width.max(j.height) >= 400,
        })
        .max_by_key(|j| {
            let side = j.width.max(j.height);
            // Smallest sufficient JPEG, otherwise the largest available.
            (
                side >= target,
                if side >= target { 20000 - side } else { side },
            )
        })
}

pub(crate) fn preview(path: &Path, target: usize) -> Option<Vec<u8>> {
    let mut prefix = Vec::new();
    let mut file = std::fs::File::open(path).ok()?;
    // Some containers store a tiny thumbnail first and a usable JPEG after the sensor data.
    // Extend the search only when the previous window did not contain a suitable image.
    for limit in [1, 8, 32] {
        let bytes = limit * 1024 * 1024;
        (&mut file)
            .take((bytes - prefix.len()) as u64)
            .read_to_end(&mut prefix)
            .ok()?;
        let last = prefix.len() < bytes || limit == 32;
        if let Some(jpeg) = select_for(&prefix, None, target) {
            let side = jpeg.width.max(jpeg.height);
            if side >= target || last || (limit == 8 && side >= 1440) {
                return Some(jpeg.data.to_vec());
            }
        }
        if last {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut data = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut data)
            .encode_image(&image::RgbImage::new(w, h))
            .unwrap();
        data
    }
    #[test]
    fn every_supported_raw_extension_uses_the_same_preview_and_scaler() {
        let jpeg = jpeg(1600, 200);
        for extension in crate::decode::RAW_EXTS {
            let path = std::env::temp_dir().join(format!("{}.{}", uuid::Uuid::new_v4(), extension));
            std::fs::write(&path, [b"container".as_slice(), &jpeg].concat()).unwrap();
            let preview = crate::decode::resized_jpeg(&path, 2400, 88).unwrap();
            let thumb = crate::decode::resized_jpeg(&path, 400, 82).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(preview, jpeg);
            assert_eq!(parse(&thumb).unwrap().width, 400);
        }
    }
    #[test]
    fn select_by_dimensions_and_skip_incomplete_data() {
        let small = jpeg(640, 40);
        let screen = jpeg(1600, 40);
        let full = jpeg(3200, 40);
        let bytes = [small.as_slice(), &full, &screen].concat();
        assert_eq!(select(&bytes, None).unwrap().data, screen);
        assert_eq!(select_for(&bytes, None, 2400).unwrap().data, full);
        assert_eq!(select_for(&bytes, None, 400).unwrap().data, small);
        assert_eq!(select(&bytes, Some((3200, 40))).unwrap().data, full);
        assert!(select(&bytes, Some((3200, 41))).is_none());
        assert!(select(&full[..full.len() - 1], None).is_none());
        assert!(select(&[255, 216, 255, 255], None).is_none());
    }
}
