//! Where Spotify's encrypted audio files are kept, and how much room they get.
//! The player's librespot cache writes and prunes them.

use std::path::{Path, PathBuf};
use std::{fs, io};

const DEFAULT_MAX_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct AudioCache {
    dir: PathBuf,
    max_bytes: u64,
}

impl AudioCache {
    /// Default cache directory: `cache/stream` in the app's data folder
    /// (or `$FLYWAVE_CACHE/stream` when set).
    pub fn default_dir() -> Self {
        let base = if let Ok(p) = std::env::var("FLYWAVE_CACHE") {
            PathBuf::from(p)
        } else {
            crate::user_data::data_dir().join("cache")
        };
        Self::new(base.join("stream"), DEFAULT_MAX_BYTES)
    }

    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// Bytes used by cached audio.
    pub fn size(&self) -> io::Result<u64> {
        let mut bytes = 0;
        self.each_file(|file| {
            bytes += file.metadata()?.len();
            Ok(())
        })?;
        Ok(bytes)
    }

    pub fn clear(&self) -> io::Result<()> {
        self.each_file(|file| fs::remove_file(file.path()))
    }

    /// librespot names files by id, in folders of its first two characters.
    fn each_file(&self, mut visit: impl FnMut(&fs::DirEntry) -> io::Result<()>) -> io::Result<()> {
        if !self.dir.is_dir() {
            return Ok(());
        }
        for folder in fs::read_dir(&self.dir)? {
            let folder = folder?;
            if !folder.file_type()?.is_dir() {
                continue;
            }
            for file in fs::read_dir(folder.path())? {
                let file = file?;
                if file.file_type()?.is_file() {
                    visit(&file)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_and_clears() {
        let dir = std::env::temp_dir().join(format!("fly-cache-test-{}", std::process::id()));
        let cache = AudioCache::new(&dir, 1024);
        assert_eq!(cache.size().unwrap(), 0);
        fs::create_dir_all(dir.join("ab")).unwrap();
        fs::write(dir.join("ab").join("cdef"), [7; 512]).unwrap();
        assert_eq!(cache.size().unwrap(), 512);
        cache.clear().unwrap();
        assert_eq!(cache.size().unwrap(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }
}
