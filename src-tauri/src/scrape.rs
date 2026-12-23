//! Finds image URLs in a page's HTML and upgrades known resized CDN URLs to their
//! full-resolution originals. Everything here is pure: no network, no files.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::LazyLock;

use reqwest::Url;
use scraper::{ElementRef, Html, Selector};

use crate::images::is_image_extension;

static IMAGE_SELECTOR: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse("img, source, a[href], meta[content], link[rel][as]").expect("valid selector")
});

/// Explicit zoom/full-size attributes take priority over `srcset` and `src`.
const HIRES_IMG_ATTRS: [&str; 13] = [
    "data-zoom-image",
    "data-zoom-src",
    "data-zoom",
    "data-large-image",
    "data-large_image",
    "data-large-src",
    "data-large-file",
    "data-orig-file",
    "data-original",
    "data-full-src",
    "data-full-url",
    "data-hires",
    "data-highres",
];
/// `src` is often a tiny placeholder on lazy-loading pages; these hold the real image.
const LAZY_IMG_ATTRS: [&str; 2] = ["data-src", "data-lazy-src"];
const SRCSET_ATTRS: [&str; 2] = ["srcset", "data-srcset"];
/// A candidate with no explicit descriptor yields to any explicit width/density descriptor.
const NO_DESCRIPTOR: f64 = 1.0;
const ONE_X: f64 = 1000.0;
const MAX_FALLBACKS: usize = 6;
const MAX_UPGRADE_PASSES: usize = 3;
/// Upper bound on numeric pixel dimensions in query parameters so timestamps/hashes aren't stripped.
const MAX_DIMENSION_PX: f64 = 20_000.0;

const CLOUDINARY_TRANSFORM_PREFIXES: [&str; 9] =
    ["w_", "h_", "c_", "q_", "f_", "dpr_", "g_", "ar_", "fl_"];
const SHOPIFY_CROP_SUFFIXES: [&str; 5] = [
    "_crop_center",
    "_crop_top",
    "_crop_bottom",
    "_crop_left",
    "_crop_right",
];
const SHOPIFY_NAMED_SIZES: [&str; 9] = [
    "_pico", "_icon", "_thumb", "_small", "_compact", "_medium", "_large", "_grande", "_master",
];
/// Named Shopify size suffixes that also appear as real merchant variant names (e.g. `shirt_small.jpg`).
const SHOPIFY_AMBIGUOUS_NAMED_SIZES: [&str; 4] = ["_small", "_compact", "_medium", "_large"];
const SIGNED_QUERY_KEYS: [&str; 19] = [
    "sig",
    "signature",
    "hmac",
    "token",
    "auth",
    "auth_key",
    "x-amz-signature",
    "x-amz-credential",
    "x-goog-signature",
    "policy",
    "expires",
    "oh",
    "oe",
    "se",
    "sp",
    "sv",
    "hash",
    "checksum",
    "verify",
];
const DIMENSION_QUERY_KEYS: [&str; 11] = [
    "width",
    "w",
    "height",
    "h",
    "maxwidth",
    "maxheight",
    "max-w",
    "max-h",
    "mw",
    "mh",
    "imwidth",
];

/// One image discovered on a page: `url` is the highest-resolution candidate to try first,
/// and `fallbacks` are safer alternatives (such as the unmodified `src` or `srcset` URL)
/// tried in order if `url` fails or does not return a supported image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageCandidate {
    pub url: String,
    pub fallbacks: Vec<String>,
}

/// "800w" -> (800.0, Some(800)), "2x" -> (2000.0, None).
/// Widths and densities share one scale so they can be compared.
fn parse_descriptor(token: &str) -> Option<(f64, Option<u32>)> {
    if let Some(n) = token.strip_suffix(['w', 'W']) {
        let weight = n
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)?;
        let width_px = n.parse::<u32>().ok().filter(|&w| w > 0);
        Some((weight, width_px))
    } else {
        let n = token.strip_suffix(['x', 'X'])?;
        let weight = n
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)?
            * ONE_X;
        Some((weight, None))
    }
}

/// Splits a `srcset` value into `(raw_url, weight, width_px)` entries.
/// Walks whitespace-separated tokens instead of splitting on commas, because URLs may contain commas.
fn srcset_entries(srcset: &str) -> Vec<(&str, f64, Option<u32>)> {
    let mut entries = Vec::new();
    let mut tokens = srcset.split_whitespace().peekable();
    // Holds the URL from a token like "1x,next.jpg" (no space after the comma).
    let mut carried: Option<&str> = None;
    while let Some(token) = carried.take().or_else(|| tokens.next()) {
        let url = token.trim_matches(',');
        if url.is_empty() {
            continue;
        }
        let mut weight = NO_DESCRIPTOR;
        let mut width_px = None;
        if let Some(next) = tokens.peek() {
            let (descriptor, rest) = match next.split_once(',') {
                Some((d, r)) => (d, Some(r)),
                None => (*next, None),
            };
            if let Some((w, px)) = parse_descriptor(descriptor) {
                weight = w;
                width_px = px;
                tokens.next();
                carried = rest.filter(|r| !r.is_empty());
            }
        }
        entries.push((url, weight, width_px));
    }
    entries
}

/// Returns the largest candidate of a `srcset` value, e.g. `"a.jpg 400w, b.jpg 1600w"` -> `b.jpg`.
/// Walks whitespace-separated tokens instead of splitting on commas, because URLs may contain commas.
pub fn best_srcset_candidate(srcset: &str) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    for (url, weight, _) in srcset_entries(srcset) {
        if best.is_none_or(|(w, _)| weight > w) {
            best = Some((weight, url));
        }
    }
    best.map(|(_, url)| url.to_string())
}

/// Picks the highest-weight `srcset` candidate that resolves to a valid http(s) non-SVG URL.
/// Skipping unresolvable entries prevents `srcset="data:image/gif;base64,... 1w"` from hiding real URLs.
fn best_srcset_entry(srcset: &str, base: &Url) -> Option<(Url, f64, Option<u32>)> {
    let mut best: Option<(Url, f64, Option<u32>)> = None;
    for (raw, weight, width_px) in srcset_entries(srcset) {
        let Some(url) = resolve(base, raw) else {
            continue;
        };
        if best.as_ref().is_none_or(|(_, w, _)| weight > *w) {
            best = Some((url, weight, width_px));
        }
    }
    best
}

fn best_srcset_from_attrs(
    el: ElementRef<'_>,
    base: &Url,
    attrs: &[&str],
) -> Option<(Url, Option<u32>)> {
    let mut best: Option<(Url, f64, Option<u32>)> = None;
    for attr in attrs {
        let Some(value) = el.value().attr(attr) else {
            continue;
        };
        if let Some(entry) = best_srcset_entry(value, base)
            && best.as_ref().is_none_or(|(_, w, _)| entry.1 > *w)
        {
            best = Some(entry);
        }
    }
    best.map(|(url, _, width_px)| (url, width_px))
}

