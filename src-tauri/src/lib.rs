pub mod images;
pub mod net;
pub mod output;
pub mod scrape;

use std::path::Path;

use images::{ImageCache, ImageInfo, LoadedImage};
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
    client: State<'_, reqwest::Client>,
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<Vec<String>, String> {
    let page = net::fetch(&client, net::parse_http_url(&url)?, net::MAX_PAGE_BYTES).await?;
    cache.clear();
    let is_image = page
        .content_type
        .as_deref()
        .is_some_and(|kind| kind.starts_with("image/"));
    if is_image {
        return Ok(vec![page.url.into()]);
    }
    let html = String::from_utf8_lossy(&page.bytes);
    Ok(scrape::extract_image_urls(&html, &page.url))
}

/// Downloads one image, checks it and keeps it in memory for previewing and saving.
#[tauri::command]
async fn load_image(
    client: State<'_, reqwest::Client>,
    cache: State<'_, ImageCache>,
    url: String,
) -> Result<ImageInfo, String> {
    let download = net::fetch(&client, net::parse_http_url(&url)?, net::MAX_IMAGE_BYTES).await?;
    // Decoding is CPU work, so it runs off the async threads.
    let key = url.clone();
    let loaded =
        tauri::async_runtime::spawn_blocking(move || images::inspect(&key, download.bytes))
            .await
            .map_err(|_| "Image processing failed.".to_string())??;
    let info = loaded.info.clone();
    cache.insert(loaded);
    Ok(info)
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

/// Writes one loaded image into `dir` under a name that does not exist yet.
pub fn save_image(dir: &Path, image: &LoadedImage) -> Result<String, String> {
    output::write_new_file(
        dir,
        &image.info.file_stem,
        &image.info.extension,
        &image.bytes,
    )
    .map(|path| path.to_string_lossy().into_owned())
    .map_err(|err| format!("Could not save: {err}"))
}

/// Saves the chosen images into the output folder. One failure does not stop the rest.
#[tauri::command]
async fn save_images(
    cache: State<'_, ImageCache>,
    urls: Vec<String>,
    folder: String,
) -> Result<Vec<SaveOutcome>, String> {
    let dir = Path::new(&folder);
    if !dir.is_dir() {
        return Err(format!("The output folder does not exist: {folder}"));
    }
    Ok(urls
        .into_iter()
        .map(|url| {
            let result = cache
                .get(&url)
                .ok_or_else(|| "Image is not loaded. Scan the page again.".to_string())
                .and_then(|image| save_image(dir, &image));
            let (path, error) = match result {
                Ok(path) => (Some(path), None),
                Err(error) => (None, Some(error)),
            };
            SaveOutcome { url, path, error }
        })
        .collect())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(net::build_client().expect("error while building the HTTP client"))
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
