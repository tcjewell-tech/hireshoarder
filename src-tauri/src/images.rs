//! Loaded images: format detection, decoding, thumbnails, conversion and the in-memory cache.
//! No network and no file access here.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{
    AnimationDecoder, DynamicImage, ImageBuffer, ImageDecoder, ImageEncoder, ImageFormat,
    ImageReader, RgbImage,
};
use reqwest::Url;
use serde::Deserialize;

use crate::output::sanitize_stem;

/// File extensions recognised when scanning a folder or `<a href>` links.
pub const IMAGE_EXTENSIONS: [&str; 9] = [
    "jpg", "jpeg", "png", "webp", "avif", "gif", "bmp", "tif", "tiff",
];

/// Whether `ext` (without a leading dot) matches a format this app handles.
pub fn is_image_extension(ext: &str) -> bool {
    IMAGE_EXTENSIONS
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

/// Longest side of a preview, in pixels.
pub const THUMBNAIL_SIZE: u32 = 480;
/// Most downloaded bytes kept in memory for one scan. A hostile page cannot push past this.
pub const CACHE_BUDGET_BYTES: usize = 1024 * 1024 * 1024;
pub const STALE_SCAN_ERROR: &str = "This image is not part of the current scan.";
pub const BUDGET_EXCEEDED_ERROR: &str =
    "Memory limit reached. Save what you need, then scan again.";
/// Largest AVIF frame that will be decoded, in pixels. At the widest pixel type (16-bit RGBA,
/// 8 bytes) that is 400 MB, in line with the 512 MB limit the `image` crate applies to other formats.
const MAX_AVIF_PIXELS: u32 = 50_000_000;
const JPEG_QUALITY: u8 = 92;
const THUMBNAIL_JPEG_QUALITY: u8 = 82;

#[derive(Clone, Debug, PartialEq)]
pub struct ImageInfo {
    pub url: String,
    pub file_stem: String,
    pub extension: String,
    pub width: u32,
    pub height: u32,
    pub byte_len: u64,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Jpeg = 0,
    Png = 1,
}

pub struct Preview {
    pub kind: PreviewKind,
    pub bytes: Vec<u8>,
}

pub struct Inspected {
    pub image: LoadedImage,
    pub preview: Preview,
}

pub struct LoadedImage {
    pub info: ImageInfo,
    pub format: ImageFormat,
    /// The download, byte for byte. Empty when the original is a file on this PC (`file`).
    pub bytes: Vec<u8>,
    /// Where the original is on disk. It is read again when saved, so a big folder does not
    /// have to fit in memory.
    pub file: Option<PathBuf>,
}

impl LoadedImage {
    fn memory(&self) -> usize {
        self.bytes.len()
    }
}

/// Where the current scan's images come from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// Web addresses. `allow_private`: whether they may be on this PC or the local network
    /// (only when the scanned page was).
    Web { allow_private: bool },
    /// Files in a folder on this PC.
    Folder,
}

struct CacheState {
    scan_id: u64,
    images: HashMap<String, Arc<LoadedImage>>,
    used: usize,
    budget: usize,
    /// The image URLs (or file paths) the current scan returned, mapped to fallback URLs.
    /// Nothing else may be loaded.
    scan_urls: HashMap<String, Vec<String>>,
    /// Direct-image bytes already fetched during `scan_page` so `load_image` does not download twice.
    prefetched: Option<(String, Vec<u8>)>,
    source: Source,
}

// shortcut: downloaded originals stay in memory (up to CACHE_BUDGET_BYTES) until the next scan,
// move to temp files if pages with hundreds of large images become common.
// Originals from a folder on this PC are not kept, and previews live only in the UI (ADR-015).
pub struct ImageCache(Mutex<CacheState>);

impl Default for ImageCache {
    fn default() -> Self {
        Self::with_budget(CACHE_BUDGET_BYTES)
    }
}

impl ImageCache {
    pub fn with_budget(budget: usize) -> Self {
        Self(Mutex::new(CacheState {
            scan_id: 0,
            images: HashMap::new(),
            used: 0,
            budget,
            scan_urls: HashMap::new(),
            prefetched: None,
            source: Source::Web {
                allow_private: false,
            },
        }))
    }

    fn lock(&self) -> MutexGuard<'_, CacheState> {
        // Every update below is finished before the guard drops, so a poisoned lock is still consistent.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Drops the previous scan's images and records what the new scan found and where it came from.
    pub fn start_scan(&self, source: Source, urls: &[String]) -> u64 {
        self.start_scan_candidates(source, urls.iter().map(|url| (url.clone(), Vec::new())))
    }

