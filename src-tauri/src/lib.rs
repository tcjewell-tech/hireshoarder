pub mod net;
pub mod output;
pub mod scrape;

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
#[tauri::command]
async fn scan_page(
    client: tauri::State<'_, reqwest::Client>,
    url: String,
) -> Result<Vec<String>, String> {
    let page = net::fetch(&client, net::parse_http_url(&url)?, net::MAX_PAGE_BYTES).await?;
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(net::build_client().expect("error while building the HTTP client"))
        .invoke_handler(tauri::generate_handler![pick_output_folder, scan_page])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
