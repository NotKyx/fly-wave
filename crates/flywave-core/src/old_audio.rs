//! Versions up to 0.2.6 could also play songs on their own. They kept Spotify's
//! encrypted files for it, which can take 2 GB, and a list of the audio files
//! on this computer. Nothing reads either any more, so they go. The listener's
//! own files are never touched.

use std::path::{Path, PathBuf};
use std::{fs, io};

fn dir() -> PathBuf {
    std::env::var("FLYWAVE_CACHE")
        .map_or_else(|_| crate::user_data::data_dir().join("cache"), PathBuf::from)
        .join("stream")
}

pub fn clear() -> io::Result<()> {
    let _ = fs::remove_file(crate::user_data::data_dir().join("local_files.json"));
    clear_in(&dir())
}

/// Only what those versions made: files named by their id, in folders of its
/// first two characters. Anything else stays, and so does its folder.
fn clear_in(dir: &Path) -> io::Result<()> {
    let hex = |name: &str, len: usize| {
        name.len() == len && name.bytes().all(|b| b.is_ascii_hexdigit())
    };
    if !dir.is_dir() {
        return Ok(());
    }
    for folder in fs::read_dir(dir)? {
        let folder = folder?;
        if !folder.file_type()?.is_dir() || !hex(&folder.file_name().to_string_lossy(), 2) {
            continue;
        }
        for file in fs::read_dir(folder.path())? {
            let file = file?;
            if file.file_type()?.is_file() && hex(&file.file_name().to_string_lossy(), 38) {
                fs::remove_file(file.path())?;
            }
        }
        // Fails, as it should, when something is left inside.
        let _ = fs::remove_dir(folder.path());
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_the_old_songs_and_nothing_else() {
        let base = std::env::temp_dir().join(format!("fly-old-audio-{}", std::process::id()));
        let dir = base.join("stream");
        assert!(clear_in(&dir).is_ok(), "nothing to remove");
        for folder in ["ab", "0f", "mine"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let song = "c".repeat(38);
        for (folder, file) in [("ab", &*song), ("0f", &*song), ("0f", "note.txt"), ("mine", &*song)] {
            fs::write(dir.join(folder).join(file), [7; 64]).unwrap();
        }
        fs::write(base.join("other"), [7; 64]).unwrap();
        clear_in(&dir).unwrap();
        assert!(!dir.join("ab").exists() && !dir.join("0f").join(&song).exists());
        assert!(dir.join("0f").join("note.txt").exists() && dir.join("mine").join(&song).exists());
        fs::remove_dir_all(dir.join("0f")).unwrap();
        fs::remove_dir_all(dir.join("mine")).unwrap();
        clear_in(&dir).unwrap();
        assert!(!dir.exists() && base.join("other").exists());
        fs::remove_dir_all(&base).unwrap();
    }
}