fn resolve(base: &Url, raw: &str) -> Option<Url> {
    let mut url = base.join(raw.trim()).ok()?;
    // SVG is vector art (icons, logos), not a photo format this app handles.
    let is_svg = url
        .path()
        .as_bytes()
        .last_chunk::<4>()
        .is_some_and(|tail| tail.eq_ignore_ascii_case(b".svg"));
    if !matches!(url.scheme(), "http" | "https") || is_svg {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

fn has_image_extension(url: &Url) -> bool {
    url.path()
        .rsplit_once('.')
        .is_some_and(|(_, ext)| is_image_extension(ext))
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn strip_suffix_ignore_case<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = s.len().checked_sub(suffix.len())?;
    let (head, tail) = s.split_at_checked(cut)?;
    tail.eq_ignore_ascii_case(suffix).then_some(head)
}

fn replace_ascii_ignore_case(input: &str, needle: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    let needle_bytes = needle.as_bytes();
    while i < bytes.len() {
        if i + needle_bytes.len() <= bytes.len()
            && bytes[i..i + needle_bytes.len()].eq_ignore_ascii_case(needle_bytes)
        {
            out.push_str(replacement);
            i += needle_bytes.len();
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn is_shopify_str(s: &str) -> bool {
    contains_ascii_ignore_case(s, "/cdn/shop/")
        || contains_ascii_ignore_case(s, "/s/files/")
        || contains_ascii_ignore_case(s, "cdn.shopify.com/")
        || contains_ascii_ignore_case(s, ".shopify.com/")
}

fn is_shopify_url(url: &Url) -> bool {
    let host_match = url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("cdn.shopify.com")
            || strip_suffix_ignore_case(host, ".shopify.com").is_some()
    });
    host_match
        || contains_ascii_ignore_case(url.path(), "/cdn/shop/")
        || contains_ascii_ignore_case(url.path(), "/s/files/")
}

/// Parses the largest positive integer in a `data-widths` attribute such as `"[180, 360, 2048]"`.
fn max_data_width(raw: &str) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut start: Option<usize> = None;
    for (idx, b) in raw.bytes().enumerate() {
        if b.is_ascii_digit() {
            start.get_or_insert(idx);
        } else if let Some(s) = start.take()
            && let Ok(val) = raw[s..idx].parse::<u32>()
            && val > 0
        {
            best = Some(best.map_or(val, |prev| prev.max(val)));
        }
    }
    if let Some(s) = start
        && let Ok(val) = raw[s..].parse::<u32>()
        && val > 0
    {
        best = Some(best.map_or(val, |prev| prev.max(val)));
    }
    best
}

fn resolve_img_attr(base: &Url, raw: &str, max_width: Option<u32>) -> Vec<Url> {
    if !raw.contains('{') {
        return resolve(base, raw).into_iter().collect();
    }
    if !contains_ascii_ignore_case(raw, "{width}") {
        return Vec::new();
    }
    let mut out = Vec::new();
    if is_shopify_str(raw) {
        let stripped = replace_ascii_ignore_case(raw, "_{width}x{height}", "");
        let stripped = replace_ascii_ignore_case(&stripped, "_{width}x", "");
        if stripped != raw
            && !stripped.contains('{')
            && let Some(url) = resolve(base, &stripped)
        {
            out.push(url);
        }
    }
    if let Some(w) = max_width {
        let replaced = replace_ascii_ignore_case(raw, "{width}", &w.to_string());
        if !replaced.contains('{')
            && let Some(url) = resolve(base, &replaced)
            && !out.contains(&url)
        {
            out.push(url);
        }
    }
    out
}

fn all_digits_in_len(s: &str, range: RangeInclusive<usize>) -> bool {
    range.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_dims_pair(s: &str, sep: char, range: RangeInclusive<usize>) -> bool {
    s.split_once(sep)
        .is_some_and(|(a, b)| all_digits_in_len(a, range.clone()) && all_digits_in_len(b, range))
}

/// Dimensions typical of resized thumbnails (`>= 100` on at least one side), avoiding 2-digit print
/// sizes such as `18x24` or `24x36` in filenames.
fn is_thumbnail_dims_pair(s: &str, sep: char) -> bool {
    s.split_once(sep).is_some_and(|(a, b)| {
        all_digits_in_len(a, 2..=5) && all_digits_in_len(b, 2..=5) && (a.len() >= 3 || b.len() >= 3)
    })
}

fn is_positive_number(raw: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    let mut saw_digit = false;
    let mut saw_dot = false;
    for b in raw.bytes() {
        if b.is_ascii_digit() {
            saw_digit = true;
        } else if b == b'.' && !saw_dot {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_digit && raw.parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0)
}

fn is_positive_dimension(raw: &str) -> bool {
    let trimmed = strip_suffix_ignore_case(raw, "px").unwrap_or(raw);
    is_positive_number(trimmed) && trimmed.parse::<f64>().is_ok_and(|v| v <= MAX_DIMENSION_PX)
}

fn url_width_param(url: &Url) -> Option<u32> {
    url.query_pairs().find_map(|(k, v)| {
        if k.eq_ignore_ascii_case("width") || k.eq_ignore_ascii_case("w") {
            let trimmed = strip_suffix_ignore_case(&v, "px").unwrap_or(&v);
            trimmed.parse::<u32>().ok().filter(|&w| w > 0)
        } else {
            None
        }
    })
}

fn split_path_stem_ext(path: &str) -> Option<(&str, &str, &str)> {
    let (dir, filename) = path.rsplit_once('/')?;
    let (stem, ext) = filename.rsplit_once('.')?;
    if !is_image_extension(ext) {
        return None;
    }
    Some((dir, stem, ext))
}

fn is_cloudinary_dim_value(value: &str) -> bool {
    value.eq_ignore_ascii_case("auto")
        || value
            .strip_prefix("auto:")
            .is_some_and(|rest| !rest.is_empty())
        || is_positive_number(value)
}

fn is_cloudinary_resize_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.split(',').all(|token| {
            let Some(prefix) = CLOUDINARY_TRANSFORM_PREFIXES
                .iter()
                .find(|prefix| token.starts_with(**prefix))
            else {
                return false;
            };
            let value = &token[prefix.len()..];
            if value.is_empty() {
                return false;
            }
            match *prefix {
                "w_" | "h_" | "dpr_" => is_cloudinary_dim_value(value),
                _ => true,
            }
        })
}

fn strip_shopify_size_suffix(stem: &str) -> Option<(&str, bool)> {
    let mut s = stem;
    let mut had_crop_or_dpr = false;
    if let Some(head) =
        strip_suffix_ignore_case(s, "@2x").or_else(|| strip_suffix_ignore_case(s, "@3x"))
    {
        s = head;
        had_crop_or_dpr = true;
    }
    for crop in SHOPIFY_CROP_SUFFIXES {
        if let Some(head) = strip_suffix_ignore_case(s, crop) {
            s = head;
            had_crop_or_dpr = true;
            break;
        }
    }
    for named in SHOPIFY_NAMED_SIZES {
        if let Some(head) = strip_suffix_ignore_case(s, named) {
            let ambiguous = !had_crop_or_dpr && SHOPIFY_AMBIGUOUS_NAMED_SIZES.contains(&named);
            return (!head.is_empty()).then_some((head, ambiguous));
        }
    }
    let (prefix, tail) = s.rsplit_once('_')?;
    if prefix.is_empty() {
        return None;
    }
    let is_numeric_size = is_thumbnail_dims_pair(tail, 'x')
        || tail
            .strip_suffix('x')
            .is_some_and(|n| all_digits_in_len(n, 3..=5))
        || tail
            .strip_prefix('x')
            .is_some_and(|n| all_digits_in_len(n, 3..=5));
    is_numeric_size.then_some((prefix, false))
}

fn is_signed_query_param(key: &str, value: &str) -> bool {
    let key_lower = key.to_ascii_lowercase();
    if SIGNED_QUERY_KEYS.contains(&key_lower.as_str()) {
        return true;
    }
    // Imgix signs URLs with `?s=<32-char hex MD5>`.
    key_lower == "s" && value.len() >= 16 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_dimension_param(key: &str, value: &str) -> bool {
    let key_lower = key.to_ascii_lowercase();
    if DIMENSION_QUERY_KEYS.contains(&key_lower.as_str()) {
        return is_positive_dimension(value);
    }
    if key_lower == "resize" {
        return is_dims_pair(value, ',', 1..=5) || is_dims_pair(value, 'x', 1..=5);
    }
    if key_lower == "format" {
        return strip_suffix_ignore_case(value, "w").is_some_and(|n| {
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && n.parse::<u32>()
                    .is_ok_and(|x| x > 0 && (x as f64) <= MAX_DIMENSION_PX)
        });
    }
    false
}

fn is_companion_transform_param(key: &str, value: &str) -> bool {
    let key_lower = key.to_ascii_lowercase();
    match key_lower.as_str() {
        "crop" | "fit" | "pad_color" => true,
        "dpr" => is_positive_number(value),
        "quality" | "q" => {
            value.eq_ignore_ascii_case("auto")
                || (!value.is_empty()
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && value.parse::<u32>().is_ok_and(|n| (1..=100).contains(&n)))
        }
        "auto" => {
            contains_ascii_ignore_case(value, "compress")
                || contains_ascii_ignore_case(value, "format")
        }
        "fm" => matches!(
            value.to_ascii_lowercase().as_str(),
            "webp" | "avif" | "jpg" | "jpeg" | "png" | "pjpg"
        ),
        _ => false,
    }
}

/// Returns `(upgraded_url, is_ambiguous_suffix)` if a rule applies.
fn upgrade_once(url: &Url) -> Option<(Url, bool)> {
    let host = url.host_str().unwrap_or("");
    let path = url.path();

    // 1. Next.js /_next/image proxy.
    if path.ends_with("/_next/image") {
        let inner = url
            .query_pairs()
            .find_map(|(k, v)| (k == "url").then(|| v.into_owned()))?;
        return resolve(url, &inner)
            .filter(|u| u != url)
            .map(|u| (u, false));
    }

    // 2. Cloudflare Image Resizing (/cdn-cgi/image/<options>/<source>).
    if let Some(rest) = path.strip_prefix("/cdn-cgi/image/") {
        let (options, source) = rest.split_once('/')?;
        if options.is_empty() || !options.contains('=') || source.is_empty() {
            return None;
        }
        let mut raw = if source.starts_with("http://") || source.starts_with("https://") {
            source.to_string()
        } else {
            // Strip leading slashes so `/cdn-cgi/image/w=600//assets/a.jpg` stays on the same host
            // instead of becoming a protocol-relative URL `//assets/a.jpg`.
            let rel = source.trim_start_matches('/');
            if rel.is_empty() {
                return None;
            }
            format!("/{rel}")
        };
        if let Some(query) = url.query() {
            raw.push('?');
            raw.push_str(query);
        }
        return resolve(url, &raw).filter(|u| u != url).map(|u| (u, false));
    }

    // 3. Wikimedia /thumb/ URLs (raster formats only; skips SVG/PDF/DJVU/video posters).
    if (host.eq_ignore_ascii_case("upload.wikimedia.org") || path.contains("/wikipedia/"))
        && let Some((prefix, after)) = path.split_once("/thumb/")
    {
        let (orig_rel, _) = after.rsplit_once('/')?;
        if !orig_rel.is_empty() {
            let mut upgraded = url.clone();
            upgraded.set_path(&format!("{prefix}/{orig_rel}"));
            upgraded.set_query(None);
            if has_image_extension(&upgraded) && upgraded != *url {
                return Some((upgraded, false));
            }
        }
        return None;
    }

    // 4. Wix static.wixstatic.com/media/<file>/v1/(fill|fit|crop)/...
    if host.eq_ignore_ascii_case("static.wixstatic.com") && path.starts_with("/media/") {
        let (prefix, after) = path.split_once("/v1/")?;
        if after.starts_with("fill/") || after.starts_with("fit/") || after.starts_with("crop/") {
            let mut upgraded = url.clone();
            upgraded.set_path(prefix);
            upgraded.set_query(None);
            if has_image_extension(&upgraded) && upgraded != *url {
                return Some((upgraded, false));
            }
        }
        return None;
    }

    // 5. Cloudinary res.cloudinary.com/.../image/upload/<transforms>/...
    if host.eq_ignore_ascii_case("res.cloudinary.com")
        && let Some((prefix, after)) = path.split_once("/image/upload/")
    {
        let segments: Vec<&str> = after.split('/').collect();
        if segments.iter().any(|s| s.starts_with("s--")) {
            return None;
        }
        let mut drop_count = 0;
        let mut has_dim = false;
        for seg in segments.iter().take(segments.len().saturating_sub(1)) {
            if is_cloudinary_resize_segment(seg) {
                has_dim |= seg
                    .split(',')
                    .any(|t| t.starts_with("w_") || t.starts_with("h_"));
                drop_count += 1;
            } else {
                break;
            }
        }
        if drop_count > 0 && has_dim {
            let remaining = segments[drop_count..].join("/");
            let mut upgraded = url.clone();
            upgraded.set_path(&format!("{prefix}/image/upload/{remaining}"));
            if upgraded != *url {
                return Some((upgraded, false));
            }
        }
        return None;
    }

    // 6. WordPress /wp-content/uploads/ size suffixes (-768x512, -scaled).
    if contains_ascii_ignore_case(path, "/wp-content/uploads/")
        && let Some((dir, stem, ext)) = split_path_stem_ext(path)
    {
        let stripped = strip_suffix_ignore_case(stem, "-scaled")
            .filter(|prefix| !prefix.is_empty())
            .or_else(|| {
                stem.rsplit_once('-')
                    .filter(|(prefix, dims)| {
                        !prefix.is_empty() && is_thumbnail_dims_pair(dims, 'x')
                    })
                    .map(|(prefix, _)| prefix)
            });
        if let Some(new_stem) = stripped {
            let mut upgraded = url.clone();
            upgraded.set_path(&format!("{dir}/{new_stem}.{ext}"));
            if upgraded != *url {
                return Some((upgraded, false));
            }
        }
    }

    // 7. Shopify legacy filename size suffix (preserves query for a subsequent pass).
    if is_shopify_url(url)
        && let Some((dir, stem, ext)) = split_path_stem_ext(path)
        && let Some((new_stem, ambiguous)) = strip_shopify_size_suffix(stem)
    {
        let mut upgraded = url.clone();
        upgraded.set_path(&format!("{dir}/{new_stem}.{ext}"));
        if upgraded != *url {
            return Some((upgraded, ambiguous));
        }
    }

    // 8. Twitter/X pbs.twimg.com/media/... -> name=orig.
    if host.eq_ignore_ascii_case("pbs.twimg.com")
        && path.starts_with("/media/")
        && url.query().is_some()
    {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if pairs.iter().any(|(k, v)| k == "name" && v != "orig") {
            let updated: Vec<(String, String)> = pairs
                .into_iter()
                .map(|(k, v)| {
                    if k == "name" {
                        (k, "orig".to_string())
                    } else {
                        (k, v)
                    }
                })
                .collect();
            let mut upgraded = url.clone();
            upgraded.query_pairs_mut().clear().extend_pairs(&updated);
            if upgraded != *url {
                return Some((upgraded, false));
            }
        }
    }

    // 9. Resize query parameters (Shopify, Squarespace, Imgix, Contentful, Sanity, Fastly, etc.).
    if (has_image_extension(url) || is_shopify_url(url)) && url.query().is_some() {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if pairs.iter().any(|(k, v)| is_signed_query_param(k, v)) {
            return None;
        }
        if !pairs.iter().any(|(k, v)| is_dimension_param(k, v)) {
            return None;
        }
        let kept: Vec<(String, String)> = pairs
            .iter()
            .filter(|(k, v)| !is_dimension_param(k, v) && !is_companion_transform_param(k, v))
            .cloned()
            .collect();
        if kept.len() >= pairs.len() {
            return None;
        }
        let mut upgraded = url.clone();
        if kept.is_empty() {
            upgraded.set_query(None);
        } else {
            upgraded.query_pairs_mut().clear().extend_pairs(&kept);
        }
        if upgraded != *url {
            return Some((upgraded, false));
        }
    }

    None
}

/// Returns `(chain, is_ambiguous_suffix)` ordered from most-upgraded URL down to unmodified `url`.
fn upgrade_chain(url: &Url) -> (Vec<Url>, bool) {
    let mut chain = vec![url.clone()];
    let mut ambiguous = false;
    for _ in 0..MAX_UPGRADE_PASSES {
        let current = chain.last().expect("chain is non-empty");
        let Some((next, step_ambiguous)) = upgrade_once(current) else {
            break;
        };
        if chain.contains(&next) {
            break;
        }
        ambiguous |= step_ambiguous;
        chain.push(next);
    }
    chain.reverse();
    (chain, ambiguous)
}

/// Returns the full-resolution upgraded form of `url`, or `None` if no rule applies.
pub fn upgrade_image_url(url: &Url) -> Option<Url> {
    let (chain, _) = upgrade_chain(url);
    (chain.len() > 1).then(|| chain[0].clone())
}

/// Candidate annotated with whether its primary URL relied on an ambiguous filename suffix strip
/// (such as `_small`/`_large`), plus the non-speculative fallback URL to revert to on collision.
struct BuiltCandidate {
    candidate: ImageCandidate,
    ambiguous_unstripped: Option<ImageCandidate>,
}

/// Builds a candidate with any applicable high-res upgrades for a single resolved image URL.
pub fn candidate_for_url(url: Url) -> ImageCandidate {
    build_candidate(&[url])
        .expect("single URL always yields a candidate")
        .candidate
}

fn build_candidate(raw_urls: &[Url]) -> Option<BuiltCandidate> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    let mut primary_ambiguous = false;
    let mut unstripped_seen = HashSet::new();
    let mut unstripped_ordered = Vec::new();

    for (idx, raw) in raw_urls.iter().enumerate() {
        let (chain, ambiguous) = upgrade_chain(raw);
        if idx == 0 {
            primary_ambiguous = ambiguous;
        }
        for (pos, candidate) in chain.into_iter().enumerate() {
            let s: String = candidate.into();
            if !(ambiguous && pos == 0) && unstripped_seen.insert(s.clone()) {
                unstripped_ordered.push(s.clone());
            }
            if seen.insert(s.clone()) {
                ordered.push(s);
            }
        }
    }
    let mut iter = ordered.into_iter();
    let url = iter.next()?;
    let fallbacks = iter.take(MAX_FALLBACKS).collect();
    let ambiguous_unstripped = if primary_ambiguous {
        let mut u_iter = unstripped_ordered.into_iter();
        u_iter.next().map(|u_url| ImageCandidate {
            url: u_url,
            fallbacks: u_iter.take(MAX_FALLBACKS).collect(),
        })
    } else {
        None
    };
    Some(BuiltCandidate {
        candidate: ImageCandidate { url, fallbacks },
        ambiguous_unstripped,
    })
}

fn dedup_key(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
}

fn push_unique_fallback(fallbacks: &mut Vec<String>, primary: &str, candidate: String) {
    if fallbacks.len() >= MAX_FALLBACKS || candidate == primary || fallbacks.contains(&candidate) {
        return;
    }
    fallbacks.push(candidate);
}

fn merge_into(existing: &mut ImageCandidate, incoming: ImageCandidate) {
    if existing.url.starts_with("http://") && incoming.url.starts_with("https://") {
        let old_primary = std::mem::replace(&mut existing.url, incoming.url);
        let old_fallbacks = std::mem::take(&mut existing.fallbacks);
        let primary = existing.url.clone();
        push_unique_fallback(&mut existing.fallbacks, &primary, old_primary);
        for fb in incoming.fallbacks.into_iter().chain(old_fallbacks) {
            push_unique_fallback(&mut existing.fallbacks, &primary, fb);
        }
    } else {
        let primary = existing.url.clone();
        for fb in std::iter::once(incoming.url).chain(incoming.fallbacks) {
            push_unique_fallback(&mut existing.fallbacks, &primary, fb);
        }
    }
}

fn insert_plain(
    candidates: &mut Vec<BuiltCandidate>,
    index_by_key: &mut HashMap<String, usize>,
    entry: BuiltCandidate,
) {
    let key = dedup_key(&entry.candidate.url);
    if let Some(&idx) = index_by_key.get(key) {
        merge_into(&mut candidates[idx].candidate, entry.candidate);
        return;
    }
    let idx = candidates.len();
    index_by_key.insert(key.to_string(), idx);
    candidates.push(entry);
}

fn push_candidate(
    candidates: &mut Vec<BuiltCandidate>,
    index_by_key: &mut HashMap<String, usize>,
    reverted_keys: &mut HashSet<String>,
    incoming: BuiltCandidate,
) {
    let key = dedup_key(&incoming.candidate.url).to_string();
    if reverted_keys.contains(&key)
        && let Some(reverted) = incoming.ambiguous_unstripped
    {
        insert_plain(
            candidates,
            index_by_key,
            BuiltCandidate {
                candidate: reverted,
                ambiguous_unstripped: None,
            },
        );
        return;
    }
    if let Some(&idx) = index_by_key.get(&key) {
        // Two distinct product images (e.g. `shirt_small.jpg` and `shirt_large.jpg`, or
        // `shirt.jpg` and `shirt_large.jpg`) must not collapse into one candidate when they only
        // collided via an ambiguous named-size suffix strip.
        let existing_unstripped_key = candidates[idx]
            .ambiguous_unstripped
            .as_ref()
            .map(|c| dedup_key(&c.url).to_string());
        let incoming_unstripped_key = incoming
            .ambiguous_unstripped
            .as_ref()
            .map(|c| dedup_key(&c.url).to_string());
        let distinct_ambiguous = match (&existing_unstripped_key, &incoming_unstripped_key) {
            (Some(a), Some(b)) => a != b,
            (Some(_), None) | (None, Some(_)) => true,
            (None, None) => false,
        };
        if distinct_ambiguous {
            reverted_keys.insert(key.clone());
            // If the existing slot itself was speculatively stripped, revert it in place to its
            // unstripped URL so both variants survive independently.
            if let Some(reverted) = candidates[idx].ambiguous_unstripped.take() {
                index_by_key.remove(&key);
                let new_key = dedup_key(&reverted.url).to_string();
                candidates[idx].candidate = reverted;
                index_by_key.insert(new_key, idx);
            }
            let next_entry = match incoming.ambiguous_unstripped {
                Some(reverted) => BuiltCandidate {
                    candidate: reverted,
                    ambiguous_unstripped: None,
                },
                None => incoming,
            };
            insert_plain(candidates, index_by_key, next_entry);
            return;
        }
        merge_into(&mut candidates[idx].candidate, incoming.candidate);
        return;
    }
    let idx = candidates.len();
    index_by_key.insert(key, idx);
    candidates.push(incoming);
}

/// Collects image candidates from `html`, in document order, deduplicated across the page.
/// Each candidate puts the highest-resolution URL first and keeps safer fallbacks behind it.
pub fn extract_image_candidates(html: &str, base: &Url) -> Vec<ImageCandidate> {
    let document = Html::parse_document(html);
    let mut index_by_key = HashMap::new();
    let mut reverted_keys = HashSet::new();
    let mut candidates = Vec::new();

    for element in document.select(&IMAGE_SELECTOR) {
        let el = element.value();
        match el.name() {
            "img" => {
                let max_width = el.attr("data-widths").and_then(max_data_width);
                let mut raw_urls = Vec::new();
                for attr in HIRES_IMG_ATTRS {
                    if let Some(value) = el.attr(attr) {
                        raw_urls.extend(resolve_img_attr(base, value, max_width));
                    }
                }
                let srcset_best = best_srcset_from_attrs(element, base, &SRCSET_ATTRS);
                let mut lazy = Vec::new();
                for attr in LAZY_IMG_ATTRS {
                    if let Some(value) = el.attr(attr) {
                        lazy.extend(resolve_img_attr(base, value, max_width));
                    }
                }
                let src = el
                    .attr("src")
                    .map(|value| resolve_img_attr(base, value, max_width))
                    .unwrap_or_default();

                if let Some((srcset_url, srcset_w)) = srcset_best {
                    let src_wider = src
                        .first()
                        .and_then(url_width_param)
                        .zip(srcset_w)
                        .is_some_and(|(sw, ssw)| sw > ssw);
                    if src_wider {
                        raw_urls.extend(src);
                        raw_urls.push(srcset_url);
                    } else {
                        raw_urls.push(srcset_url);
                        raw_urls.extend(src);
                    }
                    raw_urls.extend(lazy);
                } else {
                    raw_urls.extend(lazy);
                    raw_urls.extend(src);
                }

                if let Some(candidate) = build_candidate(&raw_urls) {
                    push_candidate(
                        &mut candidates,
                        &mut index_by_key,
                        &mut reverted_keys,
                        candidate,
                    );
                }
            }
            "source" => {
                // <source src> belongs to <video>/<audio>, so only srcset attributes are read here.
                if let Some((srcset_url, _)) = best_srcset_from_attrs(element, base, &SRCSET_ATTRS)
                    && let Some(candidate) = build_candidate(&[srcset_url])
                {
                    push_candidate(
                        &mut candidates,
                        &mut index_by_key,
                        &mut reverted_keys,
                        candidate,
                    );
                }
            }
            // A link straight to an image file is usually the full-size version.
            "a" => {
                if let Some(url) = el
                    .attr("href")
                    .and_then(|raw| resolve(base, raw))
                    .filter(has_image_extension)
                    && let Some(candidate) = build_candidate(&[url])
                {
                    push_candidate(
                        &mut candidates,
                        &mut index_by_key,
                        &mut reverted_keys,
                        candidate,
                    );
                }
            }
            "meta" => {
                let key = el.attr("property").or_else(|| el.attr("name"));
                if matches!(
                    key,
                    Some(
                        "og:image"
                            | "og:image:secure_url"
                            | "og:image:url"
                            | "twitter:image"
                            | "twitter:image:src"
                    )
                ) && let Some(url) = el.attr("content").and_then(|raw| resolve(base, raw))
                    && let Some(candidate) = build_candidate(&[url])
                {
                    push_candidate(
                        &mut candidates,
                        &mut index_by_key,
                        &mut reverted_keys,
                        candidate,
                    );
                }
            }
            "link" => {
                let is_preload = el.attr("rel").is_some_and(|rel| {
                    rel.split_whitespace()
                        .any(|token| token.eq_ignore_ascii_case("preload"))
                });
                let is_image = el
                    .attr("as")
                    .is_some_and(|value| value.eq_ignore_ascii_case("image"));
                if is_preload && is_image {
                    let mut raw_urls = Vec::new();
                    if let Some((srcset_url, _)) =
                        best_srcset_from_attrs(element, base, &["imagesrcset"])
                    {
                        raw_urls.push(srcset_url);
                    }
                    if let Some(href) = el.attr("href").and_then(|raw| resolve(base, raw)) {
                        raw_urls.push(href);
                    }
                    if let Some(candidate) = build_candidate(&raw_urls) {
                        push_candidate(
                            &mut candidates,
                            &mut index_by_key,
                            &mut reverted_keys,
                            candidate,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    candidates
        .into_iter()
        .map(|entry| entry.candidate)
        .collect()
}

/// Collects the primary absolute http(s) image URLs from `html`, in document order, without duplicates.
pub fn extract_image_urls(html: &str, base: &Url) -> Vec<String> {
    extract_image_candidates(html, base)
        .into_iter()
        .map(|candidate| candidate.url)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract(html: &str) -> Vec<String> {
        let base = Url::parse("https://example.com/gallery/page.html").unwrap();
        extract_image_urls(html, &base)
    }

    fn extract_candidates(html: &str) -> Vec<ImageCandidate> {
        let base = Url::parse("https://example.com/gallery/page.html").unwrap();
        extract_image_candidates(html, &base)
    }

    fn upgrade(raw: &str) -> Option<String> {
        let url = Url::parse(raw).unwrap();
        upgrade_image_url(&url).map(String::from)
    }

    #[test]
    fn srcset_picks_the_largest_candidate() {
        assert_eq!(
            best_srcset_candidate("a.jpg 400w, b.jpg 1600w, c.jpg 800w").as_deref(),
            Some("b.jpg")
        );
        assert_eq!(
            best_srcset_candidate("a.jpg 1x,b.jpg 2x").as_deref(),
            Some("b.jpg")
        );
        assert_eq!(
            best_srcset_candidate("a.jpg, b.jpg 3x").as_deref(),
            Some("b.jpg")
        );
        assert_eq!(
            best_srcset_candidate("only.jpg").as_deref(),
            Some("only.jpg")
        );
        assert_eq!(best_srcset_candidate("  ").as_deref(), None);
    }

    #[test]
    fn srcset_keeps_commas_inside_urls() {
        assert_eq!(
            best_srcset_candidate("/img/w_400,h_300/a.jpg 400w, /img/w_900,h_600/a.jpg 900w")
                .as_deref(),
            Some("/img/w_900,h_600/a.jpg")
        );
    }

    #[test]
    fn resolves_relative_urls_and_skips_non_http() {
        let urls = extract(
            r#"<img src="thumb.jpg"><img src="/abs/b.png"><img src="//cdn.example.org/c.webp">
               <img src="data:image/gif;base64,AAAA"><img src="javascript:void(0)">
               <img src="/static/logo.SVG?v=2">"#,
        );
        assert_eq!(
            urls,
            [
                "https://example.com/gallery/thumb.jpg",
                "https://example.com/abs/b.png",
                "https://cdn.example.org/c.webp",
            ]
        );
    }

    #[test]
    fn prefers_srcset_over_src_and_reads_lazy_attributes() {
        let candidates = extract_candidates(
            r#"<img src="small.jpg" srcset="small.jpg 400w, big.jpg 2000w">
               <img src="placeholder.gif" data-src="real.jpg">
               <picture><source srcset="pic.avif 1x, pic@2x.avif 2x"><img src="pic.jpg"></picture>"#,
        );
        assert_eq!(
            candidates,
            [
                ImageCandidate {
                    url: "https://example.com/gallery/big.jpg".into(),
                    fallbacks: vec!["https://example.com/gallery/small.jpg".into()],
                },
                ImageCandidate {
                    url: "https://example.com/gallery/real.jpg".into(),
                    fallbacks: vec!["https://example.com/gallery/placeholder.gif".into()],
                },
                ImageCandidate {
                    url: "https://example.com/gallery/pic@2x.avif".into(),
                    fallbacks: vec![],
                },
                ImageCandidate {
                    url: "https://example.com/gallery/pic.jpg".into(),
                    fallbacks: vec![],
                },
            ]
        );
    }

    #[test]
    fn includes_image_links_and_social_images_but_not_pages_or_video() {
        let urls = extract(
            r#"<head><meta property="og:image" content="/social.jpg">
               <meta name="description" content="/not-an-image.jpg"></head>
               <a href="full/photo.JPEG?size=orig#top">full size</a>
               <a href="other-page.html">next</a>
               <video><source src="clip.mp4"></video>"#,
        );
        assert_eq!(
            urls,
            [
                "https://example.com/social.jpg",
                "https://example.com/gallery/full/photo.JPEG?size=orig",
            ]
        );
    }

    #[test]
    fn removes_duplicates() {
        let urls = extract(r#"<img src="a.jpg"><a href="a.jpg">a</a><img src="a.jpg#x">"#);
        assert_eq!(urls, ["https://example.com/gallery/a.jpg"]);
    }

    #[test]
    fn shopify_query_upgrade_and_src_wider_than_srcset() {
        let candidates = extract_candidates(
            r#"<img src="//shop.example.com/cdn/shop/files/IMG_5067.jpg?crop=center&amp;height=2048&amp;v=123&amp;width=1331"
                    srcset="//shop.example.com/cdn/shop/files/IMG_5067.jpg?v=123&amp;width=540 540w, //shop.example.com/cdn/shop/files/IMG_5067.jpg?v=123&amp;width=1296 1296w">"#,
        );
        assert_eq!(
            candidates,
            [ImageCandidate {
                url: "https://shop.example.com/cdn/shop/files/IMG_5067.jpg?v=123".into(),
                fallbacks: vec![
                    "https://shop.example.com/cdn/shop/files/IMG_5067.jpg?crop=center&height=2048&v=123&width=1331".into(),
                    "https://shop.example.com/cdn/shop/files/IMG_5067.jpg?v=123&width=1296".into(),
                ],
            }]
        );
    }

    #[test]
    fn shopify_legacy_suffixes_upgrade_without_touching_normal_names() {
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/photo_600x600.jpg?v=1").as_deref(),
            Some("https://shop.example.com/cdn/shop/files/photo.jpg?v=1")
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/photo_800x.jpg?v=1").as_deref(),
            Some("https://shop.example.com/cdn/shop/files/photo.jpg?v=1")
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/photo_x800.jpg?v=1").as_deref(),
            Some("https://shop.example.com/cdn/shop/files/photo.jpg?v=1")
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/photo_600x600_crop_center@2x.jpg?v=1")
                .as_deref(),
            Some("https://shop.example.com/cdn/shop/files/photo.jpg?v=1")
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/photo_large.png").as_deref(),
            Some("https://shop.example.com/cdn/shop/files/photo.png")
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/photo_small.jpg").as_deref(),
            Some("https://shop.example.com/cdn/shop/files/photo.jpg")
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/IMG_5067.jpg"),
            None
        );
        assert_eq!(
            upgrade("https://shop.example.com/cdn/shop/files/model_4x4.jpg"),
            None
        );
    }

    #[test]
    fn shopify_width_template_resolves_original_and_max_width_fallback() {
        let candidates = extract_candidates(
            r#"<img data-src="//shop.example.com/cdn/shop/files/item_{width}x.jpg?v=42"
                    data-widths="[180, 360, 1080, 2048]">"#,
        );
        assert_eq!(
            candidates,
            [ImageCandidate {
                url: "https://shop.example.com/cdn/shop/files/item.jpg?v=42".into(),
                fallbacks: vec![
                    "https://shop.example.com/cdn/shop/files/item_2048x.jpg?v=42".into(),
                ],
            }]
        );
        assert!(!candidates[0].url.contains("%7Bwidth%7D"));
    }

    #[test]
    fn dedupes_http_og_image_with_https_secure_url_and_img() {
        let candidates = extract_candidates(
            r#"<head>
                 <meta property="og:image" content="http://shop.example.com/cdn/shop/files/a.jpg?v=9">
                 <meta property="og:image:secure_url" content="https://shop.example.com/cdn/shop/files/a.jpg?v=9">
               </head>
               <img src="https://shop.example.com/cdn/shop/files/a.jpg?v=9&width=700">"#,
        );
        assert_eq!(candidates.len(), 1);
        assert_eq!(
            candidates[0].url,
            "https://shop.example.com/cdn/shop/files/a.jpg?v=9"
        );
        assert!(
            candidates[0]
                .fallbacks
                .contains(&"http://shop.example.com/cdn/shop/files/a.jpg?v=9".to_string())
        );
        assert!(
            candidates[0].fallbacks.contains(
                &"https://shop.example.com/cdn/shop/files/a.jpg?v=9&width=700".to_string()
            )
        );
    }

    #[test]
    fn data_srcset_is_used_when_srcset_is_only_a_data_placeholder() {
        let candidates = extract_candidates(
            r#"<img srcset="data:image/gif;base64,AAAA 1w"
                    data-srcset="https://example.com/small.jpg 400w, https://example.com/big.jpg 2000w">"#,
        );
        assert_eq!(
            candidates,
            [ImageCandidate {
                url: "https://example.com/big.jpg".into(),
                fallbacks: vec![],
            }]
        );
    }

    #[test]
    fn explicit_hires_attributes_beat_srcset_and_src() {
        let candidates = extract_candidates(
            r#"<img src="thumb.jpg" srcset="mid.jpg 1000w" data-zoom-image="zoom.jpg">
               <img src="thumb2.jpg" data-large_image="large2.jpg">
               <img src="thumb3.jpg" data-orig-file="orig3.jpg">"#,
        );
        assert_eq!(
            candidates[0],
            ImageCandidate {
                url: "https://example.com/gallery/zoom.jpg".into(),
                fallbacks: vec![
                    "https://example.com/gallery/mid.jpg".into(),
                    "https://example.com/gallery/thumb.jpg".into(),
                ],
            }
        );
        assert_eq!(candidates[1].url, "https://example.com/gallery/large2.jpg");
        assert_eq!(candidates[2].url, "https://example.com/gallery/orig3.jpg");
    }

    #[test]
    fn extracts_link_preload_image_candidates() {
        let candidates = extract_candidates(
            r#"<head>
                 <link rel="preload" as="image"
                       href="https://shop.example.com/cdn/shop/files/hero.jpg?v=1&width=800"
                       imagesrcset="https://shop.example.com/cdn/shop/files/hero.jpg?v=1&width=400 400w, https://shop.example.com/cdn/shop/files/hero.jpg?v=1&width=1200 1200w">
                 <link rel="preload" as="style" href="https://example.com/site.css">
               </head>"#,
        );
        assert_eq!(
            candidates,
            [ImageCandidate {
                url: "https://shop.example.com/cdn/shop/files/hero.jpg?v=1".into(),
                fallbacks: vec![
                    "https://shop.example.com/cdn/shop/files/hero.jpg?v=1&width=1200".into(),
                    "https://shop.example.com/cdn/shop/files/hero.jpg?v=1&width=800".into(),
                ],
            }]
        );
    }

    #[test]
    fn wordpress_upgrades_dimensions_and_scaled_chains() {
        assert_eq!(
            upgrade("https://example.com/wp-content/uploads/2026/01/photo-768x512.jpg").as_deref(),
            Some("https://example.com/wp-content/uploads/2026/01/photo.jpg")
        );
        assert_eq!(
            upgrade("https://example.com/wp-content/uploads/2026/01/photo-scaled.jpg").as_deref(),
            Some("https://example.com/wp-content/uploads/2026/01/photo.jpg")
        );
        let chained = candidate_for_url(
            Url::parse("https://example.com/wp-content/uploads/2026/01/photo-scaled-768x512.jpg")
                .unwrap(),
        );
        assert_eq!(
            chained,
            ImageCandidate {
                url: "https://example.com/wp-content/uploads/2026/01/photo.jpg".into(),
                fallbacks: vec![
                    "https://example.com/wp-content/uploads/2026/01/photo-scaled.jpg".into(),
                    "https://example.com/wp-content/uploads/2026/01/photo-scaled-768x512.jpg"
                        .into(),
                ],
            }
        );
    }

    #[test]
    fn wikimedia_upgrades_raster_thumbs_and_skips_non_raster_originals() {
        assert_eq!(
            upgrade(
                "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Cat.jpg/800px-Cat.jpg"
            )
            .as_deref(),
            Some("https://upload.wikimedia.org/wikipedia/commons/a/ab/Cat.jpg")
        );
        assert_eq!(
            upgrade(
                "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Logo.svg/500px-Logo.svg.png"
            ),
            None
        );
    }

    #[test]
    fn nextjs_cloudflare_wix_cloudinary_squarespace_twitter_and_generic_rules() {
        // Next.js relative, absolute, and chained over Shopify resize URL.
        assert_eq!(
            upgrade("https://example.com/_next/image?url=%2Fimg%2Fhero.jpg&w=640&q=75").as_deref(),
            Some("https://example.com/img/hero.jpg")
        );
        assert_eq!(
            upgrade(
                "https://example.com/_next/image?url=https%3A%2F%2Fcdn.example.org%2Fa.png&w=1080"
            )
            .as_deref(),
            Some("https://cdn.example.org/a.png")
        );
        let chained_next = candidate_for_url(
            Url::parse(
                "https://example.com/_next/image?url=https%3A%2F%2Fshop.example.com%2Fcdn%2Fshop%2Ffiles%2Fp.jpg%3Fv%3D1%26width%3D600&w=640&q=75",
            )
            .unwrap(),
        );
        assert_eq!(
            chained_next,
            ImageCandidate {
                url: "https://shop.example.com/cdn/shop/files/p.jpg?v=1".into(),
                fallbacks: vec![
                    "https://shop.example.com/cdn/shop/files/p.jpg?v=1&width=600".into(),
                    "https://example.com/_next/image?url=https%3A%2F%2Fshop.example.com%2Fcdn%2Fshop%2Ffiles%2Fp.jpg%3Fv%3D1%26width%3D600&w=640&q=75".into(),
                ],
            }
        );

        // Cloudflare Image Resizing (relative and absolute).
        assert_eq!(
            upgrade("https://example.com/cdn-cgi/image/width=600,quality=80/assets/pic.jpg")
                .as_deref(),
            Some("https://example.com/assets/pic.jpg")
        );
        assert_eq!(
            upgrade(
                "https://example.com/cdn-cgi/image/width=600,fit=cover/https://cdn.example.org/pic.jpg"
            )
            .as_deref(),
            Some("https://cdn.example.org/pic.jpg")
        );

        // Wix.
        assert_eq!(
            upgrade(
                "https://static.wixstatic.com/media/abc123~mv2.jpg/v1/fill/w_400,h_300/abc123~mv2.jpg"
            )
            .as_deref(),
            Some("https://static.wixstatic.com/media/abc123~mv2.jpg")
        );

        // Cloudinary: resize segment stripped, signed URL and effect segment untouched.
        assert_eq!(
            upgrade(
                "https://res.cloudinary.com/demo/image/upload/w_600,c_fill,q_auto/v123/cat.jpg"
            )
            .as_deref(),
            Some("https://res.cloudinary.com/demo/image/upload/v123/cat.jpg")
        );
        assert_eq!(
            upgrade("https://res.cloudinary.com/demo/image/upload/s--AbCd1234--/w_600/cat.jpg"),
            None
        );
        assert_eq!(
            upgrade("https://res.cloudinary.com/demo/image/upload/e_blur:300,w_600/cat.jpg"),
            None
        );

        // Squarespace.
        assert_eq!(
            upgrade("https://images.example.com/photo.jpg?format=500w").as_deref(),
            Some("https://images.example.com/photo.jpg")
        );
        assert_eq!(
            upgrade("https://images.example.com/photo.jpg?format=png"),
            None
        );

        // Twitter/X.
        assert_eq!(
            upgrade("https://pbs.twimg.com/media/AbCdEf.jpg?format=jpg&name=medium").as_deref(),
            Some("https://pbs.twimg.com/media/AbCdEf.jpg?format=jpg&name=orig")
        );

        // Generic query params & guards.
        assert_eq!(
            upgrade("https://cdn.example.com/photo.jpg?w=800&q=75&fit=crop").as_deref(),
            Some("https://cdn.example.com/photo.jpg")
        );
        assert_eq!(
            upgrade("https://cdn.example.com/photo.jpg?w=800&sig=abc"),
            None
        );
        assert_eq!(
            upgrade("https://cdn.example.com/photo.jpg?h=deadbeef"),
            None
        );
        assert_eq!(upgrade("https://example.com/image.php?id=1&w=800"), None);
        assert_eq!(upgrade("https://example.com/photo.jpg?size=orig"), None);

        // Edge cases: Cloudflare double slash, Cloudinary non-numeric folder, Imgix hex signature,
        // numeric timestamps in `h=`, and 2-digit print sizes in WordPress/Shopify filenames.
        assert_eq!(
            upgrade("https://example.com/cdn-cgi/image/width=600//assets/pic.jpg").as_deref(),
            Some("https://example.com/assets/pic.jpg")
        );
        assert_eq!(
            upgrade("https://res.cloudinary.com/demo/image/upload/w_photos/cat.jpg"),
            None
        );
        assert_eq!(
            upgrade("https://res.cloudinary.com/demo/image/upload/w_600/w_photos/cat.jpg")
                .as_deref(),
            Some("https://res.cloudinary.com/demo/image/upload/w_photos/cat.jpg")
        );
        assert_eq!(
            upgrade("https://foo.imgix.net/photo.jpg?w=800&s=0123456789abcdef0123456789abcdef"),
            None
        );
        assert_eq!(
            upgrade("https://cdn.example.com/photo.jpg?h=1700000001"),
            None
        );
        assert_eq!(
            upgrade("https://example.com/wp-content/uploads/2026/01/poster-18x24.jpg"),
            None
        );
        assert_eq!(
            upgrade("https://example.com/wp-content/uploads/2026/01/photo-150x150.jpg").as_deref(),
            Some("https://example.com/wp-content/uploads/2026/01/photo.jpg")
        );
    }

    #[test]
    fn colliding_shopify_named_variants_stay_distinct_and_descriptors_handle_placeholders() {
        // Distinct merchant variants (`shirt_small`, `shirt_medium`, `shirt_large`) must not
        // collapse onto one candidate and lose photos.
        let variants = extract_candidates(
            r#"<img src="https://shop.example.com/cdn/shop/files/shirt_small.jpg?v=1">
               <img src="https://shop.example.com/cdn/shop/files/shirt_medium.jpg?v=1">
               <img src="https://shop.example.com/cdn/shop/files/shirt_large.jpg?v=1">"#,
        );
        assert_eq!(
            variants.iter().map(|c| c.url.as_str()).collect::<Vec<_>>(),
            [
                "https://shop.example.com/cdn/shop/files/shirt_small.jpg?v=1",
                "https://shop.example.com/cdn/shop/files/shirt_medium.jpg?v=1",
                "https://shop.example.com/cdn/shop/files/shirt_large.jpg?v=1",
            ]
        );

        // An un-suffixed original alongside a `_large` variant keeps both distinct too.
        let with_base = extract_candidates(
            r#"<img src="https://shop.example.com/cdn/shop/files/shirt.jpg?v=1">
               <img src="https://shop.example.com/cdn/shop/files/shirt_large.jpg?v=1">"#,
        );
        assert_eq!(
            with_base.iter().map(|c| c.url.as_str()).collect::<Vec<_>>(),
            [
                "https://shop.example.com/cdn/shop/files/shirt.jpg?v=1",
                "https://shop.example.com/cdn/shop/files/shirt_large.jpg?v=1",
            ]
        );

        // Descriptor-less placeholder `srcset` yields to explicit `data-srcset`, and uppercase
        // descriptors (`800W`, `2X`) are parsed.
        let lazy = extract_candidates(
            r#"<img srcset="https://example.com/placeholder.jpg"
                    data-srcset="https://example.com/real.jpg 800W">"#,
        );
        assert_eq!(lazy[0].url, "https://example.com/real.jpg");
        assert_eq!(
            best_srcset_candidate("a.jpg 1X, b.jpg 2X").as_deref(),
            Some("b.jpg")
        );
    }
}