    /// Drops the previous scan's images and records each primary URL with its fallback chain.
    /// Returns the new scan generation ID.
    pub fn start_scan_candidates(
        &self,
        source: Source,
        entries: impl IntoIterator<Item = (String, Vec<String>)>,
    ) -> u64 {
        let mut state = self.lock();
        state.scan_id = state.scan_id.wrapping_add(1);
        state.images.clear();
        state.used = 0;
        state.scan_urls = entries.into_iter().collect();
        state.prefetched = None;
        state.source = source;
        state.scan_id
    }

    /// Stores already-downloaded bytes for a direct image URL in the given scan generation.
    pub fn set_prefetched(&self, scan_id: u64, url: String, bytes: Vec<u8>) {
        let mut state = self.lock();
        if state.scan_id == scan_id {
            state.prefetched = Some((url, bytes));
        }
    }

    /// Takes prefetched bytes if they belong to the current scan and match `url`.
    pub fn take_prefetched(&self, scan_id: u64, url: &str) -> Option<Vec<u8>> {
        let mut state = self.lock();
        if state.scan_id != scan_id {
            return None;
        }
        if state
            .prefetched
            .as_ref()
            .is_some_and(|(stored, _)| stored == url)
        {
            state.prefetched.take().map(|(_, bytes)| bytes)
        } else {
            None
        }
    }

    /// `None` if `url` is not part of the current scan (a leftover request from an earlier scan,
    /// or an address no scan produced). Otherwise, where the current scan loads its images from.
    pub fn scan_permits(&self, url: &str) -> Option<Source> {
        let state = self.lock();
        state.scan_urls.contains_key(url).then_some(state.source)
    }

    /// True if `scan_id` is still the active scan generation.
    pub fn is_current_scan(&self, scan_id: u64) -> bool {
        self.lock().scan_id == scan_id
    }

    /// Returns `(scan_id, source, fallbacks)` for `url`, or `None` if not in the current scan.
    pub fn scan_candidates(&self, url: &str) -> Option<(u64, Source, Vec<String>)> {
        let state = self.lock();
        state
            .scan_urls
            .get(url)
            .map(|fallbacks| (state.scan_id, state.source, fallbacks.clone()))
    }

    pub fn get(&self, url: &str) -> Option<Arc<LoadedImage>> {
        self.lock().images.get(url).cloned()
    }

    pub fn get_many(&self, urls: Vec<String>) -> Vec<(Option<Arc<LoadedImage>>, String)> {
        let state = self.lock();
        urls.into_iter()
            .map(|url| (state.images.get(&url).cloned(), url))
            .collect()
    }

    /// Removes an entry (e.g. after its folder original was moved to the Recycle Bin).
    pub fn remove(&self, url: &str) {
        let mut state = self.lock();
        if let Some(old) = state.images.remove(url) {
            state.used = state.used.saturating_sub(old.memory());
        }
        state.scan_urls.remove(url);
    }

    fn insert_locked(
        state: &mut CacheState,
        image: LoadedImage,
    ) -> Result<Arc<LoadedImage>, String> {
        let replaced = state
            .images
            .get(&image.info.url)
            .map_or(0, |old| old.memory());
        let used = state.used - replaced + image.memory();
        if used > state.budget {
            return Err(BUDGET_EXCEEDED_ERROR.into());
        }
        state.used = used;
        let stored = Arc::new(image);
        state
            .images
            .insert(stored.info.url.clone(), Arc::clone(&stored));
        Ok(stored)
    }

    /// Atomically verifies that `scan_id` is still active and permits `image.info.url`,
    /// checks the memory budget, and stores the image.
    pub fn insert_for_scan(
        &self,
        scan_id: u64,
        image: LoadedImage,
    ) -> Result<Arc<LoadedImage>, String> {
        let mut state = self.lock();
        if state.scan_id != scan_id || !state.scan_urls.contains_key(&image.info.url) {
            return Err(STALE_SCAN_ERROR.into());
        }
        Self::insert_locked(&mut state, image)
    }

    pub fn insert(&self, image: LoadedImage) -> Result<(), String> {
        let mut state = self.lock();
        Self::insert_locked(&mut state, image).map(|_| ())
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
        (2, 2) => {
            ImageBuffer::from_raw(width, height, to_u16(&raw)).map(DynamicImage::ImageLumaA16)
        }
        (3, 2) => ImageBuffer::from_raw(width, height, to_u16(&raw)).map(DynamicImage::ImageRgb16),
        (4, 2) => ImageBuffer::from_raw(width, height, to_u16(&raw)).map(DynamicImage::ImageRgba16),
        _ => None,
    };
    image.ok_or_else(|| "Unsupported AVIF pixel layout.".to_string())
}

