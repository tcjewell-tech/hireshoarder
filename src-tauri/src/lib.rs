pub mod output;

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![pick_output_folder])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
