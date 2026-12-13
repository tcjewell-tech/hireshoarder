//! Finds image URLs in a page's HTML. Everything here is pure: no network, no files.

use std::collections::HashSet;

use reqwest::Url;
use scraper::{Html, Selector};

const IMAGE_EXTENSIONS: [&str; 9] = [
    "jpg", "jpeg", "png", "webp", "avif", "gif", "bmp", "tif", "tiff",
];
/// `src` is often a tiny placeholder on lazy-loading pages; the `data-*` ones hold the real image.
const IMG_URL_ATTRS: [&str; 4] = ["src", "data-src", "data-lazy-src", "data-original"];
const SRCSET_ATTRS: [&str; 2] = ["srcset", "data-srcset"];
/// A candidate with no descriptor counts as 1x.
const ONE_X: f64 = 1000.0;

/// "800w" -> 800, "2x" -> 2000. Widths and densities share one scale so they can be compared.
fn descriptor_weight(token: &str) -> Option<f64> {
    let (number, scale) = if let Some(n) = token.strip_suffix('w') {
        (n, 1.0)
    } else {
        (token.strip_suffix('x')?, ONE_X)
    };
    number
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v * scale)
}

/// Returns the largest candidate of a `srcset` value, e.g. `"a.jpg 400w, b.jpg 1600w"` -> `b.jpg`.
/// Walks whitespace-separated tokens instead of splitting on commas, because URLs may contain commas.
pub fn best_srcset_candidate(srcset: &str) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    let mut tokens = srcset.split_whitespace().peekable();
    // Holds the URL from a token like "1x,next.jpg" (no space after the comma).
    let mut carried: Option<&str> = None;
    while let Some(token) = carried.take().or_else(|| tokens.next()) {
        let url = token.trim_matches(',');
        if url.is_empty() {
            continue;
        }
        let mut weight = ONE_X;
        if let Some(next) = tokens.peek() {
            let (descriptor, rest) = match next.split_once(',') {
                Some((d, r)) => (d, Some(r)),
                None => (*next, None),
            };
            if let Some(w) = descriptor_weight(descriptor) {
                weight = w;
                tokens.next();
                carried = rest.filter(|r| !r.is_empty());
            }
        }
        if best.is_none_or(|(w, _)| weight > w) {
            best = Some((weight, url));
        }
    }
    best.map(|(_, url)| url.to_string())
}

fn resolve(base: &Url, raw: &str) -> Option<Url> {
    let mut url = base.join(raw.trim()).ok()?;
    // SVG is vector art (icons, logos), not a photo format this app handles.
    let is_svg = url.path().to_ascii_lowercase().ends_with(".svg");
    if !matches!(url.scheme(), "http" | "https") || is_svg {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

fn has_image_extension(url: &Url) -> bool {
    url.path()
        .rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Collects absolute http(s) image URLs from `html`, in document order, without duplicates.
/// For each `<img>`/`<source>` with a `srcset`, only the largest candidate is kept.
pub fn extract_image_urls(html: &str, base: &Url) -> Vec<String> {
    let document = Html::parse_document(html);
    let selector = Selector::parse("img, source, a[href], meta[content]").expect("valid selector");
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    let mut push = |url: Option<Url>| {
        if let Some(url) = url.map(String::from)
            && seen.insert(url.clone())
        {
            urls.push(url);
        }
    };

    for element in document.select(&selector) {
        let el = element.value();
        match el.name() {
            "img" | "source" => {
                let largest = SRCSET_ATTRS
                    .iter()
                    .filter_map(|attr| el.attr(attr))
                    .find_map(best_srcset_candidate);
                if let Some(candidate) = largest {
                    push(resolve(base, &candidate));
                } else if el.name() == "img" {
                    // <source src> belongs to <video>/<audio>, so only <img> is read here.
                    for attr in IMG_URL_ATTRS {
                        push(el.attr(attr).and_then(|raw| resolve(base, raw)));
                    }
                }
            }
            // A link straight to an image file is usually the full-size version.
            "a" => push(
                el.attr("href")
                    .and_then(|raw| resolve(base, raw))
                    .filter(has_image_extension),
            ),
            "meta" => {
                let key = el.attr("property").or_else(|| el.attr("name"));
                if matches!(key, Some("og:image" | "og:image:url" | "twitter:image")) {
                    push(el.attr("content").and_then(|raw| resolve(base, raw)));
                }
            }
            _ => {}
        }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract(html: &str) -> Vec<String> {
        let base = Url::parse("https://example.com/gallery/page.html").unwrap();
        extract_image_urls(html, &base)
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
        let urls = extract(
            r#"<img src="small.jpg" srcset="small.jpg 400w, big.jpg 2000w">
               <img src="placeholder.gif" data-src="real.jpg">
               <picture><source srcset="pic.avif 1x, pic@2x.avif 2x"><img src="pic.jpg"></picture>"#,
        );
        assert_eq!(
            urls,
            [
                "https://example.com/gallery/big.jpg",
                "https://example.com/gallery/placeholder.gif",
                "https://example.com/gallery/real.jpg",
                "https://example.com/gallery/pic@2x.avif",
                "https://example.com/gallery/pic.jpg",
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
}