/// The embedded RGB colour profile, without which wide-gamut photos look washed out.
/// Others (CMYK, grey) do not fit the RGB pixels that get written.
fn extract_rgb_profile(profile: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let profile = profile?;
    (profile.get(16..20) == Some(b"RGB ")).then_some(profile)
}

fn decode_with_profile(
    bytes: &[u8],
    format: ImageFormat,
    want_profile: bool,
) -> Result<(DynamicImage, Option<Vec<u8>>), String> {
    if format == ImageFormat::Avif {
        return Ok((decode_avif(bytes)?, None));
    }
    // ImageReader applies the crate's default memory limits, which stops decompression bombs.
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(|err| format!("Could not read the image: {err}"))?;
    // Phones store photos sideways plus a "turn me" tag. A converted file has no tag, so turn here.
    let orientation = decoder.orientation().ok();
    let profile = if want_profile {
        extract_rgb_profile(decoder.icc_profile().ok().flatten())
    } else {
        None
    };
    let mut image = DynamicImage::from_decoder(decoder)
        .map_err(|err| format!("Could not read the image: {err}"))?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok((image, profile))
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, String> {
    decode_with_profile(bytes, format, false).map(|(image, _)| image)
}

/// Whether the file holds more than the one frame a conversion keeps.
pub fn is_animated(bytes: &[u8], format: ImageFormat) -> bool {
    match format {
        ImageFormat::Gif => GifDecoder::new(Cursor::new(bytes))
            .is_ok_and(|gif| gif.into_frames().take(2).filter(Result::is_ok).count() > 1),
        // The extended WebP header has an animation flag.
        ImageFormat::WebP => {
            bytes.get(12..16) == Some(b"VP8X") && bytes.get(20).is_some_and(|flags| flags & 2 != 0)
        }
        // An AVIF sequence lists the brand "avis" in its `ftyp` box (major or compatible brands).
        ImageFormat::Avif => {
            if bytes.get(4..8) != Some(b"ftyp") {
                return false;
            }
            let Some(size_bytes) = bytes.first_chunk::<4>() else {
                return false;
            };
            let (header_len, end) = match u32::from_be_bytes(*size_bytes) {
                0 => (8usize, bytes.len()),
                1 => {
                    let Some(large) = bytes
                        .get(8..16)
                        .and_then(|s| <[u8; 8]>::try_from(s).ok())
                        .map(u64::from_be_bytes)
                    else {
                        return false;
                    };
                    if large < 16 {
                        return false;
                    }
                    let end = usize::try_from(large).map_or(bytes.len(), |n| bytes.len().min(n));
                    (16usize, end)
                }
                n if n >= 8 => (8usize, bytes.len().min(n as usize)),
                _ => return false,
            };
            let major = bytes.get(header_len..header_len + 4);
            if major == Some(b"avis") {
                return true;
            }
            // Skip `major_brand` (4 bytes) and `minor_version` (4 bytes) to check `compatible_brands`.
            let compat_start = header_len + 8;
            compat_start < end
                && bytes[compat_start..end]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|brand| brand == b"avis")
        }
        _ => false,
    }
}

fn has_transparency(image: &DynamicImage) -> bool {
    if !image.color().has_alpha() {
        return false;
    }
    match image {
        DynamicImage::ImageRgba8(rgba) => rgba
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&[_, _, _, a]| a < 255),
        DynamicImage::ImageLumaA8(la) => {
            la.as_raw().as_chunks::<2>().0.iter().any(|&[_, a]| a < 255)
        }
        _ => image
            .to_rgba8()
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&[_, _, _, a]| a < 255),
    }
}

fn make_preview(image: &DynamicImage) -> Result<Preview, String> {
    let resized;
    let small = if image.width() <= THUMBNAIL_SIZE && image.height() <= THUMBNAIL_SIZE {
        image
    } else {
        resized = image.thumbnail(THUMBNAIL_SIZE, THUMBNAIL_SIZE);
        &resized
    };
    let mut out = Vec::new();
    if has_transparency(small) {
        // Keep transparency intact in PNG so previews render cleanly in both light and dark themes.
        let converted;
        let rgba = match small {
            DynamicImage::ImageRgba8(rgba) => rgba,
            _ => {
                converted = small.to_rgba8();
                &converted
            }
        };
        rgba.write_with_encoder(PngEncoder::new_with_quality(
            &mut out,
            CompressionType::Fast,
            FilterType::Adaptive,
        ))
        .map_err(|err| format!("Could not write the image: {err}"))?;
        Ok(Preview {
            kind: PreviewKind::Png,
            bytes: out,
        })
    } else {
        // Opaque previews use JPEG: much smaller and faster to encode than PNG.
        JpegEncoder::new_with_quality(&mut out, THUMBNAIL_JPEG_QUALITY)
            .encode_image(&*flatten_on_white(small))
            .map_err(|err| format!("Could not write the image: {err}"))?;
        Ok(Preview {
            kind: PreviewKind::Jpeg,
            bytes: out,
        })
    }
}

