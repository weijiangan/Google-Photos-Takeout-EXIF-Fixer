pub mod catalog;
pub mod duplicate;
pub mod livephoto;

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::metadata::compare::{self, ComparisonStatus};
use crate::metadata::exiftool::{
    self, read_existing_metadata_batch, write_metadata_batch,
};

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

/// Summary statistics for a takeout processing run.
#[derive(Debug, Clone, Default)]
pub struct ProcessingStats {
    pub total_json: usize,
    pub total_media: usize,
    pub matched: usize,
    pub duplicates: usize,
    pub unmatched_jsons: usize,
    pub unmatched_media: usize,
}

/// Record of a failed or warned metadata write.
#[derive(Debug, Clone)]
pub struct WriteError {
    pub file: String,
    pub error: String,
}

/// The result of processing a takeout directory end-to-end.
#[derive(Debug, Default)]
pub struct ProcessingResult {
    pub matched: Vec<catalog::MatchedAsset>,
    pub duplicates: Vec<catalog::DuplicateInfo>,
    pub unmatched_jsons: Vec<String>,
    pub unmatched_media: Vec<String>,
    pub stats: ProcessingStats,
    /// Count of files where metadata was written successfully.
    pub writes_succeeded: usize,
    /// Count of files where warnings were reported.
    pub writes_warned: usize,
    /// Details of writes that produced warnings or errors.
    pub writes_failed: Vec<WriteError>,
}

