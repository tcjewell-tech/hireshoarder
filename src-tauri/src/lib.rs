pub mod folder;
pub mod images;
pub mod net;
pub mod output;
pub mod recycle;
pub mod scrape;

use std::path::{Path, PathBuf};

use image::ImageFormat;
use images::{ConvertTo, ImageCache, ImageInfo, LoadedImage, Source};
use serde::Serialize;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

/// Opens the native folder picker (for the source folder and the output folder).
/// Returns `None` if the user cancels.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Option<String> {
    app.dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|folder| folder.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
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
    let page = http.fetch(typed, net::MAX_PAGE_BYTES, local).await?;
    let is_image = page
        .content_type
        .as_deref()
        .is_some_and(|kind| kind.starts_with("image/"));
    let urls = if is_image {
        vec![page.url.into()]
    } else {
        scrape::extract_image_urls(&String::from_utf8_lossy(&page.bytes), &page.url)
    };
    // Images may come from the local network only if the page itself did.
    // That is judged by the server the page was really fetched from, after any redirects.
    let source = Source::Web {
        allow_private: page.from_local_network,
    };
    cache.start_scan(source, &urls);
    Ok(urls)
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

/// Loads one image of the current scan (a download, or a file of the scanned folder), checks it
/// and keeps it for previewing and saving. `url` is the address or file path the scan returned.
/// Returns `None` when it turned out not to be an image (a web page, an unsupported format).
#[tauri::command]
async fn load_image(
    http: State<'_, net::Http>,
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<Option<ImageInfo>, String> {
    const STALE: &str = "This image is not part of the current scan.";
    const FAILED: &str = "Image processing failed.";
    // Only what the current scan returned is loaded, with that scan's reach.
    let (bytes, file) = match cache.scan_permits(&url).ok_or(STALE)? {
        Source::Web { allow_private } => {
            let target = net::parse_http_url(&url)?;
            let download = http
                .fetch(target, net::MAX_IMAGE_BYTES, allow_private)
                .await?;
            (download.bytes, None)
        }
        Source::Folder => {
            let path = PathBuf::from(&url);
            let from = path.clone();
            let bytes = tauri::async_runtime::spawn_blocking(move || {
                folder::read_file(&from, net::MAX_IMAGE_BYTES)
            })
            .await
            .map_err(|_| FAILED.to_string())??;
            (bytes, Some(path))
        }
    };
    // A new scan may have started while this one loaded.
    if cache.scan_permits(&url).is_none() {
        return Err(STALE.into());
    }
    if !images::is_supported_image(&bytes) {
        return Ok(None);
    }
    // Decoding is CPU work, so it runs off the async threads.
    let key = url.clone();
    let loaded = tauri::async_runtime::spawn_blocking(move || match file {
        Some(path) => images::inspect_file(&path, bytes),
        None => images::inspect(&key, bytes),
    })
    .await
    .map_err(|_| FAILED.to_string())??;
    let info = loaded.info.clone();
    cache.insert(loaded)?;
    Ok(Some(info))
}

/// PNG preview of an image loaded with `load_image`.
#[tauri::command]
async fn thumbnail(
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<tauri::ipc::Response, String> {
    let image = cache.get(&url).ok_or("Image is not loaded.")?;
    Ok(tauri::ipc::Response::new(image.thumbnail.clone()))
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

/// Writes one loaded image into `dir` under a name that does not exist yet,
/// converting it to the chosen format on the way.
pub fn save_image(
    dir: &Path,
    image: &LoadedImage,
    convert_to: ConvertTo,
) -> Result<String, String> {
    let from_disk;
    let original = match &image.file {
        Some(path) => {
            from_disk = folder::read_file(path, net::MAX_IMAGE_BYTES)?;
            &from_disk
        }
        None => &image.bytes,
    };
    let (bytes, extension) = images::output_file(original, image.format, convert_to)?;
    output::write_new_file(dir, &image.info.file_stem, extension, &bytes)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|err| format!("Could not save: {err}"))
}

/// Moves the WebP or AVIF original of a saved image to the Recycle Bin (ADR-014).
/// `Ok(false)`: there is nothing to move (another format, or a download).
fn recycle_original(image: &LoadedImage) -> Result<bool, String> {
    let replaced = matches!(image.format, ImageFormat::WebP | ImageFormat::Avif);
    let Some(path) = image.file.as_deref().filter(|_| replaced) else {
        return Ok(false);
    };
    let original = folder::read_file(path, net::MAX_IMAGE_BYTES)?;
    if images::is_animated(&original, image.format) {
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
    let dir = Path::new(&folder).to_path_buf();
    if !dir.is_dir() {
        return Err(format!("The output folder does not exist: {folder}"));
    }
    let images: Vec<_> = urls.into_iter().map(|url| (cache.get(&url), url)).collect();
    // Converting and writing is slow work, so it runs off the async threads.
    tauri::async_runtime::spawn_blocking(move || {
        images
            .into_iter()
            .map(|(image, url)| {
                let result = image
                    .ok_or_else(|| "Image is not loaded. Scan again.".to_string())
                    .and_then(|image| Ok((save_image(&dir, &image, convert_to)?, image)));
                let mut outcome = SaveOutcome {
                    url,
                    path: None,
                    error: None,
                    recycled: false,
                    kept: None,
                };
                match result {
                    Ok((path, image)) => {
                        outcome.path = Some(path);
                        if recycle_originals {
                            match recycle_original(&image) {
                                Ok(recycled) => outcome.recycled = recycled,
                                Err(reason) => outcome.kept = Some(reason),
                            }
                        }
                    }
                    Err(error) => outcome.error = Some(error),
                }
                outcome
            })
            .collect()
    })
    .await
    .map_err(|_| "Saving failed.".to_string())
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
            thumbnail,
            save_images
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hireshoard-{}-{name}", std::process::id()));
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
        .unwrap();
        let png = images::inspect(
            "https://example.com/photo.png",
            images::tests::sample(8, 8, ImageFormat::Png),
        )
        .unwrap();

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

        let loaded = images::inspect_file(&source, webp.clone()).unwrap();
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
        let from_folder = images::inspect_file(&path, jpg).unwrap();
        assert_eq!(recycle_original(&from_folder), Ok(false));

        let webp = images::tests::sample(8, 8, ImageFormat::WebP);
        let download = images::inspect("https://example.com/a.webp", webp.clone()).unwrap();
        assert_eq!(recycle_original(&download), Ok(false));

        let path = dir.join("moving.webp");
        let animated = images::inspect_file(&path, webp).unwrap();
        std::fs::write(&path, b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02").unwrap();
        assert!(
            recycle_original(&animated)
                .unwrap_err()
                .contains("animated")
        );
        assert!(path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Real network, real files. Run by hand: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs internet access"]
    fn live_scan_download_convert_and_save() {
        let dir = temp_dir("live");
        let saved = tauri::async_runtime::block_on(async {
            let http = net::Http::new().unwrap();
            let page_url = net::parse_http_url("https://en.wikipedia.org/wiki/Cat").unwrap();
            let page = http
                .fetch(page_url, net::MAX_PAGE_BYTES, false)
                .await
                .unwrap();
            let urls = scrape::extract_image_urls(&String::from_utf8_lossy(&page.bytes), &page.url);
            println!("found {} image URLs", urls.len());
            assert!(urls.len() > 5);

            let mut saved = Vec::new();
            for url in urls.iter().take(12) {
                let target = net::parse_http_url(url).unwrap();
                let Ok(download) = http.fetch(target, net::MAX_IMAGE_BYTES, false).await else {
                    continue;
                };
                let Ok(image) = images::inspect(url, download.bytes) else {
                    continue;
                };
                println!(
                    "{} x {} {} {url}",
                    image.info.width, image.info.height, image.info.extension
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
