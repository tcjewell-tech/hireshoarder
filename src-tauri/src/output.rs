//! Collision-safe writes into the output folder (ADR-003).
//! Existing files are never overwritten, moved or deleted.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const MAX_STEM_CHARS: usize = 120;
const MAX_ATTEMPTS: u32 = 10_000;
const FALLBACK_STEM: &str = "image";
const RESERVED_NAMES: [&str; 31] = [
    "CONIN$", "CONOUT$", "CLOCK$", "COM¹", "COM²", "COM³", "LPT¹", "LPT²", "LPT³", "CON", "PRN",
    "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
    "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Turns an untrusted name (it comes from a URL) into a safe file stem:
/// no path separators, no characters Windows rejects, no device names.
pub fn sanitize_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(MAX_STEM_CHARS)
        .collect();
    let stem = cleaned.trim_matches(['.', ' ']);
    let device = stem.split('.').next().unwrap_or_default();
    if stem.is_empty() {
        FALLBACK_STEM.to_string()
    } else if RESERVED_NAMES
        .iter()
        .any(|r| r.eq_ignore_ascii_case(device))
    {
        format!("{FALLBACK_STEM}_{stem}")
    } else {
        stem.to_string()
    }
}

/// Writes `bytes` to `dir/stem.ext`. If that name is taken, tries `stem_2.ext`, `stem_3.ext`, ...
/// `create_new` makes the "is it free?" check and the create one atomic step.
pub fn write_new_file(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    for n in 1..=MAX_ATTEMPTS {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}_{n}.{ext}")
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes) {
                    drop(file);
                    // Only removes the partial file this call just created.
                    let _ = fs::remove_file(&path);
                    return Err(err);
                }
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many files with this name",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hireshoard-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sanitize_removes_separators_and_reserved_characters() {
        assert_eq!(sanitize_stem("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_stem(r"a\b:c*d?"), "a_b_c_d_");
        assert_eq!(sanitize_stem("photo 1"), "photo 1");
    }

    #[test]
    fn sanitize_handles_empty_and_device_names() {
        assert_eq!(sanitize_stem(""), "image");
        assert_eq!(sanitize_stem(" .. "), "image");
        assert_eq!(sanitize_stem("con"), "image_con");
        assert_eq!(sanitize_stem("NUL.backup"), "image_NUL.backup");
        assert_eq!(sanitize_stem("console"), "console");
        assert_eq!(sanitize_stem("COM¹"), "image_COM¹");
        assert_eq!(sanitize_stem("conin$"), "image_conin$");
    }

    #[test]
    fn sanitize_caps_length() {
        assert_eq!(
            sanitize_stem(&"x".repeat(500)).chars().count(),
            MAX_STEM_CHARS
        );
    }

    #[test]
    fn write_never_overwrites() {
        let dir = temp_dir("collide");
        let first = write_new_file(&dir, "cat", "jpg", b"one").unwrap();
        let second = write_new_file(&dir, "cat", "jpg", b"two").unwrap();
        let third = write_new_file(&dir, "cat", "jpg", b"three").unwrap();

        assert_eq!(first.file_name().unwrap(), "cat.jpg");
        assert_eq!(second.file_name().unwrap(), "cat_2.jpg");
        assert_eq!(third.file_name().unwrap(), "cat_3.jpg");
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_fails_when_folder_is_missing() {
        let dir = temp_dir("missing").join("nope");
        assert!(write_new_file(&dir, "cat", "jpg", b"one").is_err());
    }
}
