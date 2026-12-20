//! A folder on this PC as an image source. Files are only read here; `recycle.rs` can remove one (ADR-014).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::images::is_image_extension;

/// Whether the file name ends like a format this app handles. The bytes are checked on load.
pub fn has_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(is_image_extension)
}

/// The image files directly inside `dir`, sorted by name. Subfolders are not searched.
pub fn list_images(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|err| format!("Could not open the folder: {err}"))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| has_image_extension(path))
        .collect();
    files.sort();
    Ok(files)
}

/// Reads one file, refusing anything larger than `max_bytes`.
pub fn read_file(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let too_large = || format!("The file is larger than {} MB.", max_bytes / (1024 * 1024));
    let file = File::open(path).map_err(|err| format!("Could not read the file: {err}"))?;
    let size = file
        .metadata()
        .map_err(|err| format!("Could not read the file: {err}"))?
        .len();
    if size > max_bytes as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| format!("Could not read the file: {err}"))?;
    if bytes.len() > max_bytes {
        return Err(too_large());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_image_files_directly_in_the_folder() {
        let dir = crate::tests::temp_dir("folder");
        for name in ["b.webp", "A.JPG", "notes.txt", "no-extension"] {
            fs::write(dir.join(name), b"x").unwrap();
        }
        fs::create_dir(dir.join("sub.png")).unwrap();
        fs::write(dir.join("sub.png").join("inside.png"), b"x").unwrap();

        let names: Vec<_> = list_images(&dir)
            .unwrap()
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["A.JPG", "b.webp"]);

        assert_eq!(read_file(&dir.join("b.webp"), 1).unwrap(), b"x");
        assert!(read_file(&dir.join("b.webp"), 0).is_err());
        assert!(list_images(&dir.join("missing")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