impl Takeout {
    /// Run the complete takeout processing pipeline.
    ///
    /// 1. `pass_one()` – walk directories, collect JSONs and media
    /// 2. `solve_puzzle()` – removes duplicates, applies matchers, pairs live photos
    /// 3. When `dry_run` is `false`, write metadata to every matched file via exiftool.
    /// 4. Return a `ProcessingResult` with all data and summary statistics.
    pub fn process(
        &self,
        input_dir: &Path,
        dry_run: bool,
        compare: bool,
        write_diff_only: bool,
    ) -> crate::errors::Result<ProcessingResult> {
        // If comparing or diff-only writing, exiftool must be installed.
        if compare || write_diff_only {
            exiftool::check_exiftool_installed()?;
        }

        let mut catalog = catalog::DirectoryCatalog::pass_one(input_dir, dry_run)?;

        // Populate stats before solve_puzzle consumes the maps.
        let mut stats = ProcessingStats {
            total_json: catalog.jsons.len(),
            total_media: catalog.unmatched_files.len(),
            ..Default::default()
        };

        catalog.solve_puzzle();

        stats.matched = catalog.matched_files.len();
        stats.duplicates = catalog.duplicates.len();
        stats.unmatched_jsons = catalog.unmatched_jsons.len();
        stats.unmatched_media = catalog.unmatched_media.len();

        // In compare mode we skip the write/dry-run loop entirely —
        // comparison happens in main.rs after process() returns.
        if compare {
            return Ok(ProcessingResult {
                matched: catalog.matched_files,
                duplicates: catalog.duplicates,
                unmatched_jsons: catalog.unmatched_jsons,
                unmatched_media: catalog.unmatched_media,
                stats,
                writes_succeeded: 0,
                writes_warned: 0,
                writes_failed: Vec::new(),
            });
        }

        // ---- collect files (skip already-written live-photo partners) ----
        let mut written_partners: std::collections::HashSet<std::path::PathBuf> =
            std::collections::HashSet::new();
        let mut write_queue: Vec<&catalog::MatchedAsset> = Vec::new();
        for asset in catalog.matched_files.iter() {
            if written_partners.contains(&asset.file.path) {
                continue;
            }
            if asset.livephoto_partner.is_some() {
                written_partners.insert(asset.livephoto_partner.as_ref().unwrap().path.clone());
            }
            write_queue.push(asset);
        }

        if dry_run {
            let mut write_idx = 0usize;
            for asset in &write_queue {
                let args =
                    exiftool::build_exiftool_args(&asset.metadata, &asset.file.path);
                write_idx += 1;
                tracing::info!(
                    "[DRY RUN] Would write metadata to {}  ({}/{})",
                    asset.file.path.display(),
                    write_idx,
                    write_queue.len(),
                );
                if let Some(ref partner) = asset.livephoto_partner {
                    tracing::info!(
                        "[DRY RUN]   + live-photo partner {}",
                        partner.path.display(),
                    );
                }
                tracing::debug!("[DRY RUN] exiftool args: {:?}", args);
            }

            return Ok(ProcessingResult {
                matched: catalog.matched_files,
                duplicates: catalog.duplicates,
                unmatched_jsons: catalog.unmatched_jsons,
                unmatched_media: catalog.unmatched_media,
                stats,
                writes_succeeded: 0,
                writes_warned: 0,
                writes_failed: Vec::new(),
            });
        }

        // ---- batch-read existing EXIF ----
        let mut all_paths: Vec<&Path> = Vec::new();
        for asset in &write_queue {
            all_paths.push(&asset.file.path);
            if let Some(ref partner) = asset.livephoto_partner {
                all_paths.push(&partner.path);
            }
        }
        let exif_map = read_existing_metadata_batch(&all_paths)?;

        // ---- build batch operations ----
        let mut writes_succeeded = 0usize;
        let writes_warned = 0usize;
        let mut writes_failed: Vec<WriteError> = Vec::new();
        let mut batch_ops: Vec<(std::path::PathBuf, Vec<String>)> = Vec::new();
        let mut skipped = 0usize;

        for asset in &write_queue {
            let existing = match exif_map.get(&asset.file.path) {
                Some(e) => e.clone(),
                None => {
                    tracing::warn!(
                        "No EXIF data returned for {} — skipping",
                        asset.file.path.display(),
                    );
                    continue;
                }
            };

            let cmp = compare::build_comparison(
                &asset.file.path,
                &existing,
                &asset.metadata,
                &asset.matcher_used,
            );

            let has_diff = cmp
                .fields
                .iter()
                .any(|f| f.status == ComparisonStatus::WouldAdd || f.status == ComparisonStatus::WouldChange);

            if write_diff_only && !has_diff {
                skipped += 1;
            } else {
                batch_ops.push((
                    asset.file.path.clone(),
                    compare::build_exiftool_args_from_comparison(&cmp),
                ));
            }

            // Live-photo partner
            if let Some(ref partner) = asset.livephoto_partner {
                let partner_existing = match exif_map.get(&partner.path) {
                    Some(e) => e.clone(),
                    None => continue,
                };
                let partner_cmp = compare::build_comparison(
                    &partner.path,
                    &partner_existing,
                    &asset.metadata,
                    "livephoto",
                );
                let partner_has_diff = partner_cmp
                    .fields
                    .iter()
                    .any(|f| f.status == ComparisonStatus::WouldAdd || f.status == ComparisonStatus::WouldChange);

                if write_diff_only && !partner_has_diff {
                    // partner is identical — skip
                } else {
                    batch_ops.push((
                        partner.path.clone(),
                        compare::build_exiftool_args_from_comparison(&partner_cmp),
                    ));
                }
            }
        }

        // ---- batch write ----
        if !batch_ops.is_empty() {
            if skipped > 0 {
                tracing::info!(
                    "Writing metadata to {} files ({} unmodified skipped)",
                    batch_ops.len(),
                    skipped,
                );
            } else {
                tracing::info!("Writing metadata to {} files", batch_ops.len());
            }

            let (succ, fail) = write_metadata_batch(&batch_ops)?;
            writes_succeeded = succ;
            writes_failed = fail
                .into_iter()
                .map(|(file, error)| WriteError { file, error })
                .collect();
        } else if write_diff_only {
            tracing::info!(
                "All {} files are unmodified — nothing to write.",
                write_queue.len(),
            );
        }

        Ok(ProcessingResult {
            matched: catalog.matched_files,
            duplicates: catalog.duplicates,
            unmatched_jsons: catalog.unmatched_jsons,
            unmatched_media: catalog.unmatched_media,
            stats,
            writes_succeeded,
            writes_warned,
            writes_failed,
        })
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

    // === end-to-end pipeline test ===

    #[test]
    fn test_process_end_to_end() {
        use std::sync::atomic::{AtomicU32, Ordering};

        static PROC_COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = PROC_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir = PathBuf::from(tmp).join(format!("gphotos_process_{}", id));
        let _ = fs::remove_dir_all(&test_dir);

        // Create a directory with matching JSON-media pairs.
        fs::create_dir_all(test_dir.join("Album1")).unwrap();

        let json = r#"{"title":"test"}"#;

        // Fast-track pair
        fs::write(
            test_dir.join("Album1").join("PXL_20211013_220651983.jpg.json"),
            json,
        )
        .unwrap();
        fs::write(
            test_dir.join("Album1").join("PXL_20211013_220651983.jpg"),
            b"fake jpg",
        )
        .unwrap();

        // Normal pair (same index)
        fs::write(
            test_dir.join("Album1").join("DSC_0101.JPG(1).json"),
            json,
        )
        .unwrap();
        fs::write(
            test_dir.join("Album1").join("DSC_0101(1).JPG"),
            b"fake jpg",
        )
        .unwrap();

        // Orphan JSON (no matching media)
        fs::write(
            test_dir.join("Album1").join("orphan.json"),
            json,
        )
        .unwrap();

        // Lonely media (no matching JSON)
        fs::write(
            test_dir.join("Album1").join("lonely.png"),
            b"fake png",
        )
        .unwrap();

        let takeout = Takeout::new(test_dir.clone());
        let result = takeout.process(&test_dir, true, false, false) // dry_run — exiftool may not be installed
            .expect("process should succeed");

        // Stats
        assert_eq!(result.stats.total_json, 3);
        assert_eq!(result.stats.total_media, 3);
        assert_eq!(result.stats.matched, 2);
        assert_eq!(result.stats.unmatched_jsons, 1);
        assert_eq!(result.stats.unmatched_media, 1);

        // Matched
        let matchers: Vec<&str> = result
            .matched
            .iter()
            .map(|m| m.matcher_used.as_str())
            .collect();
        assert!(matchers.contains(&"matchFastTrack"));
        assert!(matchers.contains(&"matchNormal"));

        // Unmatched
        assert!(result.unmatched_jsons[0].contains("orphan"));
        assert!(result.unmatched_media[0].contains("lonely"));

        // Cleanup
        let _ = fs::remove_dir_all(&test_dir);
    }

    // === end-to-end Live Photo test ===

    #[test]
    fn test_process_live_photo_heic_mp4() {
        // Simulates the exact edge case: HEIC + MP4 with the same basename
        // in the same directory, plus a JSON sidecar for the HEIC.
        // - Must NOT be flagged as duplicates
        // - HEIC must match its JSON
        // - MP4 must be paired as livephoto_partner
        let id = std::sync::atomic::AtomicU32::new(0)
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_livephoto_e2e_{id}"));
        let _ = std::fs::remove_dir_all(&test_dir);
        std::fs::create_dir_all(&test_dir).unwrap();

        let json = r#"{"title":"test","photoTakenTime":{"timestamp":"1710000000"}}"#;

        // Live Photo: HEIC + MP4 with same basename + JSON sidecar for the HEIC.
        std::fs::write(test_dir.join("IMG_9525.HEIC.json"), json).unwrap();
        std::fs::write(test_dir.join("IMG_9525.HEIC"), b"fake heic").unwrap();
        std::fs::write(test_dir.join("IMG_9525.MP4"), b"fake mp4 video").unwrap();

        let takeout = Takeout::new(test_dir.clone());
        let result = takeout
            .process(&test_dir, true, false, false)
            .expect("process should succeed");

        // No duplicates — HEIC and MP4 are different files (Live Photo pair).
        assert_eq!(
            result.stats.duplicates, 0,
            "Live Photo pairs must not be flagged as duplicates"
        );

        // The HEIC should be matched (fast-track via its JSON sidecar).
        // The MP4 should be paired as a livephoto_partner, giving 2 matched assets.
        assert_eq!(result.stats.matched, 2, "Expected 2 matched (HEIC + MP4 partner)");

        assert_eq!(result.stats.total_json, 1);
        // Both HEIC and MP4 should be counted as media files.
        assert_eq!(result.stats.total_media, 2);

        // Find the HEIC asset and verify its livephoto_partner is the MP4.
        let heic_asset = result
            .matched
            .iter()
            .find(|m| m.file.extension.to_lowercase() == "heic")
            .expect("HEIC asset should be matched");
        assert_eq!(heic_asset.matcher_used, "matchFastTrack");
        assert!(
            heic_asset.livephoto_partner.is_some(),
            "HEIC must have a livephoto_partner"
        );
        let partner = heic_asset.livephoto_partner.as_ref().unwrap();
        assert_eq!(
            partner.extension.to_lowercase(),
            "mp4",
            "Live Photo partner must be MP4"
        );
        assert_eq!(partner.base_name, "IMG_9525");

        // Find the MP4 matched asset (added by livephoto pairing).
        let mp4_asset = result
            .matched
            .iter()
            .find(|m| m.file.extension.to_lowercase() == "mp4")
            .expect("MP4 should be added as matched asset");
        assert_eq!(mp4_asset.matcher_used, "livephoto");
        // MP4 inherits HEIC's metadata.
        assert!(mp4_asset.metadata.photo_taken_time.is_some());

        let _ = std::fs::remove_dir_all(&test_dir);
    }

    // === idempotency test ===

    #[test]
    fn test_pipeline_is_deterministic() {
        // Run the matching pipeline twice on the same input and verify
        // identical results — the pipeline must be idempotent.
        let id = std::sync::atomic::AtomicU32::new(0)
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_idem_{id}"));
        let _ = std::fs::remove_dir_all(&test_dir);
        std::fs::create_dir_all(&test_dir).unwrap();

        let json = r#"{"title":"test"}"#;
        std::fs::write(test_dir.join("PXL_20211013_220651983.jpg.json"), json).unwrap();
        std::fs::write(test_dir.join("PXL_20211013_220651983.jpg"), b"jpg").unwrap();
        std::fs::write(test_dir.join("DSC_0101.JPG(1).json"), json).unwrap();
        std::fs::write(test_dir.join("DSC_0101(1).JPG"), b"jpg").unwrap();

        let first = Takeout::new(test_dir.clone())
            .process(&test_dir, true, false, false)
            .expect("first run");
        let second = Takeout::new(test_dir.clone())
            .process(&test_dir, true, false, false)
            .expect("second run");

        // Matched count must be identical.
        assert_eq!(first.stats.matched, second.stats.matched);
        assert_eq!(first.stats.duplicates, second.stats.duplicates);
        assert_eq!(first.stats.unmatched_jsons, second.stats.unmatched_jsons);
        assert_eq!(first.stats.unmatched_media, second.stats.unmatched_media);

        // Matchers used must be the same.
        for (a, b) in first.matched.iter().zip(second.matched.iter()) {
            assert_eq!(a.matcher_used, b.matcher_used);
            assert_eq!(a.file.path, b.file.path);
        }

        let _ = std::fs::remove_dir_all(&test_dir);
    }
}