/// Packs image metadata and raw preview bytes into one binary IPC response
/// (avoiding a second round-trip and base64 overhead).
/// Layout (little-endian): `[width: u32][height: u32][byte_len: u64][preview_kind: u8]`,
/// then three `[len: u32][utf8]` strings (`url`, `file_stem`, `extension`), then raw preview bytes.
pub fn encode_loaded_image(info: &ImageInfo, preview: &Preview) -> Vec<u8> {
    let total = 17
        + 12
        + info.url.len()
        + info.file_stem.len()
        + info.extension.len()
        + preview.bytes.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&info.width.to_le_bytes());
    out.extend_from_slice(&info.height.to_le_bytes());
    out.extend_from_slice(&info.byte_len.to_le_bytes());
    out.push(preview.kind as u8);
    for text in [&info.url, &info.file_stem, &info.extension] {
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }
    out.extend_from_slice(&preview.bytes);
    out
}

fn detect_supported_format(bytes: &[u8]) -> Option<(ImageFormat, &'static str)> {
    let format = image::guess_format(bytes).ok()?;
    extension_for(format).map(|ext| (format, ext))
}

/// Whether the bytes start like an image format this app handles.
/// Links that look like image files are often web pages, so "no" is a normal answer.
pub fn is_supported_image(bytes: &[u8]) -> bool {
    detect_supported_format(bytes).is_some()
}

fn inspect_with_format(
    url: String,
    file_stem: String,
    format: ImageFormat,
    extension: &'static str,
    bytes: Vec<u8>,
    file: Option<PathBuf>,
) -> Result<Inspected, String> {
    let byte_len = bytes.len() as u64;
    let image = decode(&bytes, format)?;
    let preview = make_preview(&image)?;
    Ok(Inspected {
        image: LoadedImage {
            info: ImageInfo {
                url,
                file_stem,
                extension: extension.to_string(),
                width: image.width(),
                height: image.height(),
                byte_len,
            },
            format,
            bytes: if file.is_some() { Vec::new() } else { bytes },
            file,
        },
        preview,
    })
}

/// Checks that a download really is a supported image and prepares it for the grid.
pub fn inspect(url: &str, bytes: Vec<u8>) -> Result<Inspected, String> {
    // Callers that want to skip non-images quietly use `inspect_if_supported` or `is_supported_image`.
    let format = image::guess_format(&bytes).map_err(|_| "Not an image.".to_string())?;
    let extension = extension_for(format).ok_or("Unsupported image format.")?;
    inspect_with_format(
        url.to_string(),
        file_stem_from_url(url),
        format,
        extension,
        bytes,
        None,
    )
}

/// Like `inspect`, but returns `Ok(None)` when `bytes` do not start like a supported image.
pub fn inspect_if_supported(url: &str, bytes: Vec<u8>) -> Result<Option<Inspected>, String> {
    inspect_if_supported_as(url, url, bytes)
}

/// Like `inspect_if_supported`, storing the image under cache/UI key `key` while deriving
/// `file_stem` from `source_url` (used when a fallback URL succeeded for a primary scan key).
pub fn inspect_if_supported_as(
    key: &str,
    source_url: &str,
    bytes: Vec<u8>,
) -> Result<Option<Inspected>, String> {
    let Some((format, extension)) = detect_supported_format(&bytes) else {
        return Ok(None);
    };
    inspect_with_format(
        key.to_string(),
        file_stem_from_url(source_url),
        format,
        extension,
        bytes,
        None,
    )
    .map(Some)
}

/// `inspect` for a file on this PC: named after the file, and originals are not kept in memory.
pub fn inspect_file(path: &Path, bytes: Vec<u8>) -> Result<Inspected, String> {
    let format = image::guess_format(&bytes).map_err(|_| "Not an image.".to_string())?;
    let extension = extension_for(format).ok_or("Unsupported image format.")?;
    inspect_file_with_format(path, format, extension, bytes)
}

