//! Downloaded images: format detection, decoding, thumbnails, conversion and the in-memory cache.
//! No network and no file access here.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::{Arc, Mutex, MutexGuard};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageBuffer, ImageFormat, ImageReader, RgbImage};
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::output::sanitize_stem;

/// Longest side of a preview, in pixels.
pub const THUMBNAIL_SIZE: u32 = 320;
/// Most downloaded bytes kept in memory for one scan. A hostile page cannot push past this.
pub const CACHE_BUDGET_BYTES: usize = 1024 * 1024 * 1024;
/// Largest AVIF frame that will be decoded, in pixels. At the widest pixel type (16-bit RGBA,
/// 8 bytes) that is 400 MB, in line with the 512 MB limit the `image` crate applies to other formats.
const MAX_AVIF_PIXELS: u32 = 50_000_000;
const JPEG_QUALITY: u8 = 92;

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

impl LoadedImage {
    fn memory(&self) -> usize {
        self.bytes.len() + self.thumbnail.len()
    }
}

struct CacheState {
    images: HashMap<String, Arc<LoadedImage>>,
    used: usize,
    budget: usize,
    /// The image URLs the current scan returned. Nothing else may be downloaded.
    scan_urls: HashSet<String>,
    /// Whether those images may come from this PC or the local network (only when the scanned page did).
    allow_private: bool,
}

// shortcut: downloaded originals stay in memory (up to CACHE_BUDGET_BYTES) until the next scan,
// move to temp files if pages with hundreds of large images become common.
pub struct ImageCache(Mutex<CacheState>);

impl Default for ImageCache {
    fn default() -> Self {
        Self::with_budget(CACHE_BUDGET_BYTES)
    }
}

