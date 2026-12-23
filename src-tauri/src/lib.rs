pub mod folder;
pub mod images;
pub mod net;
pub mod output;
pub mod recycle;
pub mod scrape;

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use image::ImageFormat;
use images::{ConvertTo, ImageCache, LoadedImage, STALE_SCAN_ERROR, Source};
use serde::Serialize;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

/// Opens the native folder picker (for the source folder and the output folder).
/// Returns `None` if the user cancels.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .blocking_pick_folder()
            .and_then(|folder| folder.into_path().ok())
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

/// Loads a web page and returns the image URLs found in it.
/// If the address is itself an image, returns just that address.
/// Starts a new session: images from the previous scan are dropped from memory.
#[tauri::command]
async fn scan_page(
    http: State<'_, net::Http>,
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<Vec<String>, String> {
    let typed = net::parse_http_url(&url)?;
    // The user typed this address, so a local one (a NAS, a dev server) is allowed. A public
    // address goes through the public-only client and cannot be bounced to a local one.
    let local = net::is_private(&typed).await;
    let page = http.fetch_page(typed, local).await?;
    let is_image = page
        .content_type
        .as_deref()
        .is_some_and(|kind| kind.starts_with("image/"))
        || images::is_supported_image(&page.bytes);
    let page_url_str = page.url.as_str().to_string();
    let candidates = if is_image {
        vec![scrape::candidate_for_url(page.url)]
    } else {
        scrape::extract_image_candidates(&String::from_utf8_lossy(&page.bytes), &page.url)
    };
    // Images may come from the local network only if the page itself did.
    // That is judged by the server the page was really fetched from, after any redirects.
    let source = Source::Web {
        allow_private: page.from_local_network,
    };
    let scan_id = cache.start_scan_candidates(
        source,
        candidates
            .iter()
            .map(|candidate| (candidate.url.clone(), candidate.fallbacks.clone())),
    );
    // Reuse already-downloaded bytes for a direct image URL so `load_image` does not fetch twice.
    if is_image {
        cache.set_prefetched(scan_id, page_url_str, page.bytes);
    }
    Ok(candidates
        .into_iter()
        .map(|candidate| candidate.url)
        .collect())
}

/// Lists the image files directly inside a folder on this PC, as full paths.
/// Starts a new session, like `scan_page`. The paths are then loaded with `load_image`.
#[tauri::command]
async fn scan_folder(cache: State<'_, ImageCache>, folder: String) -> Result<Vec<String>, String> {
    let dir = PathBuf::from(folder);
    let files = tauri::async_runtime::spawn_blocking(move || folder::list_images(&dir))
        .await
        .map_err(|_| "Could not open the folder.".to_string())??;
    let paths: Vec<String> = files
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    cache.start_scan(Source::Folder, &paths);
    Ok(paths)
}

const IMAGE_FAILED_ERROR: &str = "Image processing failed.";

async fn fetch_best_web_candidate(
    http: &net::Http,
    cache: &ImageCache,
    scan_id: u64,
    key: &str,
    fallbacks: &[String],
    allow_private: bool,
) -> Result<Option<images::Inspected>, String> {
    let mut last_was_non_image = false;
    let mut last_err = None;
    for candidate_url in std::iter::once(key).chain(fallbacks.iter().map(String::as_str)) {
        if !cache.is_current_scan(scan_id) {
            return Err(STALE_SCAN_ERROR.into());
        }
        let bytes = if let Some(prefetched) = cache.take_prefetched(scan_id, candidate_url) {
            prefetched
        } else {
            let target = match net::parse_http_url(candidate_url) {
                Ok(url) => url,
                Err(err) => {
                    last_was_non_image = false;
                    last_err = Some(err);
                    continue;
                }
            };
            match http
                .fetch(target, net::MAX_IMAGE_BYTES, allow_private)
                .await
            {
                Ok(download) => download.bytes,
                Err(err) => {
                    last_was_non_image = false;
                    last_err = Some(err);
                    continue;
                }
            }
        };
        // A new scan may have started while this one downloaded.
        if !cache.is_current_scan(scan_id) {
            return Err(STALE_SCAN_ERROR.into());
        }
        // Decoding is CPU work, so it runs off the async threads.
        let key_owned = key.to_string();
        let candidate_owned = candidate_url.to_string();
        let inspected = tauri::async_runtime::spawn_blocking(move || {
            images::inspect_if_supported_as(&key_owned, &candidate_owned, bytes)
        })
        .await
        .map_err(|_| IMAGE_FAILED_ERROR.to_string())?;
        match inspected {
            Ok(Some(inspected)) => return Ok(Some(inspected)),
            Ok(None) => last_was_non_image = true,
            Err(err) => {
                last_was_non_image = false;
                last_err = Some(err);
            }
        }
    }
    if last_was_non_image {
        Ok(None)
    } else {
        Err(last_err.unwrap_or_else(|| IMAGE_FAILED_ERROR.into()))
    }
}

/// Loads one image of the current scan (a download, or a file of the scanned folder), checks it,
/// caches it for saving, and returns its metadata plus preview in one binary response.
/// `url` is the address or file path the scan returned.
/// Returns an empty response when it turned out not to be an image (a web page, an unsupported format).
#[tauri::command]
async fn load_image(
    http: State<'_, net::Http>,
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<tauri::ipc::Response, String> {
    // Only what the current scan returned is loaded, with that scan's reach.
    let (scan_id, source, fallbacks) = cache.scan_candidates(&url).ok_or(STALE_SCAN_ERROR)?;
    let inspected = match source {
        Source::Web { allow_private } => {
            fetch_best_web_candidate(&http, &cache, scan_id, &url, &fallbacks, allow_private)
                .await?
        }
        Source::Folder => {
            // Reading and decoding run together on a single blocking task.
            let path = PathBuf::from(&url);
            tauri::async_runtime::spawn_blocking(move || {
                let bytes = folder::read_file(&path, net::MAX_IMAGE_BYTES)?;
                images::inspect_file_if_supported(&path, bytes)
            })
            .await
            .map_err(|_| IMAGE_FAILED_ERROR.to_string())??
        }
    };
    let Some(inspected) = inspected else {
        return Ok(tauri::ipc::Response::new(Vec::new()));
    };
    // Atomically verify the scan generation and memory budget while inserting.
    let stored = cache.insert_for_scan(scan_id, inspected.image)?;
    let payload = images::encode_loaded_image(&stored.info, &inspected.preview);
    Ok(tauri::ipc::Response::new(payload))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOutcome {
    pub url: String,
    pub path: Option<String>,
    pub error: Option<String>,
    /// The original was moved to the Recycle Bin.
    pub recycled: bool,
    /// Why an original that should have been moved is still there.
    pub kept: Option<String>,
}

fn read_original(image: &LoadedImage) -> Result<Cow<'_, [u8]>, String> {
    match &image.file {
        Some(path) => folder::read_file(path, net::MAX_IMAGE_BYTES).map(Cow::Owned),
        None => Ok(Cow::Borrowed(&image.bytes)),
    }
}

fn write_converted(
    dir: &Path,
    image: &LoadedImage,
    original: &[u8],
    convert_to: ConvertTo,
) -> Result<String, String> {
    let (bytes, extension) = images::output_file(original, image.format, convert_to)?;
    output::write_new_file(dir, &image.info.file_stem, extension, &bytes)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|err| format!("Could not save: {err}"))
}

/// Writes one loaded image into `dir` under a name that does not exist yet,
/// converting it to the chosen format on the way.
pub fn save_image(
    dir: &Path,
    image: &LoadedImage,
    convert_to: ConvertTo,
) -> Result<String, String> {
    let original = read_original(image)?;
    write_converted(dir, image, &original, convert_to)
}

/// Moves the WebP or AVIF original of a saved image to the Recycle Bin (ADR-014),
/// reusing the `original` bytes already read during saving.
/// `Ok(false)`: there is nothing to move (another format, or a download).
fn recycle_original_bytes(image: &LoadedImage, original: &[u8]) -> Result<bool, String> {
    let replaced = matches!(image.format, ImageFormat::WebP | ImageFormat::Avif);
    let Some(path) = image.file.as_deref().filter(|_| replaced) else {
        return Ok(false);
    };
    if images::is_animated(original, image.format) {
        return Err("it is animated, and only its first frame was saved".into());
    }
    recycle::recycle(path).map(|()| true)
}

/// Saves the chosen images into the output folder. One failure does not stop the rest.
/// With `recycle_originals`, each WebP or AVIF file of the source folder is moved to the
/// Recycle Bin once its converted copy is written.
#[tauri::command]
async fn save_images(
    cache: State<'_, ImageCache>,
    urls: Vec<String>,
    folder: String,
    convert_to: ConvertTo,
    recycle_originals: bool,
) -> Result<Vec<SaveOutcome>, String> {
    let dir = PathBuf::from(&folder);
    let images = cache.get_many(urls);
    // Checking the destination, converting and writing can block, so all of it runs off async threads.
    let outcomes = tauri::async_runtime::spawn_blocking(move || {
        if !dir.is_dir() {
            return Err(format!("The output folder does not exist: {folder}"));
        }
        Ok(images
            .into_iter()
            .map(|(image, url)| {
                let mut outcome = SaveOutcome {
                    url,
                    path: None,
                    error: None,
                    recycled: false,
                    kept: None,
                };
                let Some(image) = image else {
                    outcome.error = Some("Image is not loaded. Scan again.".to_string());
                    return outcome;
                };
                let original = match read_original(&image) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        outcome.error = Some(error);
                        return outcome;
                    }
                };
                match write_converted(&dir, &image, &original, convert_to) {
                    Ok(path) => {
                        outcome.path = Some(path);
                        if recycle_originals {
                            match recycle_original_bytes(&image, &original) {
                                Ok(recycled) => outcome.recycled = recycled,
                                Err(reason) => outcome.kept = Some(reason),
                            }
                        }
                    }
                    Err(error) => outcome.error = Some(error),
                }
                outcome
            })
            .collect::<Vec<_>>())
    })
    .await
    .map_err(|_| "Saving failed.".to_string())??;
    for outcome in &outcomes {
        if outcome.recycled {
            cache.remove(&outcome.url);
        }
    }
    Ok(outcomes)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(net::Http::new().expect("error while building the HTTP clients"))
        .manage(ImageCache::default())
        .invoke_handler(tauri::generate_handler![
            pick_folder,
            scan_page,
            scan_folder,
            load_image,
            save_images
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hireshoarder-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saving_converts_avif_and_never_overwrites() {
        let dir = temp_dir("save");
        let avif = images::inspect(
            "https://example.com/photo.avif",
            images::tests::SAMPLE_AVIF.to_vec(),
        )
        .unwrap()
        .image;
        let png = images::inspect(
            "https://example.com/photo.png",
            images::tests::sample(8, 8, ImageFormat::Png),
        )
        .unwrap()
        .image;

        let first = save_image(&dir, &avif, ConvertTo::Jpg).unwrap();
        let second = save_image(&dir, &avif, ConvertTo::Jpg).unwrap();
        let original = save_image(&dir, &png, ConvertTo::Png).unwrap();

        assert!(first.ends_with("photo.jpg"));
        assert!(second.ends_with("photo_2.jpg"));
        assert!(original.ends_with("photo.png"));
        assert_eq!(
            image::guess_format(&std::fs::read(&first).unwrap()).unwrap(),
            ImageFormat::Jpeg
        );
        assert_eq!(std::fs::read(&original).unwrap(), png.bytes);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_from_a_folder_is_converted_from_disk_and_left_untouched() {
        let dir = temp_dir("from-folder");
        let source = dir.join("My Cat.webp");
        let webp = images::tests::sample(8, 8, ImageFormat::WebP);
        std::fs::write(&source, &webp).unwrap();

        let loaded = images::inspect_file(&source, webp.clone()).unwrap().image;
        assert_eq!(loaded.info.file_stem, "My Cat");
        assert!(loaded.bytes.is_empty());

        // Output folder = source folder: the new file sits next to the original.
        let saved = save_image(&dir, &loaded, ConvertTo::Png).unwrap();
        assert!(saved.ends_with("My Cat.png"));
        assert_eq!(
            image::guess_format(&std::fs::read(&saved).unwrap()).unwrap(),
            ImageFormat::Png
        );
        assert_eq!(std::fs::read(&source).unwrap(), webp);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_still_webp_and_avif_files_from_a_folder_are_recycled() {
        let dir = temp_dir("recycle-rules");
        let path = dir.join("photo.jpg");
        let jpg = images::tests::sample(8, 8, ImageFormat::Jpeg);
        std::fs::write(&path, &jpg).unwrap();
        let from_folder = images::inspect_file(&path, jpg).unwrap().image;
        assert_eq!(recycle_original_bytes(&from_folder, b""), Ok(false));

        let webp = images::tests::sample(8, 8, ImageFormat::WebP);
        let download = images::inspect("https://example.com/a.webp", webp.clone())
            .unwrap()
            .image;
        assert_eq!(recycle_original_bytes(&download, &webp), Ok(false));

        let path = dir.join("moving.webp");
        let animated = images::inspect_file(&path, webp).unwrap().image;
        let animated_bytes = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02";
        std::fs::write(&path, animated_bytes).unwrap();
        assert!(
            recycle_original_bytes(&animated, animated_bytes)
                .unwrap_err()
                .contains("animated")
        );
        assert!(path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fetch_best_web_candidate_falls_back_cleanly() {
        use std::collections::HashMap;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let png = images::tests::sample(8, 8, ImageFormat::Png);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits: Arc<Mutex<HashMap<String, usize>>> = Arc::new(Mutex::new(HashMap::new()));
        let hits_thread = Arc::clone(&hits);
        let png_thread = png.clone();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(11) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                *hits_thread.lock().unwrap().entry(path.clone()).or_insert(0) += 1;
                let (status, content_type, body): (&str, &str, &[u8]) = match path.as_str() {
                    "/ok.png" | "/fallback_ok.png" => ("200 OK", "image/png", &png_thread),
                    "/soft404.jpg" | "/also_html.jpg" => {
                        ("200 OK", "text/html", b"<html>not an image</html>")
                    }
                    _ => ("404 Not Found", "text/plain", b"missing"),
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(header.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
            }
        });

        let base = format!("http://{addr}");
        let http = net::Http::new().unwrap();
        let cache = ImageCache::with_budget(1024 * 1024);
        let source = Source::Web {
            allow_private: true,
        };
        let cases = [
            (
                format!("{base}/ok.png"),
                vec![format!("{base}/fallback_ok.png")],
            ),
            (
                format!("{base}/missing.jpg"),
                vec![format!("{base}/fallback_ok.png")],
            ),
            (
                format!("{base}/soft404.jpg"),
                vec![format!("{base}/fallback_ok.png")],
            ),
            (
                format!("{base}/missing2.jpg"),
                vec![format!("{base}/also_html.jpg")],
            ),
            (
                format!("{base}/missing3.jpg"),
                vec![format!("{base}/missing4.jpg")],
            ),
            (
                format!("{base}/soft404.jpg"),
                vec![format!("{base}/missing5.jpg")],
            ),
        ];
        let scan_id = cache.start_scan_candidates(source, cases.clone());

        let results: Vec<Result<Option<images::Inspected>, String>> =
            tauri::async_runtime::block_on(async {
                let mut out = Vec::new();
                for (key, fallbacks) in &cases {
                    out.push(
                        fetch_best_web_candidate(&http, &cache, scan_id, key, fallbacks, true)
                            .await,
                    );
                }
                out
            });
        server.join().unwrap();

        // 1. Primary 200 PNG succeeds without requesting fallback.
        let r0 = results[0].as_ref().unwrap().as_ref().unwrap();
        assert_eq!(r0.image.info.url, format!("{base}/ok.png"));
        assert_eq!(r0.image.info.file_stem, "ok");

        // 2. Primary 404 falls back to 200 PNG; key stays primary, stem comes from fallback.
        let r1 = results[1].as_ref().unwrap().as_ref().unwrap();
        assert_eq!(r1.image.info.url, format!("{base}/missing.jpg"));
        assert_eq!(r1.image.info.file_stem, "fallback_ok");

        // 3. Primary 200 HTML (soft-404) falls back to 200 PNG.
        let r2 = results[2].as_ref().unwrap().as_ref().unwrap();
        assert_eq!(r2.image.info.url, format!("{base}/soft404.jpg"));
        assert_eq!(r2.image.info.file_stem, "fallback_ok");

        // 4. Primary 404 + fallback 200 HTML -> quietly skipped as Ok(None).
        assert!(results[3].as_ref().unwrap().is_none());

        // 5. Both 404 -> Err.
        assert!(results[4].is_err());

        // 6. Primary 200 HTML (soft-404) + fallback 404 -> preserves fallback Err instead of masking.
        assert!(results[5].is_err());

        // Confirm fallback_ok.png was only hit for cases 2 and 3 (not case 1).
        assert_eq!(hits.lock().unwrap().get("/fallback_ok.png"), Some(&2));
    }

    #[test]
    fn prefetched_direct_image_reuses_bytes_without_second_download() {
        let http = net::Http::new().unwrap();
        let cache = ImageCache::with_budget(1024 * 1024);
        let url = "http://127.0.0.1:9/direct.png".to_string();
        let scan_id = cache.start_scan_candidates(
            Source::Web {
                allow_private: true,
            },
            [(url.clone(), Vec::new())],
        );
        let png = images::tests::sample(12, 10, ImageFormat::Png);
        cache.set_prefetched(scan_id, url.clone(), png);

        let inspected = tauri::async_runtime::block_on(fetch_best_web_candidate(
            &http,
            &cache,
            scan_id,
            &url,
            &[],
            true,
        ))
        .unwrap()
        .unwrap();
        assert_eq!(inspected.image.info.url, url);
        assert_eq!(
            (inspected.image.info.width, inspected.image.info.height),
            (12, 10)
        );
    }

    /// Real network, real files. Run by hand: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs internet access"]
    fn live_scan_download_convert_and_save() {
        let dir = temp_dir("live");
        let saved = tauri::async_runtime::block_on(async {
            let http = net::Http::new().unwrap();
            let cache = ImageCache::default();
            let page_url = net::parse_http_url("https://en.wikipedia.org/wiki/Cat").unwrap();
            let page = http.fetch_page(page_url, false).await.unwrap();
            let candidates =
                scrape::extract_image_candidates(&String::from_utf8_lossy(&page.bytes), &page.url);
            println!("found {} image candidates", candidates.len());
            assert!(candidates.len() > 5);

            let scan_id = cache.start_scan_candidates(
                Source::Web {
                    allow_private: false,
                },
                candidates
                    .iter()
                    .map(|c| (c.url.clone(), c.fallbacks.clone())),
            );

            let mut saved = Vec::new();
            for candidate in candidates.iter().take(12) {
                let Ok(Some(inspected)) = fetch_best_web_candidate(
                    &http,
                    &cache,
                    scan_id,
                    &candidate.url,
                    &candidate.fallbacks,
                    false,
                )
                .await
                else {
                    continue;
                };
                let image = inspected.image;
                println!(
                    "{} x {} {} {}",
                    image.info.width, image.info.height, image.info.extension, candidate.url
                );
                saved.push(save_image(&dir, &image, ConvertTo::Jpg).unwrap());
            }
            saved
        });
        assert!(saved.len() >= 3, "saved only {}", saved.len());
        // A local address reached from a public page must be refused.
        let blocked = tauri::async_runtime::block_on(async {
            let http = net::Http::new().unwrap();
            let local = net::parse_http_url("http://localhost:9/a.png").unwrap();
            http.fetch(local, net::MAX_IMAGE_BYTES, false).await
        });
        assert!(blocked.is_err_and(|err| err.starts_with("Blocked")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