/// Like `inspect_file`, but returns `Ok(None)` when `bytes` do not start like a supported image.
pub fn inspect_file_if_supported(path: &Path, bytes: Vec<u8>) -> Result<Option<Inspected>, String> {
    let Some((format, extension)) = detect_supported_format(&bytes) else {
        return Ok(None);
    };
    inspect_file_with_format(path, format, extension, bytes).map(Some)
}

fn inspect_file_with_format(
    path: &Path,
    format: ImageFormat,
    extension: &'static str,
    bytes: Vec<u8>,
) -> Result<Inspected, String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    inspect_with_format(
        path.to_string_lossy().into_owned(),
        sanitize_stem(&stem),
        format,
        extension,
        bytes,
        Some(path.to_path_buf()),
    )
}

/// What images are converted to when saved.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ConvertTo {
    Jpg,
    Png,
}

/// JPEG has no transparency, so transparent pixels are blended onto white.
fn flatten_on_white(image: &DynamicImage) -> Cow<'_, RgbImage> {
    if let DynamicImage::ImageRgb8(rgb) = image {
        return Cow::Borrowed(rgb);
    }
    if !image.color().has_alpha() {
        return Cow::Owned(image.to_rgb8());
    }
    let converted;
    let rgba = match image {
        DynamicImage::ImageRgba8(rgba) => rgba,
        _ => {
            converted = image.to_rgba8();
            &converted
        }
    };
    let (width, height) = rgba.dimensions();
    let mut out = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for &[r, g, b, a] in rgba.as_raw().as_chunks::<4>().0 {
        match a {
            255 => out.extend_from_slice(&[r, g, b]),
            0 => out.extend_from_slice(&[255, 255, 255]),
            _ => {
                let a = u32::from(a);
                let bg = 255 * (255 - a) + 127;
                let blend = |c: u8| ((u32::from(c) * a + bg) / 255) as u8;
                out.extend_from_slice(&[blend(r), blend(g), blend(b)]);
            }
        }
    }
    Cow::Owned(RgbImage::from_raw(width, height, out).expect("dimensions match buffer"))
}

/// The bytes and extension to write for an original in `format` (ADR-013).
/// Written byte for byte: an original already in the chosen format, and an animated GIF,
/// which would lose its animation.
pub fn output_file(
    bytes: &[u8],
    format: ImageFormat,
    convert_to: ConvertTo,
) -> Result<(Cow<'_, [u8]>, &'static str), String> {
    let (target, extension) = match convert_to {
        ConvertTo::Jpg => (ImageFormat::Jpeg, "jpg"),
        ConvertTo::Png => (ImageFormat::Png, "png"),
    };
    if format == target {
        return Ok((Cow::Borrowed(bytes), extension));
    }
    if format == ImageFormat::Gif && is_animated(bytes, format) {
        return Ok((Cow::Borrowed(bytes), "gif"));
    }
    let (decoded, profile) = decode_with_profile(bytes, format, true)?;
    let profile = profile.unwrap_or_default();
    let mut out = Vec::new();
    match convert_to {
        ConvertTo::Jpg => {
            let mut encoder = JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
            if !profile.is_empty() {
                let _ = encoder.set_icc_profile(profile);
            }
            encoder.encode_image(&*flatten_on_white(&decoded))
        }
        ConvertTo::Png => {
            let mut encoder = PngEncoder::new(&mut out);
            if !profile.is_empty() {
                let _ = encoder.set_icc_profile(profile);
            }
            decoded.write_with_encoder(encoder)
        }
    }
    .map_err(|err| format!("Could not write the image: {err}"))?;
    Ok((Cow::Owned(out), extension))
}

fn percent_decode(input: &str) -> Cow<'_, str> {
    if !input.as_bytes().contains(&b'%') {
        return Cow::Borrowed(input);
    }
    let raw = input.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && let Some(byte) = raw
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}