impl ImageCache {
    pub fn with_budget(budget: usize) -> Self {
        Self(Mutex::new(CacheState {
            images: HashMap::new(),
            used: 0,
            budget,
            scan_urls: HashSet::new(),
            allow_private: false,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, CacheState> {
        // Every update below is finished before the guard drops, so a poisoned lock is still consistent.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Drops the previous scan's images and records what the new scan found and where its page lives.
    pub fn start_scan(&self, allow_private: bool, urls: &[String]) {
        let mut state = self.lock();
        state.images.clear();
        state.used = 0;
        state.scan_urls = urls.iter().cloned().collect();
        state.allow_private = allow_private;
    }

    /// `None` if `url` is not part of the current scan (a leftover request from an earlier scan,
    /// or an address no scan produced). Otherwise, whether it may be fetched from the local network.
    pub fn scan_permits(&self, url: &str) -> Option<bool> {
        let state = self.lock();
        state.scan_urls.contains(url).then_some(state.allow_private)
    }

    pub fn get(&self, url: &str) -> Option<Arc<LoadedImage>> {
        self.lock().images.get(url).cloned()
    }

    pub fn insert(&self, image: LoadedImage) -> Result<(), String> {
        let mut state = self.lock();
        let replaced = state
            .images
            .get(&image.info.url)
            .map_or(0, |old| old.memory());
        let used = state.used - replaced + image.memory();
        if used > state.budget {
            return Err("Memory limit reached. Save what you need, then scan again.".into());
        }
        state.used = used;
        state.images.insert(image.info.url.clone(), Arc::new(image));
        Ok(())
    }
}

fn extension_for(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Jpeg => Some("jpg"),
        ImageFormat::Png => Some("png"),
        ImageFormat::WebP => Some("webp"),
        ImageFormat::Avif => Some("avif"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Bmp => Some("bmp"),
        ImageFormat::Tiff => Some("tiff"),
        _ => None,
    }
}

fn to_u16(raw: &[u8]) -> Vec<u16> {
    raw.as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_ne_bytes(*pair))
        .collect()
}

fn decode_avif(bytes: &[u8]) -> Result<DynamicImage, String> {
    let config = zenavif::DecoderConfig::new().frame_size_limit(MAX_AVIF_PIXELS);
    let buffer = zenavif::decode_with(bytes, &config, &zenavif::Unstoppable)
        .map_err(|err| format!("Could not read the AVIF image: {err}"))?;
    let (width, height) = (buffer.width(), buffer.height());
    let descriptor = buffer.descriptor();
    let raw = buffer.copy_to_contiguous_bytes();
    let image = match (descriptor.channels(), descriptor.bytes_per_channel()) {
        (1, 1) => ImageBuffer::from_raw(width, height, raw).map(DynamicImage::ImageLuma8),
        (2, 1) => ImageBuffer::from_raw(width, height, raw).map(DynamicImage::ImageLumaA8),
        (3, 1) => ImageBuffer::from_raw(width, height, raw).map(DynamicImage::ImageRgb8),
        (4, 1) => ImageBuffer::from_raw(width, height, raw).map(DynamicImage::ImageRgba8),
        (1, 2) => ImageBuffer::from_raw(width, height, to_u16(&raw)).map(DynamicImage::ImageLuma16),
        (3, 2) => ImageBuffer::from_raw(width, height, to_u16(&raw)).map(DynamicImage::ImageRgb16),
        (4, 2) => ImageBuffer::from_raw(width, height, to_u16(&raw)).map(DynamicImage::ImageRgba16),
        _ => None,
    };
    image.ok_or_else(|| "Unsupported AVIF pixel layout.".to_string())
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, String> {
    if format == ImageFormat::Avif {
        return decode_avif(bytes);
    }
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

/// Whether the bytes start like an image format this app handles.
/// Links that look like image files are often web pages, so "no" is a normal answer.
pub fn is_supported_image(bytes: &[u8]) -> bool {
    image::guess_format(bytes).is_ok_and(|format| extension_for(format).is_some())
}

/// Checks that a download really is a supported image and prepares it for the grid.
pub fn inspect(url: &str, bytes: Vec<u8>) -> Result<LoadedImage, String> {
    // Callers that want to skip non-images quietly check `is_supported_image` first.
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

/// What WebP and AVIF images are converted to when saved.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ConvertTo {
    Jpg,
    Png,
}

/// JPEG has no transparency, so transparent pixels are blended onto white.
fn flatten_on_white(image: &DynamicImage) -> RgbImage {
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0.map(u32::from);
        let blend = |c: u32| ((c * a + 255 * (255 - a) + 127) / 255) as u8;
        image::Rgb([blend(r), blend(g), blend(b)])
    })
}

/// The bytes and extension to write for `image`.
/// WebP and AVIF are converted (ADR-004); every other format is written byte for byte.
pub fn output_file(
    image: &LoadedImage,
    convert_to: ConvertTo,
) -> Result<(Cow<'_, [u8]>, &str), String> {
    if !matches!(image.format, ImageFormat::WebP | ImageFormat::Avif) {
        return Ok((Cow::Borrowed(&image.bytes), &image.info.extension));
    }
    let decoded = decode(&image.bytes, image.format)?;
    match convert_to {
        ConvertTo::Png => Ok((Cow::Owned(encode(&decoded, ImageFormat::Png)?), "png")),
        ConvertTo::Jpg => {
            let mut out = Vec::new();
            JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
                .encode_image(&flatten_on_white(&decoded))
                .map_err(|err| format!("Could not write the image: {err}"))?;
            Ok((Cow::Owned(out), "jpg"))
        }
    }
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

    /// 64x48, left half red (220, 20, 20), right half blue (20, 20, 220). Generated for this repo.
    pub(crate) const SAMPLE_AVIF: &[u8] = include_bytes!("../tests/fixtures/sample.avif");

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

    fn close(actual: [u8; 3], expected: [u8; 3]) -> bool {
        actual
            .iter()
            .zip(expected)
            .all(|(a, e)| a.abs_diff(e) <= 12)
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
        assert!(!is_supported_image(b"<html></html>"));
        assert!(is_supported_image(SAMPLE_AVIF));
        assert!(is_supported_image(&sample(4, 4, ImageFormat::Jpeg)));
        let mut broken = sample(64, 64, ImageFormat::Png);
        broken.truncate(40);
        assert!(inspect("https://example.com/broken.png", broken).is_err());
        let mut broken_avif = SAMPLE_AVIF.to_vec();
        broken_avif.truncate(SAMPLE_AVIF.len() / 2);
        assert!(inspect("https://example.com/broken.avif", broken_avif).is_err());
    }

    #[test]
    fn avif_decodes_with_the_right_size_and_colors() {
        let loaded = inspect("https://example.com/photo.avif", SAMPLE_AVIF.to_vec()).unwrap();
        assert_eq!(loaded.info.extension, "avif");
        assert_eq!((loaded.info.width, loaded.info.height), (64, 48));

        let pixels = decode(SAMPLE_AVIF, ImageFormat::Avif).unwrap().to_rgb8();
        assert!(
            close(pixels.get_pixel(8, 24).0, [220, 20, 20]),
            "{:?}",
            pixels.get_pixel(8, 24)
        );
        assert!(
            close(pixels.get_pixel(56, 24).0, [20, 20, 220]),
            "{:?}",
            pixels.get_pixel(56, 24)
        );
    }

    #[test]
    fn webp_and_avif_are_converted_and_other_formats_are_untouched() {
        let webp = inspect(
            "https://example.com/a.webp",
            sample(40, 30, ImageFormat::WebP),
        )
        .unwrap();
        let avif = inspect("https://example.com/b.avif", SAMPLE_AVIF.to_vec()).unwrap();
        let jpeg = inspect(
            "https://example.com/c.jpg",
            sample(40, 30, ImageFormat::Jpeg),
        )
        .unwrap();

        for (source, size) in [(&webp, (40, 30)), (&avif, (64, 48))] {
            let (bytes, ext) = output_file(source, ConvertTo::Jpg).unwrap();
            assert_eq!(ext, "jpg");
            assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Jpeg);
            let decoded = decode(&bytes, ImageFormat::Jpeg).unwrap();
            assert_eq!((decoded.width(), decoded.height()), size);

            let (bytes, ext) = output_file(source, ConvertTo::Png).unwrap();
            assert_eq!(ext, "png");
            assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Png);
        }

        let (bytes, ext) = output_file(&jpeg, ConvertTo::Png).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes.as_ref(), jpeg.bytes.as_slice());
    }

    #[test]
    fn converted_colors_survive_and_transparency_becomes_white() {
        let webp = inspect(
            "https://example.com/a.webp",
            sample(16, 16, ImageFormat::WebP),
        )
        .unwrap();
        let (bytes, _) = output_file(&webp, ConvertTo::Png).unwrap();
        let png = decode(&bytes, ImageFormat::Png).unwrap().to_rgb8();
        assert_eq!(png.get_pixel(8, 8).0, [200, 30, 30]);

        let clear = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0])));
        assert_eq!(flatten_on_white(&clear).get_pixel(0, 0).0, [255, 255, 255]);
        let half = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 128])));
        assert_eq!(flatten_on_white(&half).get_pixel(0, 0).0, [127, 127, 127]);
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
    fn cache_stores_clears_and_enforces_its_budget() {
        let image = |name: &str| inspect(name, sample(8, 8, ImageFormat::Png)).unwrap();
        let one = image("https://example.com/a.png").memory();
        let cache = ImageCache::with_budget(one * 2);

        cache.insert(image("https://example.com/a.png")).unwrap();
        cache.insert(image("https://example.com/b.png")).unwrap();
        // Loading the same URL again replaces it instead of counting twice.
        cache.insert(image("https://example.com/a.png")).unwrap();
        assert!(cache.insert(image("https://example.com/c.png")).is_err());
        assert!(cache.get("https://example.com/c.png").is_none());

        assert_eq!(cache.scan_permits("https://example.com/a.png"), None);
        cache.start_scan(true, &["https://example.com/c.png".to_string()]);
        assert_eq!(cache.scan_permits("https://example.com/c.png"), Some(true));
        assert_eq!(cache.scan_permits("https://example.com/a.png"), None);
        assert!(cache.get("https://example.com/a.png").is_none());
        cache.insert(image("https://example.com/c.png")).unwrap();
    }
}
