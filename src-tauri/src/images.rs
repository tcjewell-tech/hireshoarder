//! Downloaded images: format detection, decoding, thumbnails and the in-memory cache.
//! No network and no file access here.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex, MutexGuard};

use image::{DynamicImage, ImageFormat, ImageReader};
use reqwest::Url;
use serde::Serialize;

use crate::output::sanitize_stem;

/// Longest side of a preview, in pixels.
pub const THUMBNAIL_SIZE: u32 = 320;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInfo {
    pub url: String,
    pub file_stem: String,
    pub extension: String,
    pub width: u32,
    pub height: u32,
    pub byte_len: u64,
}

pub struct LoadedImage {
    pub info: ImageInfo,
    pub format: ImageFormat,
    /// The download, byte for byte.
    pub bytes: Vec<u8>,
    /// PNG preview.
    pub thumbnail: Vec<u8>,
}

// shortcut: every downloaded original stays in memory until the next scan,
// move to temp files if pages with hundreds of large images become common.
#[derive(Default)]
pub struct ImageCache(Mutex<HashMap<String, Arc<LoadedImage>>>);

impl ImageCache {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<LoadedImage>>> {
        // A panic while holding the lock cannot leave the map half-updated, so poison is ignored.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn get(&self, url: &str) -> Option<Arc<LoadedImage>> {
        self.lock().get(url).cloned()
    }

    pub fn insert(&self, image: LoadedImage) {
        self.lock().insert(image.info.url.clone(), Arc::new(image));
    }

    pub fn clear(&self) {
        self.lock().clear();
    }
}

fn extension_for(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Png => Some("png"),
        ImageFormat::WebP => Some("webp"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Bmp => Some("bmp"),
        ImageFormat::Tiff => Some("tiff"),
        _ => None,
    }
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, String> {
    // ImageReader applies the crate's default memory limits, which stops decompression bombs.
    ImageReader::with_format(Cursor::new(bytes), format)
        .decode()
        .map_err(|err| format!("Could not read the image: {err}"))
}

pub fn encode(image: &DynamicImage, format: ImageFormat) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), format)
        .map_err(|err| format!("Could not write the image: {err}"))?;
    Ok(out)
}

fn thumbnail_png(image: &DynamicImage) -> Result<Vec<u8>, String> {
    let fits = image.width() <= THUMBNAIL_SIZE && image.height() <= THUMBNAIL_SIZE;
    let small = if fits {
        image.clone()
    } else {
        image.thumbnail(THUMBNAIL_SIZE, THUMBNAIL_SIZE)
    };
    // RGBA8 is the one pixel type every PNG reader accepts (16-bit and float sources exist).
    encode(
        &DynamicImage::ImageRgba8(small.into_rgba8()),
        ImageFormat::Png,
    )
}

/// Checks that a download really is a supported image and prepares it for the grid.
pub fn inspect(url: &str, bytes: Vec<u8>) -> Result<LoadedImage, String> {
    let format = image::guess_format(&bytes).map_err(|_| "Not an image.".to_string())?;
    let extension = extension_for(format).ok_or("Unsupported image format.")?;
    let image = decode(&bytes, format)?;
    Ok(LoadedImage {
        info: ImageInfo {
            url: url.to_string(),
            file_stem: file_stem_from_url(url),
            extension: extension.to_string(),
            width: image.width(),
            height: image.height(),
            byte_len: bytes.len() as u64,
        },
        format,
        thumbnail: thumbnail_png(&image)?,
        bytes,
    })
}

fn percent_decode(input: &str) -> String {
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = raw
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (raw[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A safe file name (without extension) taken from the last part of the URL path.
pub fn file_stem_from_url(url: &str) -> String {
    let segment = Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed
                .path_segments()
                .and_then(|mut parts| parts.rfind(|part| !part.is_empty()))
                .map(percent_decode)
        })
        .unwrap_or_default();
    let stem = match segment.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 => stem,
        _ => &segment,
    };
    sanitize_stem(stem)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    pub(crate) fn sample(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let pixels = RgbaImage::from_pixel(width, height, Rgba([200, 30, 30, 255]));
        let image = match format {
            ImageFormat::Jpeg => {
                DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(pixels).into_rgb8())
            }
            _ => DynamicImage::ImageRgba8(pixels),
        };
        encode(&image, format).unwrap()
    }

    #[test]
    fn inspect_reports_real_format_and_size() {
        // The URL says .jpg but the bytes are PNG: the bytes win.
        let bytes = sample(640, 480, ImageFormat::Png);
        let loaded = inspect("https://example.com/pics/My%20Cat.jpg?w=640", bytes.clone()).unwrap();

        assert_eq!(
            loaded.info,
            ImageInfo {
                url: "https://example.com/pics/My%20Cat.jpg?w=640".into(),
                file_stem: "My Cat".into(),
                extension: "png".into(),
                width: 640,
                height: 480,
                byte_len: bytes.len() as u64,
            }
        );
        assert_eq!(loaded.bytes, bytes);
    }

    #[test]
    fn thumbnail_fits_and_keeps_aspect_ratio() {
        let loaded = inspect(
            "https://example.com/a",
            sample(1600, 800, ImageFormat::Jpeg),
        )
        .unwrap();
        let thumb = decode(&loaded.thumbnail, ImageFormat::Png).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (320, 160));

        let tiny = inspect("https://example.com/b", sample(20, 10, ImageFormat::Png)).unwrap();
        let thumb = decode(&tiny.thumbnail, ImageFormat::Png).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (20, 10));
    }

    #[test]
    fn inspect_rejects_non_images_and_corrupt_files() {
        assert!(inspect("https://example.com/page", b"<html></html>".to_vec()).is_err());
        let mut broken = sample(64, 64, ImageFormat::Png);
        broken.truncate(40);
        assert!(inspect("https://example.com/broken.png", broken).is_err());
    }

    #[test]
    fn file_stem_comes_from_the_last_path_segment() {
        assert_eq!(
            file_stem_from_url("https://example.com/a/b/photo.final.webp"),
            "photo.final"
        );
        assert_eq!(file_stem_from_url("https://example.com/a/b/"), "b");
        assert_eq!(file_stem_from_url("https://example.com/"), "image");
        assert_eq!(
            file_stem_from_url("https://example.com/..%2F..%2Fevil.png"),
            "_.._evil"
        );
        assert_eq!(file_stem_from_url("https://example.com/100%25.png"), "100%");
        assert_eq!(file_stem_from_url("not a url"), "image");
    }

    #[test]
    fn cache_stores_and_clears() {
        let cache = ImageCache::default();
        cache.insert(inspect("https://example.com/a.png", sample(8, 8, ImageFormat::Png)).unwrap());
        assert!(cache.get("https://example.com/a.png").is_some());
        cache.clear();
        assert!(cache.get("https://example.com/a.png").is_none());
    }
}