/// A safe file name (without extension) taken from the last part of the URL path.
pub fn file_stem_from_url(url: &str) -> String {
    let parsed = Url::parse(url).ok();
    let segment = parsed
        .as_ref()
        .and_then(|parsed| {
            parsed
                .path_segments()
                .and_then(|mut parts| parts.rfind(|part| !part.is_empty()))
                .map(percent_decode)
        })
        .unwrap_or(Cow::Borrowed(""));
    let stem = match segment.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 => stem,
        _ => segment.as_ref(),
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
        let mut out = Vec::new();
        image.write_to(&mut Cursor::new(&mut out), format).unwrap();
        out
    }

    fn rgb_profile(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
        let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
            .into_decoder()
            .ok()?;
        extract_rgb_profile(decoder.icc_profile().ok().flatten())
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
        let loaded = inspect("https://example.com/pics/My%20Cat.jpg?w=640", bytes.clone())
            .unwrap()
            .image;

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
        let inspected = inspect(
            "https://example.com/a",
            sample(1600, 800, ImageFormat::Jpeg),
        )
        .unwrap();
        assert_eq!(inspected.preview.kind, PreviewKind::Jpeg);
        let thumb = decode(&inspected.preview.bytes, ImageFormat::Jpeg).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (480, 240));

        // Opaque small PNG also produces a JPEG preview at its native size.
        let tiny = inspect("https://example.com/b", sample(20, 10, ImageFormat::Png)).unwrap();
        assert_eq!(tiny.preview.kind, PreviewKind::Jpeg);
        let thumb = decode(&tiny.preview.bytes, ImageFormat::Jpeg).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (20, 10));

        // Transparent images keep a PNG preview so alpha survives in light and dark themes.
        let mut transparent_png = Vec::new();
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(20, 10, Rgba([10, 20, 30, 128])))
            .write_to(&mut Cursor::new(&mut transparent_png), ImageFormat::Png)
            .unwrap();
        let alpha = inspect("https://example.com/c", transparent_png).unwrap();
        assert_eq!(alpha.preview.kind, PreviewKind::Png);
        let thumb = decode(&alpha.preview.bytes, ImageFormat::Png).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (20, 10));
    }

    #[test]
    fn encode_loaded_image_packs_metadata_and_preview() {
        let inspected = inspect(
            "https://example.com/photo.png",
            sample(24, 16, ImageFormat::Png),
        )
        .unwrap();
        let frame = encode_loaded_image(&inspected.image.info, &inspected.preview);
        assert_eq!(u32::from_le_bytes(frame[0..4].try_into().unwrap()), 24);
        assert_eq!(u32::from_le_bytes(frame[4..8].try_into().unwrap()), 16);
        assert_eq!(
            u64::from_le_bytes(frame[8..16].try_into().unwrap()),
            inspected.image.info.byte_len
        );
        assert_eq!(frame[16], PreviewKind::Jpeg as u8);
        assert!(frame.ends_with(&inspected.preview.bytes));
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
        let loaded = inspect("https://example.com/photo.avif", SAMPLE_AVIF.to_vec())
            .unwrap()
            .image;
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
    fn everything_is_converted_except_originals_already_in_the_chosen_format() {
        let webp = inspect(
            "https://example.com/a.webp",
            sample(40, 30, ImageFormat::WebP),
        )
        .unwrap()
        .image;
        let avif = inspect("https://example.com/b.avif", SAMPLE_AVIF.to_vec())
            .unwrap()
            .image;
        let jpeg = inspect(
            "https://example.com/c.jpg",
            sample(40, 30, ImageFormat::Jpeg),
        )
        .unwrap()
        .image;

        let gif = inspect(
            "https://example.com/d.gif",
            sample(40, 30, ImageFormat::Gif),
        )
        .unwrap()
        .image;
        let png = inspect(
            "https://example.com/e.png",
            sample(40, 30, ImageFormat::Png),
        )
        .unwrap()
        .image;

        for (source, size) in [(&webp, (40, 30)), (&avif, (64, 48)), (&gif, (40, 30))] {
            let (bytes, ext) = output_file(&source.bytes, source.format, ConvertTo::Jpg).unwrap();
            assert_eq!(ext, "jpg");
            assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Jpeg);
            let decoded = decode(&bytes, ImageFormat::Jpeg).unwrap();
            assert_eq!((decoded.width(), decoded.height()), size);

            let (bytes, ext) = output_file(&source.bytes, source.format, ConvertTo::Png).unwrap();
            assert_eq!(ext, "png");
            assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Png);
        }

        for (source, same, other, other_format) in [
            (&jpeg, ConvertTo::Jpg, ConvertTo::Png, ImageFormat::Png),
            (&png, ConvertTo::Png, ConvertTo::Jpg, ImageFormat::Jpeg),
        ] {
            let (bytes, ext) = output_file(&source.bytes, source.format, same).unwrap();
            assert_eq!(ext, source.info.extension);
            assert_eq!(bytes.as_ref(), source.bytes.as_slice());
            let (bytes, _) = output_file(&source.bytes, source.format, other).unwrap();
            assert_eq!(image::guess_format(&bytes).unwrap(), other_format);
        }
    }

    #[test]
    fn an_animated_gif_keeps_its_animation() {
        let mut gif = Vec::new();
        let frame = || image::Frame::new(RgbaImage::from_pixel(4, 4, Rgba([9, 9, 9, 255])));
        image::codecs::gif::GifEncoder::new(&mut gif)
            .encode_frames([frame(), frame()])
            .unwrap();

        let (bytes, ext) = output_file(&gif, ImageFormat::Gif, ConvertTo::Jpg).unwrap();
        assert_eq!(ext, "gif");
        assert_eq!(bytes.as_ref(), gif.as_slice());
    }

    #[test]
    fn animated_webp_and_avif_are_recognised() {
        let still = sample(4, 4, ImageFormat::WebP);
        assert!(!is_animated(&still, ImageFormat::WebP));
        let header = |flags| [b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0".as_slice(), &[flags]].concat();
        assert!(is_animated(&header(0b0001_0010), ImageFormat::WebP));
        assert!(!is_animated(&header(0b0001_0000), ImageFormat::WebP));

        assert!(!is_animated(SAMPLE_AVIF, ImageFormat::Avif));
        let sequence = b"\0\0\0\x18ftypavif\0\0\0\0avisavif";
        assert!(is_animated(sequence, ImageFormat::Avif));
        // size == 0 (box to EOF) and size == 1 (64-bit largesize) both recognise `avis`.
        let to_eof = b"\0\0\0\0ftypavif\0\0\0\0avis";
        assert!(is_animated(to_eof, ImageFormat::Avif));
        let large_box = b"\0\0\0\x01ftyp\0\0\0\0\0\0\0\x20avif\0\0\0\0avisavif";
        assert!(is_animated(large_box, ImageFormat::Avif));
        // `minor_version` bytes (12..16) are not mistaken for a brand.
        let minor_only = b"\0\0\0\x14ftypavifavisavif";
        assert!(!is_animated(minor_only, ImageFormat::Avif));
        assert!(!is_animated(b"", ImageFormat::Avif));
    }

    #[test]
    fn converting_a_phone_photo_keeps_it_upright_and_keeps_its_colour_profile() {
        // Exif with one entry: orientation 6, "turn 90 degrees clockwise to view".
        let exif = [
            b"MM\0\x2a\0\0\0\x08\0\x01".as_slice(),
            b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0",
        ]
        .concat();
        let mut profile = vec![0; 128];
        profile[16..20].copy_from_slice(b"RGB ");
        let mut photo = Vec::new();
        let mut encoder = JpegEncoder::new(&mut photo);
        encoder.set_exif_metadata(exif).unwrap();
        encoder.set_icc_profile(profile.clone()).unwrap();
        encoder.encode_image(&RgbImage::new(40, 30)).unwrap();

        let loaded = inspect("https://example.com/photo.jpg", photo.clone())
            .unwrap()
            .image;
        assert_eq!((loaded.info.width, loaded.info.height), (30, 40));

        let (bytes, _) = output_file(&photo, ImageFormat::Jpeg, ConvertTo::Png).unwrap();
        let png = decode(&bytes, ImageFormat::Png).unwrap();
        assert_eq!((png.width(), png.height()), (30, 40));
        assert_eq!(rgb_profile(&bytes, ImageFormat::Png), Some(profile));
    }

    #[test]
    fn converted_colors_survive_and_transparency_becomes_white() {
        let webp = inspect(
            "https://example.com/a.webp",
            sample(16, 16, ImageFormat::WebP),
        )
        .unwrap()
        .image;
        let (bytes, _) = output_file(&webp.bytes, webp.format, ConvertTo::Png).unwrap();
        let png = decode(&bytes, ImageFormat::Png).unwrap().to_rgb8();
        assert_eq!(png.get_pixel(8, 8).0, [200, 30, 30]);

        let clear = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0])));
        assert_eq!(flatten_on_white(&clear).get_pixel(0, 0).0, [255, 255, 255]);
        let half = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 128])));
        assert_eq!(flatten_on_white(&half).get_pixel(0, 0).0, [127, 127, 127]);
        let opaque_rgba =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255])));
        assert_eq!(
            flatten_on_white(&opaque_rgba).get_pixel(0, 0).0,
            [10, 20, 30]
        );
        // Opaque RGB8 borrows without reallocating; Luma8 converts without alpha blending.
        let rgb = DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 2, image::Rgb([40, 50, 60])));
        assert!(matches!(flatten_on_white(&rgb), Cow::Borrowed(_)));
        let luma = DynamicImage::ImageLuma8(image::GrayImage::from_pixel(2, 2, image::Luma([77])));
        assert_eq!(flatten_on_white(&luma).get_pixel(0, 0).0, [77, 77, 77]);
    }

    #[test]
    fn helpers_handle_extensions_percent_decoding_and_optional_inspect() {
        assert!(is_image_extension("JPG"));
        assert!(is_image_extension("avif"));
        assert!(!is_image_extension("svg"));
        assert!(!is_image_extension("txt"));

        assert!(matches!(percent_decode("plain_name.png"), Cow::Borrowed(_)));
        assert_eq!(percent_decode("a%20b%ZZ"), "a b%ZZ");

        assert!(
            inspect_if_supported("https://example.com/page", b"<html></html>".to_vec())
                .unwrap()
                .is_none()
        );
        let dir = crate::tests::temp_dir("inspect-optional");
        let file = dir.join("note.png");
        assert!(
            inspect_file_if_supported(&file, b"<html></html>".to_vec())
                .unwrap()
                .is_none()
        );
        let loaded = inspect_file_if_supported(&file, sample(8, 8, ImageFormat::Png))
            .unwrap()
            .unwrap()
            .image;
        assert_eq!(loaded.info.file_stem, "note");
        assert!(loaded.bytes.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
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
        let image = |name: &str| inspect(name, sample(8, 8, ImageFormat::Png)).unwrap().image;
        let one = image("https://example.com/a.png").memory();
        let cache = ImageCache::with_budget(one * 2);

        cache.insert(image("https://example.com/a.png")).unwrap();
        cache.insert(image("https://example.com/b.png")).unwrap();
        // Loading the same URL again replaces it instead of counting twice.
        cache.insert(image("https://example.com/a.png")).unwrap();
        assert!(cache.insert(image("https://example.com/c.png")).is_err());
        assert!(cache.get("https://example.com/c.png").is_none());

        assert_eq!(cache.scan_permits("https://example.com/a.png"), None);
        let local = Source::Web {
            allow_private: true,
        };
        cache.start_scan(local, &["https://example.com/c.png".to_string()]);
        assert_eq!(cache.scan_permits("https://example.com/c.png"), Some(local));
        assert_eq!(cache.scan_permits("https://example.com/a.png"), None);
        assert!(cache.get("https://example.com/a.png").is_none());
        cache.insert(image("https://example.com/c.png")).unwrap();
        let batch = cache.get_many(vec![
            "https://example.com/c.png".to_string(),
            "https://example.com/missing.png".to_string(),
        ]);
        assert!(batch[0].0.is_some());
        assert!(batch[1].0.is_none());
    }

    #[test]
    fn scan_candidates_and_inspect_as_preserve_primary_key() {
        let cache = ImageCache::with_budget(1024 * 1024);
        let source = Source::Web {
            allow_private: false,
        };
        let primary = "https://example.com/orig.jpg".to_string();
        let fallback = "https://example.com/thumb_600.jpg".to_string();
        let scan_id =
            cache.start_scan_candidates(source, [(primary.clone(), vec![fallback.clone()])]);

        assert_eq!(cache.scan_permits(&primary), Some(source));
        assert_eq!(
            cache.scan_candidates(&primary),
            Some((scan_id, source, vec![fallback.clone()]))
        );
        assert_eq!(cache.scan_candidates(&fallback), None);

        let inspected =
            inspect_if_supported_as(&primary, &fallback, sample(12, 8, ImageFormat::Png))
                .unwrap()
                .unwrap();
        assert_eq!(inspected.image.info.url, primary);
        assert_eq!(inspected.image.info.file_stem, "thumb_600");
        assert_eq!(inspected.image.info.extension, "png");

        // Starting a new scan (even with the same URL) rejects inserts from the old scan_id.
        let next_scan = cache.start_scan_candidates(source, [(primary.clone(), vec![])]);
        assert_ne!(scan_id, next_scan);
        let stale = inspect_if_supported_as(&primary, &fallback, sample(8, 8, ImageFormat::Png))
            .unwrap()
            .unwrap();
        assert_eq!(
            cache.insert_for_scan(scan_id, stale.image).err().as_deref(),
            Some(STALE_SCAN_ERROR)
        );
        assert!(cache.get(&primary).is_none());

        // Valid scan_id inserts and can be removed cleanly.
        let fresh = inspect_if_supported_as(&primary, &fallback, sample(8, 8, ImageFormat::Png))
            .unwrap()
            .unwrap();
        cache.insert_for_scan(next_scan, fresh.image).unwrap();
        assert!(cache.get(&primary).is_some());
        cache.remove(&primary);
        assert!(cache.get(&primary).is_none());
        assert_eq!(cache.scan_permits(&primary), None);
    }
}
