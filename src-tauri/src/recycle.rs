//! Moves a file to the Windows Recycle Bin. The only place the app removes a user's file (ADR-014).

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, Prefix};
use std::ptr::null;

#[cfg(not(all(windows, target_pointer_width = "64")))]
compile_error!("recycle.rs assumes the 64-bit Windows SHFILEOPSTRUCTW layout");

/// `SHFILEOPSTRUCTW` from the Windows SDK (64-bit layout).
#[repr(C)]
struct FileOperation {
    window: *const c_void,
    function: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    aborted: i32,
    name_mappings: *const c_void,
    progress_title: *const u16,
}

const _: () = assert!(std::mem::size_of::<FileOperation>() == 56);

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHFileOperationW(operation: *mut FileOperation) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumePathNameW(
        file_name: *const u16,
        volume_path_name: *mut u16,
        buffer_length: u32,
    ) -> i32;
}

const DRIVE_FIXED: u32 = 3;
const FO_DELETE: u32 = 3;
const FOF_SILENT: u16 = 0x0004;
const FOF_NOCONFIRMATION: u16 = 0x0010;
/// Use the Recycle Bin.
const FOF_ALLOWUNDO: u16 = 0x0040;
const FOF_NOERRORUI: u16 = 0x0400;

/// Network folders and USB sticks have no Recycle Bin: there, Windows erases the file for good,
/// without asking and without an error (tested), so the app has to check first.
fn has_recycle_bin(path: &Path) -> bool {
    // Resolves mapped drives and links to where the file really is.
    let Ok(real) = path.canonicalize() else {
        return false;
    };
    let Some(Component::Prefix(prefix)) = real.components().next() else {
        return false;
    };
    let (Prefix::VerbatimDisk(_) | Prefix::Disk(_)) = prefix.kind() else {
        return false;
    };
    // Resolve the actual volume mount point (handles removable drives mounted inside a fixed drive).
    let wide: Vec<u16> = real.as_os_str().encode_wide().chain([0]).collect();
    let mut volume = vec![0u16; wide.len().max(260)];
    // SAFETY: `wide` is zero-terminated and `volume` has length `volume.len()` `u16` elements.
    let ok = unsafe { GetVolumePathNameW(wide.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) };
    if ok == 0 {
        return false;
    }
    let verbatim_prefix = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    let root = volume.strip_prefix(&verbatim_prefix).unwrap_or(&volume);
    // SAFETY: `root` is a zero-terminated slice inside `volume` and outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

pub fn recycle(path: &Path) -> Result<(), String> {
    // Windows only uses the Recycle Bin for full paths; anything else would be erased.
    if !path.is_absolute() {
        return Err("not a full path".into());
    }
    if !has_recycle_bin(path) {
        return Err("its drive has no Recycle Bin".into());
    }
    // The list of files ends with an extra zero.
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut operation = FileOperation {
        window: null(),
        function: FO_DELETE,
        from: from.as_ptr(),
        to: null(),
        flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
        aborted: 0,
        name_mappings: null(),
        progress_title: null(),
    };
    // SAFETY: the struct matches the SDK's layout, and `from` is double-zero-terminated and
    // outlives the call.
    let code = unsafe { SHFileOperationW(&mut operation) };
    if code != 0 || operation.aborted != 0 || path.exists() {
        return Err("Windows could not move it to the Recycle Bin".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_a_relative_path_and_reports_a_missing_file() {
        assert!(recycle(Path::new("photo.webp")).is_err());
        assert!(recycle(&std::env::temp_dir().join("hireshoarder-no-such-file.webp")).is_err());
        assert!(!has_recycle_bin(
            &std::env::temp_dir().join("hireshoarder-no-such-file.webp")
        ));
        assert!(has_recycle_bin(&std::env::temp_dir()));
    }

    /// Leaves one tiny file in the Recycle Bin. Run by hand: `cargo test -- --ignored`.
    #[test]
    #[ignore = "puts a file in the Recycle Bin"]
    fn moves_a_file_out_of_its_folder() {
        let dir = crate::tests::temp_dir("recycle");
        let file = dir.join("Ünï code & spaces.webp");
        std::fs::write(&file, b"x").unwrap();
        recycle(&file).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
