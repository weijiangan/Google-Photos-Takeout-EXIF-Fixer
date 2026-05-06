use std::path::PathBuf;

use walkdir::WalkDir;

/// Kind of file discovered during directory walking
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileKind {
    /// JSON sidecar file (e.g. photo-1234567890123456789.json)
    Json,
    /// Media file (image or video)
    Media,
    /// Other file (not JSON or media)
    Other,
}

impl FileKind {
    fn from_extension(ext: &str) -> Option<FileKind> {
        match ext.to_lowercase().as_str() {
            "json" => Some(FileKind::Json),
            "jpg" | "jpeg" | "png" | "webp" | "heic" | "heif" | "mp4" | "mov" | "gif" | "tiff"
            | "bmp" => Some(FileKind::Media),
            _ => None,
        }
    }
}

/// Represents a file discovered during directory walking
#[derive(Debug, Clone)]
pub struct FileInfo {
    /// Full path to the file
    pub path: PathBuf,
    /// Classification of the file
    pub kind: FileKind,
}

/// Banned file patterns — files matching these are skipped
const BANNED_PATTERNS: &[&str] = &[".crdownload", ".part", ".tmp"];

/// Directories to skip entirely
const SKIPPED_DIRS: &[&str] = &["Failed Videos"];

/// Album metadata file to skip
const ALBUM_METADATA: &str = "metadata.json";

/// Collection of files discovered during directory walking
#[derive(Debug, Default)]
pub struct FileCollection {
    /// JSON sidecar files
    pub json_files: Vec<FileInfo>,
    /// Media files
    pub media_files: Vec<FileInfo>,
    /// Other files (skipped, but tracked for logging)
    pub other_files: Vec<FileInfo>,
}

impl FileCollection {
    /// Total number of files collected
    pub fn total(&self) -> usize {
        self.json_files.len() + self.media_files.len() + self.other_files.len()
    }

    /// Number of files that will be processed (JSON + media)
    pub fn processable(&self) -> usize {
        self.json_files.len() + self.media_files.len()
    }
}

/// Takeout directory management
pub struct Takeout {
    pub root: PathBuf,
}

impl Takeout {
    /// Create a new Takeout instance pointing to the given directory
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Recursively walk the takeout directory and collect files.
    ///
    /// - Collects all `.json` files (sidecars)
    /// - Collects all media files (known extensions)
    /// - Skips `metadata.json` files in album directories
    /// - Skips `Failed Videos/` directory
    /// - Skips files matching banned patterns (`.crdownload`, `.part`, `.tmp`)
    ///
    /// Returns a `FileCollection` with files grouped by kind.
    pub fn walk(&self) -> FileCollection {
        let mut collection = FileCollection::default();
        let mut walker = WalkDir::new(&self.root)
            .follow_links(false)
            .max_depth(20)
            .into_iter();

        while let Some(entry) = walker.next() {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    tracing::error!("Failed to access directory entry: {}", e);
                    continue;
                }
            };

            let path = entry.path();

            // Skip directories (we only process files)
            if entry.file_type().is_dir() {
                // Check if this directory should be skipped
                if let Some(name) = path.file_name() {
                    let name_str = name.to_string_lossy();
                    if SKIPPED_DIRS.iter().any(|d| *d == name_str.as_ref()) {
                        tracing::warn!("Skipped directory: {} (banned directory)", path.display());
                        let _ = walker.skip_current_dir();
                        continue;
                    }
                }
                continue;
            }

            // Only process files
            if !entry.file_type().is_file() {
                continue;
            }

            // Check file extension to determine kind
            let kind = match path.extension() {
                Some(ext) => FileKind::from_extension(ext.to_string_lossy().as_ref()),
                None => None,
            };

            // Determine if file is banned
            let is_banned = BANNED_PATTERNS
                .iter()
                .any(|pattern| path.to_string_lossy().contains(pattern));

            if is_banned {
                tracing::warn!("Skipped file: {} (banned pattern)", path.display());
                continue;
            }

