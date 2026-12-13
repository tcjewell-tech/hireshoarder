pub mod images;
pub mod net;
pub mod output;
pub mod scrape;

use std::path::Path;

use images::{ConvertTo, ImageCache, ImageInfo, LoadedImage};
use serde::Serialize;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

/// Opens the native folder picker. Returns `None` if the user cancels.
#[tauri::command]
async fn pick_output_folder(app: tauri::AppHandle) -> Option<String> {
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
    cache.start_scan(page.from_local_network, &urls);
    Ok(urls)
}

/// Downloads one image, checks it and keeps it in memory for previewing and saving.
/// Returns `None` when the address turned out not to be an image (a web page, an unsupported format).
#[tauri::command]
async fn load_image(
    http: State<'_, net::Http>,
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<Option<ImageInfo>, String> {
    const STALE: &str = "This image is not part of the current scan.";
    // Only addresses the current scan returned are fetched, with that scan's reach.
    let allow_private = cache.scan_permits(&url).ok_or(STALE)?;
    let target = net::parse_http_url(&url)?;
    let download = http
        .fetch(target, net::MAX_IMAGE_BYTES, allow_private)
        .await?;
    // A new scan may have started while this download ran.
    if cache.scan_permits(&url).is_none() {
        return Err(STALE.into());
    }
    if !images::is_supported_image(&download.bytes) {
        return Ok(None);
    }
    // Decoding is CPU work, so it runs off the async threads.
    let key = url.clone();
    let loaded =
        tauri::async_runtime::spawn_blocking(move || images::inspect(&key, download.bytes))
            .await
            .map_err(|_| "Image processing failed.".to_string())??;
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
}

/// Writes one loaded image into `dir` under a name that does not exist yet,
/// converting WebP and AVIF on the way.
pub fn save_image(
    dir: &Path,
    image: &LoadedImage,
    convert_to: ConvertTo,
) -> Result<String, String> {
    let (bytes, extension) = images::output_file(image, convert_to)?;
    output::write_new_file(dir, &image.info.file_stem, extension, &bytes)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|err| format!("Could not save: {err}"))
}

/// Saves the chosen images into the output folder. One failure does not stop the rest.
#[tauri::command]
async fn save_images(
    cache: State<'_, ImageCache>,
    urls: Vec<String>,
    folder: String,
    convert_to: ConvertTo,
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
                    .ok_or_else(|| "Image is not loaded. Scan the page again.".to_string())
                    .and_then(|image| save_image(&dir, &image, convert_to));
                let (path, error) = match result {
                    Ok(path) => (Some(path), None),
                    Err(error) => (None, Some(error)),
                };
                SaveOutcome { url, path, error }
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
            pick_output_folder,
            scan_page,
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
    use image::ImageFormat;

    fn temp_dir(name: &str) -> std::path::PathBuf {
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
        let original = save_image(&dir, &png, ConvertTo::Jpg).unwrap();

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