            match kind {
                Some(FileKind::Json) => {
                    // Skip metadata.json in album directories
                    if path.file_name() == Some(std::ffi::OsStr::new(ALBUM_METADATA)) {
                        tracing::warn!("Skipped file: {} (album metadata)", path.display());
                        continue;
                    }
                    collection.json_files.push(FileInfo {
                        path: path.to_path_buf(),
                        kind: FileKind::Json,
                    });
                    tracing::debug!("Found file: {} (type: json)", path.display());
                }
                Some(FileKind::Media) => {
                    collection.media_files.push(FileInfo {
                        path: path.to_path_buf(),
                        kind: FileKind::Media,
                    });
                    tracing::debug!("Found file: {} (type: media)", path.display());
                }
                Some(FileKind::Other) | None => {
                    // Unknown file type — track as other
                    collection.other_files.push(FileInfo {
                        path: path.to_path_buf(),
                        kind: FileKind::Other,
                    });
                }
            }
        }

        collection
    }

    /// Group collected files by their parent directory.
    ///
    /// Returns a `HashMap` mapping directory paths to lists of files in that directory.
    /// This is useful for processing files directory-by-directory.
    pub fn group_by_directory(
        files: &[FileInfo],
    ) -> std::collections::HashMap<PathBuf, Vec<FileInfo>> {
        let mut groups = std::collections::HashMap::new();
        for file in files {
            if let Some(dir) = file.path.parent() {
                groups
                    .entry(dir.to_path_buf())
                    .or_insert_with(Vec::new)
                    .push(file.clone());
            }
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

    fn setup_test_dir(test_name: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let test_dir =
            PathBuf::from(std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string())).join(format!("gphotos_test_{}_{}", test_name, id));
        // Clean up from previous runs
        let _ = fs::remove_dir_all(&test_dir);

        // Create directory structure
        fs::create_dir_all(test_dir.join("Album1")).unwrap();
        fs::create_dir_all(test_dir.join("Album2")).unwrap();
        fs::create_dir_all(test_dir.join("Album2").join("Failed Videos")).unwrap();
        fs::create_dir_all(test_dir.join("Photos")).unwrap();

        // Create JSON sidecar files
        fs::write(
            test_dir
                .join("Album1")
                .join("photo-1234567890123456789.json"),
            r#"{}"#,
        )
        .unwrap();
        fs::write(
            test_dir
                .join("Album2")
                .join("photo-9876543210987654321.json"),
            r#"{}"#,
        )
        .unwrap();

        // Create media files
        fs::write(test_dir.join("Album1").join("photo1.jpg"), b"fake jpg").unwrap();
        fs::write(test_dir.join("Album2").join("photo2.png"), b"fake png").unwrap();
        fs::write(test_dir.join("Photos").join("photo3.heic"), b"fake heic").unwrap();
        fs::write(test_dir.join("Photos").join("video4.mp4"), b"fake mp4").unwrap();

        // Create files that should be skipped
        fs::write(test_dir.join("Album2").join("metadata.json"), r#"{}"#).unwrap();
        fs::write(
            test_dir
                .join("Album2")
                .join("Failed Videos")
                .join("bad.mp4"),
            b"bad",
        )
        .unwrap();
        fs::write(
            test_dir.join("Album1").join("download.crdownload"),
            b"partial",
        )
        .unwrap();
        fs::write(test_dir.join("Album1").join("file.part"), b"partial").unwrap();
        fs::write(test_dir.join("Album1").join("temp.tmp"), b"tmp").unwrap();

        // Create a non-media, non-json file
        fs::write(test_dir.join("Album1").join("readme.txt"), b"text").unwrap();

        test_dir
    }

    #[test]
    fn test_walk_collects_json_and_media_files() {
        let test_dir = setup_test_dir("collects_json_media");
        let takeout = Takeout::new(test_dir.clone());
        let collection = takeout.walk();

        // Should have 2 JSON files (metadata.json skipped)
        assert_eq!(
            collection.json_files.len(),
            2,
            "Expected 2 JSON files, got {}: {:?}",
            collection.json_files.len(),
            collection.json_files
        );

        // Should have 4 media files (Failed Videos skipped)
        assert_eq!(
            collection.media_files.len(),
            4,
            "Expected 4 media files, got {}: {:?}",
            collection.media_files.len(),
            collection.media_files
        );

        // Should have 1 other file (readme.txt)
        assert_eq!(
            collection.other_files.len(),
            1,
            "Expected 1 other file, got {}: {:?}",
            collection.other_files.len(),
            collection.other_files
        );

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_walk_skips_banned_patterns() {
        let test_dir = setup_test_dir("skips_banned");
        let takeout = Takeout::new(test_dir.clone());
        let collection = takeout.walk();

        // No banned files should be collected
        for file in &collection.json_files {
            assert!(
                !file.path.to_string_lossy().contains(".crdownload")
                    && !file.path.to_string_lossy().contains(".part")
                    && !file.path.to_string_lossy().contains(".tmp"),
                "Banned file found in collection: {:?}",
                file.path
            );
        }

        for file in &collection.media_files {
            assert!(
                !file.path.to_string_lossy().contains(".crdownload")
                    && !file.path.to_string_lossy().contains(".part")
                    && !file.path.to_string_lossy().contains(".tmp"),
                "Banned file found in collection: {:?}",
                file.path
            );
        }

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_walk_skips_album_metadata() {
        let test_dir = setup_test_dir("skips_album_meta");
        let takeout = Takeout::new(test_dir.clone());
        let collection = takeout.walk();

        // metadata.json should not be collected
        for file in &collection.json_files {
            assert_ne!(
                file.path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned()),
                Some("metadata.json".to_string()),
                "Album metadata.json should not be collected: {:?}",
                file.path
            );
        }

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_walk_skips_failed_videos_dir() {
        let test_dir = setup_test_dir("skips_failed_videos");
        let takeout = Takeout::new(test_dir.clone());
        let collection = takeout.walk();

        // No files from Failed Videos should be collected
        for file in &collection.media_files {
            assert!(
                !file.path.to_string_lossy().contains("Failed Videos"),
                "File from Failed Videos should not be collected: {:?}",
                file.path
            );
        }

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_file_kind_from_extension() {
        assert_eq!(FileKind::from_extension("json"), Some(FileKind::Json));
        assert_eq!(FileKind::from_extension("JPG"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("JPEG"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("png"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("webp"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("heic"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("heif"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("mp4"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("mov"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("gif"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("tiff"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("bmp"), Some(FileKind::Media));
        assert_eq!(FileKind::from_extension("txt"), None);
        assert_eq!(FileKind::from_extension("xyz"), None);
    }

    #[test]
    fn test_file_collection_counts() {
        let test_dir = setup_test_dir("file_counts");
        let takeout = Takeout::new(test_dir.clone());
        let collection = takeout.walk();

        assert_eq!(collection.total(), 7); // 2 json + 4 media + 1 other
        assert_eq!(collection.processable(), 6); // 2 json + 4 media

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_group_by_directory() {
        let test_dir = setup_test_dir("group_by_dir");
        let takeout = Takeout::new(test_dir.clone());
        let collection = takeout.walk();

        let all_files: Vec<_> = collection
            .json_files
            .iter()
            .chain(collection.media_files.iter())
            .cloned()
            .collect();
        let grouped = Takeout::group_by_directory(&all_files);

        // Files should be grouped into 3 directories
        assert_eq!(grouped.len(), 3, "Expected 3 directories");

        // Album1 should have 2 files (1 json + 1 media)
        let album1_key = test_dir.join("Album1");
        let album1 = grouped.get(&album1_key);
        assert!(album1.is_some(), "Album1 should be in grouped results");
        assert_eq!(album1.unwrap().len(), 2, "Album1 should have 2 files");

        // Album2 should have 2 files (1 json + 1 media)
        let album2_key = test_dir.join("Album2");
        let album2 = grouped.get(&album2_key);
        assert!(album2.is_some(), "Album2 should be in grouped results");
        assert_eq!(album2.unwrap().len(), 2, "Album2 should have 2 files");

        // Photos should have 2 files (2 media)
        let photos_key = test_dir.join("Photos");
        let photos = grouped.get(&photos_key);
        assert!(photos.is_some(), "Photos should be in grouped results");
        assert_eq!(photos.unwrap().len(), 2, "Photos should have 2 files");

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }
}
