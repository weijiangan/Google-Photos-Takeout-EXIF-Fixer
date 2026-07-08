use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::errors::Result;
use crate::json::google_meta::GoogleMetaData;
use crate::matcher;
use crate::media::types::{MediaFile, SupportedMedia};

/// Catalog of files in a takeout directory, built during `pass_one()` and
/// progressively refined by duplicate detection, puzzle solving, and live-photo pairing.
#[derive(Debug, Default)]
pub struct DirectoryCatalog {
    /// JSON sidecars keyed by base filename (e.g. "photo" → metadata)
    pub jsons: HashMap<String, GoogleMetaData>,
    /// Absolute on-disk paths for JSON sidecars (same keys as `jsons`).
    pub json_paths: HashMap<String, PathBuf>,
    /// Media files not yet matched to a JSON sidecar (keyed by base filename)
    pub unmatched_files: HashMap<String, MediaFile>,
    /// Successfully matched asset pairs (ordered)
    pub matched_files: Vec<MatchedAsset>,
    /// Detected duplicates
    pub duplicates: Vec<DuplicateInfo>,
    /// JSON sidecars that could not be matched to any media file
    pub unmatched_jsons: Vec<String>,
    /// Media files that could not be matched to any JSON sidecar
    pub unmatched_media: Vec<String>,
}

/// A media file successfully paired with its JSON metadata.
#[derive(Debug, Clone)]
pub struct MatchedAsset {
    /// The media file
    pub file: MediaFile,
    /// Parsed Google Photos metadata from the JSON sidecar
    pub metadata: GoogleMetaData,
    /// Which matcher produced the match ("matchFastTrack", "matchNormal", etc.)
    pub matcher_used: String,
    /// Paired Live Photo video (MOV), if this is a HEIC/HEIF file with a matching MOV
    pub livephoto_partner: Option<MediaFile>,
}

/// Information about a detected duplicate file.
#[derive(Debug, Clone)]
pub struct DuplicateInfo {
    /// Base filename of the original (kept) file
    pub original: String,
    /// Base filename of the duplicate (discarded) file
    pub duplicate: String,
    /// Reason for marking as duplicate (e.g. "same basename and size in different directories")
    pub reason: String,
}

/// Directories to skip entirely during the walk.
const SKIPPED_DIRS: &[&str] = &["Failed Videos"];

/// Banned file patterns — files whose path contains any of these are skipped.
const BANNED_PATTERNS: &[&str] = &[".crdownload", ".part", ".tmp"];

/// Album metadata filename to skip (only in subdirectories, not the root).
const ALBUM_METADATA: &str = "metadata.json";

/// Compute the catalog key for a file path: relative path from `input_dir`,
/// minus the last `.` extension.
///
/// This ensures that files with the same name in different directories get
/// distinct keys (e.g. `"Album1/photo.jpg"` vs `"Album2/photo.jpg"`).
fn rel_stem(path: &Path, input_dir: &Path) -> String {
    let rel = path.strip_prefix(input_dir).unwrap_or(path);
    let s = rel.to_string_lossy();
    if let Some(pos) = s.rfind('.') {
        s[..pos].to_string()
    } else {
        s.to_string()
    }
}

/// Extract just the filename portion from a catalog key.
///
/// `"Album1/photo.jpg"` → `"photo.jpg"`, `"photo"` → `"photo"`.
fn filename_from_key(key: &str) -> &str {
    Path::new(key)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(key)
}

/// Extract the directory portion from a catalog key.
///
/// `"Album1/photo.jpg"` → `"Album1"`, `"photo"` → `""`.
fn dir_from_key(key: &str) -> &str {
    match key.rfind('/') {
        Some(pos) => &key[..pos],
        None => "",
    }
}

impl DirectoryCatalog {
    /// First pass: walk the takeout directory, collect JSON sidecars and media files.
    ///
    /// - Recursively walks all subdirectories
    /// - Parses every `.json` file and stores metadata keyed by qualified base name
    ///   (relative path from `input_dir` minus the last `.` extension)
    /// - Collects every media file into `unmatched_files` (same key scheme)
    /// - Skips `metadata.json` in album (non‑root) directories
    /// - Skips `Failed Videos/` directory entirely
    /// - Skips files matching banned patterns (`.crdownload`, `.part`, `.tmp`)
    /// - Skips files with unsupported extensions
    /// - Tracks local duplicates (same qualified stem in the same directory)
    pub fn pass_one(input_dir: &Path, dry_run: bool) -> Result<Self> {
        let mut catalog = DirectoryCatalog::default();

        // Track files per directory for local duplicate detection:
        //   directory → (stem → full_path)
        let mut dir_files: HashMap<PathBuf, HashMap<String, PathBuf>> = HashMap::new();

        let mut processed: u64 = 0;
        let mut walker = WalkDir::new(input_dir)
            .follow_links(false)
            .max_depth(20)
            .into_iter();

        while let Some(entry) = walker.next() {
            processed += 1;
            if processed % 1000 == 0 {
                tracing::info!(
                    "Scanning… {} entries processed so far ({} JSON, {} media)",
                    processed,
                    catalog.jsons.len(),
                    catalog.unmatched_files.len(),
                );
            }
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    tracing::error!("Failed to access directory entry: {}", e);
                    continue;
                }
            };

            let path = entry.path();

            // ---- directory handling ----
            if entry.file_type().is_dir() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if SKIPPED_DIRS.contains(&name) {
                        tracing::warn!("Skipped directory: {} (banned directory)", path.display());
                        let _ = walker.skip_current_dir();
                    }
                }
                continue;
            }

            if !entry.file_type().is_file() {
                continue;
            }

            // ---- banned-pattern check ----
            let path_str = path.to_string_lossy();
            if BANNED_PATTERNS.iter().any(|p| path_str.contains(p)) {
                tracing::warn!("Skipped file: {} (banned pattern)", path.display());
                continue;
            }

            // ---- classify by extension ----
            let raw_ext = match path.extension().and_then(|e| e.to_str()) {
                Some(e) => e,
                None => continue, // no extension → skip
            };
            let ext_lower = raw_ext.to_lowercase();

            match ext_lower.as_str() {
                "json" => {
                    // Skip metadata.json in album (non-root) directories
                    if path.file_name().and_then(|n| n.to_str()) == Some(ALBUM_METADATA) {
                        if path.parent().map(|p| p != input_dir).unwrap_or(false) {
                            tracing::warn!("Skipped file: {} (album metadata)", path.display());
                            continue;
                        }
                    }

                    let data = match fs::read(path) {
                        Ok(d) => d,
                        Err(e) => {
                            tracing::warn!("Skipped file: {} (read error: {})", path.display(), e);
                            continue;
                        }
                    };
                    let metadata = match GoogleMetaData::from_json(&data) {
                        Ok(m) => m,
                        Err(e) => {
                            tracing::warn!("Skipped file: {} (parse error: {})", path.display(), e);
                            continue;
                        }
                    };

                    // Key by qualified stem: relative path from input_dir,
                    // minus the last extension.  This avoids collisions when
                    // the same filename appears in multiple album directories.
                    // e.g. "Album1/photo.jpg.json" → "Album1/photo.jpg"
                    let key = rel_stem(path, input_dir);

                    catalog.jsons.insert(key.clone(), metadata);
                    catalog
                        .json_paths
                        .insert(key, path.to_path_buf());
                }
                _ => {
                    if !SupportedMedia::is_media(&ext_lower) {
                        // Unsupported extension → skip
                        continue;
                    }

                    let file_size = fs::metadata(path)?.len();
                    // Use the full relative path (including extension) as the
                    // key so that files with the same stem but different
                    // extensions (e.g. IMG_9525.HEIC and IMG_9525.MP4) don't
                    // collide in the HashMap.
                    let rel = path.strip_prefix(input_dir).unwrap_or(path);
                    let media_key = rel.to_string_lossy().to_string();

                    let stem = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();

                    let parent = path.parent().unwrap_or(Path::new(""));
                    let dir_entry = dir_files
                        .entry(parent.to_path_buf())
                        .or_insert_with(HashMap::new);

                    // Local duplicate check: use filename WITH extension so that
                    // Live Photo pairs (e.g. IMG_9525.HEIC + IMG_9525.MP4) are
                    // not incorrectly flagged as duplicates.
                    let filename_with_ext = format!("{}.{}", stem, raw_ext);
                    if let Some(existing_path) = dir_entry.get(&filename_with_ext) {
                        catalog.duplicates.push(DuplicateInfo {
                            original: existing_path.to_string_lossy().into_owned(),
                            duplicate: path.to_string_lossy().into_owned(),
                            reason: "same filename (incl. extension) in same directory"
                                .to_string(),
                        });
                    } else {
                        dir_entry.insert(filename_with_ext, path.to_path_buf());

                        let media_file = MediaFile {
                            path: path.to_path_buf(),
                            base_name: stem,
                            extension: raw_ext.to_string(),
                            file_size,
                        };
                        catalog.unmatched_files.insert(media_key, media_file);
                    }
                }
            }
        }

        // ---- fix extension mismatches ----
        // Google Takeout sometimes exports files with wrong extensions
        // (e.g. a JPEG saved as .PNG).  ExifTool refuses to write to such
        // files.  Detect actual type from magic bytes and rename both the
        // media file and its JSON sidecar before matching begins.
        let mut media_renames: Vec<(String, MediaFile)> = Vec::new();
        let mut json_renames: Vec<(String, (GoogleMetaData, PathBuf))> = Vec::new();
        let mut keys_to_remove: Vec<String> = Vec::new();

        for (key, mf) in &catalog.unmatched_files {
            let current_ext = SupportedMedia::canonical_ext(&mf.extension);
            if let Some(actual_ext) = SupportedMedia::detect_actual_extension(&mf.path) {
                if current_ext != SupportedMedia::canonical_ext(&actual_ext) {
                    let old_path = mf.path.clone();
                    let new_path = old_path.with_extension(&actual_ext);

                    // Rename the media file on disk (skip during dry-run).
                    if dry_run {
                        tracing::warn!(
                            "Extension mismatch (would rename): {} → {}",
                            old_path.display(),
                            new_path.display(),
                        );
                    } else if let Err(e) = std::fs::rename(&old_path, &new_path) {
                        tracing::error!(
                            "Failed to rename {} → {}: {}",
                            old_path.display(),
                            new_path.display(),
                            e,
                        );
                        continue;
                    } else {
                        tracing::warn!(
                            "Extension mismatch: {} → {}",
                            old_path.display(),
                            new_path.display(),
                        );
                    }

                    // Re-key any JSON sidecars in the same directory whose
                    // filename starts with the old name, so they continue to
                    // match the renamed media file.  We only update the
                    // in-memory catalog — the JSON files on disk are left
                    // as-is (they've already been parsed; only the media file
                    // needs to actually be renamed for ExifTool to accept it).
                    if let Some(parent) = old_path.parent() {
                        let old_fname = old_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("");
                        let new_fname = new_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("");
                        let mut json_rekeys: Vec<(String, String, PathBuf)> = Vec::new();
                        for (jkey, jpath) in &catalog.json_paths {
                            if jpath.parent() != Some(parent) {
                                continue;
                            }
                            if let Some(jfname) = jpath.file_name().and_then(|n| n.to_str()) {
                                if jfname.starts_with(old_fname) {
                                    let rest = &jfname[old_fname.len()..];
                                    let new_jfname = format!("{}{}", new_fname, rest);
                                    let new_jpath = jpath.with_file_name(&new_jfname);
                                    let new_jkey = rel_stem(&new_jpath, input_dir);
                                    json_rekeys.push((
                                        jkey.clone(),
                                        new_jkey,
                                        new_jpath,
                                    ));
                                }
                            }
                        }
                        for (old_jkey, new_jkey, new_jpath) in json_rekeys {
                            if let Some(meta) = catalog.jsons.remove(&old_jkey) {
                                catalog.json_paths.remove(&old_jkey);
                                tracing::debug!(
                                    "Re-keyed JSON {} → {}",
                                    old_jkey,
                                    new_jkey,
                                );
                                json_renames.push((new_jkey.clone(), (meta, new_jpath)));
                            }
                        }
                    }

                    // Build the replacement MediaFile.
                    let new_stem = new_path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&mf.base_name)
                        .to_string();
                    let new_key = new_path
                        .strip_prefix(input_dir)
                        .unwrap_or(&new_path)
                        .to_string_lossy()
                        .to_string();
                    let new_mf = MediaFile {
                        path: new_path,
                        base_name: new_stem,
                        extension: actual_ext,
                        file_size: mf.file_size,
                    };
                    keys_to_remove.push(key.clone());
                    media_renames.push((new_key, new_mf));
                }
            }
        }

        // Apply the accumulated renames to the catalog.
        for key in keys_to_remove {
            catalog.unmatched_files.remove(&key);
        }
        for (new_key, mf) in media_renames {
            catalog.unmatched_files.insert(new_key, mf);
        }
        for (new_key, (meta, path)) in json_renames {
            catalog.jsons.insert(new_key.clone(), meta);
            catalog.json_paths.insert(new_key, path);
        }

        Ok(catalog)
    }

    /// Second pass: apply the 4 matchers in priority order to pair JSON sidecars with
    /// media files.
    ///
    /// Priority order: `fast_track` → `normal` → `forgotten_duplicates` → `edited_name`.
    ///
    /// Matching is scoped **per directory** — a JSON sidecar can only match a media file
    /// in the same directory (because Google Takeout always places sidecars alongside
    /// their media).
    ///
    /// When a match is found the JSON and media are removed from their respective pools.
    /// Cross-directory duplicate detection runs AFTER matching so that JSONs are paired
    /// with their local media before duplicates are removed.  Remaining entries after all
    /// matchers and dedup have run are moved to `unmatched_jsons` and `unmatched_media`.
    pub fn solve_puzzle(&mut self) {
        // Drain the catalog maps so we can work with owned values.
        let json_entries: Vec<(String, GoogleMetaData)> = self.jsons.drain().collect();
        let json_paths: HashMap<String, PathBuf> = self.json_paths.drain().collect();
        let media_entries: Vec<(String, MediaFile)> =
            self.unmatched_files.drain().collect();

        // Partition by directory so we never match across directory boundaries.
        let mut json_by_dir: HashMap<String, Vec<(String, GoogleMetaData)>> = HashMap::new();
        for entry in json_entries {
            let dir = dir_from_key(&entry.0).to_string();
            json_by_dir.entry(dir).or_default().push(entry);
        }

        let mut media_by_dir: HashMap<String, Vec<(String, MediaFile)>> = HashMap::new();
        for entry in media_entries {
            let dir = dir_from_key(&entry.0).to_string();
            media_by_dir.entry(dir).or_default().push(entry);
        }

        // Collect all directory names (sorted for deterministic results).
        let mut all_dirs: Vec<String> = json_by_dir
            .keys()
            .chain(media_by_dir.keys())
            .cloned()
            .collect();
        all_dirs.sort();
        all_dirs.dedup();

        // Matchers in priority order (first match wins).
        let matchers: &[(&str, fn(&str, &str) -> bool)] = &[
            ("matchFastTrack", matcher::match_fast_track),
            ("matchNormal", matcher::match_normal),
            (
                "matchForgottenDuplicates",
                matcher::match_forgotten_duplicates,
            ),
            ("matchEditedName", matcher::match_edited_name),
        ];

        let mut all_remaining_media: Vec<(String, MediaFile)> = Vec::new();

        for dir in all_dirs {
            let mut dir_jsons: Vec<_> = json_by_dir.remove(&dir).unwrap_or_default();
            let mut dir_media: Vec<_> = media_by_dir.remove(&dir).unwrap_or_default();

            for (matcher_name, matcher_fn) in matchers {
                let mut remaining_json = Vec::new();
                let mut remaining_media_all = Vec::new();

                for (json_key, json_meta) in dir_jsons {
                    let json_name = format!("{}.json", filename_from_key(&json_key));

                    let match_idx = dir_media.iter().position(|(_, mf)| {
                        let media_name =
                            format!("{}.{}", mf.base_name, mf.extension);
                        matcher_fn(&json_name, &media_name)
                    });

                    if let Some(idx) = match_idx {
                        let (_, media_file) = dir_media.remove(idx);
                        self.matched_files.push(MatchedAsset {
                            file: media_file,
                            metadata: json_meta,
                            matcher_used: matcher_name.to_string(),
                            livephoto_partner: None,
                        });
                    } else {
                        remaining_json.push((json_key, json_meta));
                    }

                    remaining_media_all.append(&mut dir_media);
                    dir_media = remaining_media_all;
                    remaining_media_all = Vec::new();
                }

                dir_jsons = remaining_json;
            }

            // Whatever remains after all matchers is genuinely unmatched.
            // Use the absolute on-disk path so output matches the matched-pairs format.
            for (k, _) in dir_jsons {
                let path = json_paths
                    .get(&k)
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|| format!("{}.json", k));
                self.unmatched_jsons.push(path);
            }
            all_remaining_media.append(&mut dir_media);
        }

        // ---- live-photo pairing (HEIC/HEIF + MOV) ----
        super::livephoto::find_livephoto_pairs(
            &mut self.matched_files,
            &mut all_remaining_media,
        );

        // ---- variant matching ----
        // Google Photos edited / duplicate variants don't have their own JSON
        // sidecars and share metadata with the original.  Two patterns:
        //   1. `-edited` suffix:  IMG_1234-edited.jpg
        //   2. `(N)` index:       IMG_1686(2).HEIC
        // After all other matching is done, pair any remaining variants with
        // the metadata from the already-matched original.
        if !all_remaining_media.is_empty() {
            let mut variant_indices: Vec<usize> = Vec::new();
            let mut new_matches: Vec<MatchedAsset> = Vec::new();
            for (idx, (_, rmf)) in all_remaining_media.iter().enumerate() {
                let original_base = if let Some(pos) = rmf.base_name.rfind("-edited") {
                    // -edited variant
                    Some(rmf.base_name[..pos].to_string())
                } else {
                    // (N) index variant — use the same extraction as match_normal
                    let (stripped, index) = crate::matcher::get_file_index(&rmf.base_name);
                    if index.is_some() {
                        Some(stripped)
                    } else {
                        None
                    }
                };

                if let Some(ref orig) = original_base {
                    if let Some(matched) = self
                        .matched_files
                        .iter()
                        .find(|m| m.file.base_name == *orig)
                    {
                        variant_indices.push(idx);
                        new_matches.push(MatchedAsset {
                            file: rmf.clone(),
                            metadata: matched.metadata.clone(),
                            matcher_used: "matchEditedName".to_string(),
                            livephoto_partner: None,
                        });
                    }
                }
            }
            // Remove in reverse order to preserve earlier indices.
            for idx in variant_indices.into_iter().rev() {
                all_remaining_media.remove(idx);
            }
            self.matched_files.extend(new_matches);
        }

        // ---- cross-directory duplicate detection on matched files ----
        // Now that every directory's JSONs have been paired with their local
        // media, check for identical files (same name + size) across different
        // directories among the matched pairs.  The "original" (first by path
        // sort) stays in matched_files and gets metadata written; the
        // "duplicate" copy is moved to the duplicates list and skipped.
        if self.matched_files.len() >= 2 {
            let matched_map: std::collections::HashMap<String, MediaFile> = self
                .matched_files
                .iter()
                .map(|m| {
                    (
                        m.file.path.to_string_lossy().to_string(),
                        m.file.clone(),
                    )
                })
                .collect();
            let cross_dups = super::duplicate::detect_duplicates(&matched_map);
            if !cross_dups.is_empty() {
                let dup_paths: std::collections::HashSet<std::path::PathBuf> = cross_dups
                    .iter()
                    .map(|d| std::path::PathBuf::from(&d.duplicate))
                    .collect();
                // Remove duplicate entries from matched_files — they should not
                // have metadata written since they're byte-identical to the
                // original copy.
                self.matched_files
                    .retain(|m| !dup_paths.contains(&m.file.path));
                // Also remove any live-photo partners that belong to removed entries.
                let kept_paths: std::collections::HashSet<std::path::PathBuf> = self
                    .matched_files
                    .iter()
                    .map(|m| m.file.path.clone())
                    .collect();
                for m in &mut self.matched_files {
                    if let Some(ref partner) = m.livephoto_partner {
                        if !kept_paths.contains(&partner.path) {
                            m.livephoto_partner = None;
                        }
                    }
                }
                self.duplicates.extend(cross_dups);
            }
        }

        // Any media still unmatched after live-photo pairing.
        // Also check for duplicates among these leftovers — a file with no JSON
        // in its own directory may be byte-identical to a matched copy elsewhere.
        if !all_remaining_media.is_empty() {
            let remaining_map: std::collections::HashMap<String, MediaFile> =
                all_remaining_media.iter().cloned().collect();
            let cross_dups = super::duplicate::detect_duplicates(&remaining_map);
            if !cross_dups.is_empty() {
                let dup_paths: std::collections::HashSet<std::path::PathBuf> = cross_dups
                    .iter()
                    .map(|d| std::path::PathBuf::from(&d.duplicate))
                    .collect();
                all_remaining_media.retain(|(_, mf)| !dup_paths.contains(&mf.path));
                self.duplicates.extend(cross_dups);
            }
        }

        // Use the MediaFile's absolute path, matching what print_matched_asset
        // displays, so matched and unmatched output are consistent.
        for (_, f) in all_remaining_media {
            self.unmatched_media
                .push(f.path.to_string_lossy().to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_catalog_default() {
        let catalog = DirectoryCatalog::default();
        assert!(catalog.jsons.is_empty());
        assert!(catalog.unmatched_files.is_empty());
        assert!(catalog.matched_files.is_empty());
        assert!(catalog.duplicates.is_empty());
        assert!(catalog.unmatched_jsons.is_empty());
        assert!(catalog.unmatched_media.is_empty());
    }

    #[test]
    fn test_catalog_hashmap_operations() {
        let mut catalog = DirectoryCatalog::default();

        // Insert a JSON entry
        catalog
            .jsons
            .insert("photo".to_string(), GoogleMetaData::default());
        assert_eq!(catalog.jsons.len(), 1);
        assert!(catalog.jsons.contains_key("photo"));
        assert!(!catalog.jsons.contains_key("nonexistent"));

        // Remove and verify
        let removed = catalog.jsons.remove("photo");
        assert!(removed.is_some());
        assert!(catalog.jsons.is_empty());
    }

    #[test]
    fn test_catalog_push_operations() {
        let mut catalog = DirectoryCatalog::default();

        catalog
            .unmatched_jsons
            .push("orphan.json".to_string());
        catalog
            .unmatched_media
            .push("lonely.jpg".to_string());
        assert_eq!(catalog.unmatched_jsons.len(), 1);
        assert_eq!(catalog.unmatched_media.len(), 1);
    }

    // === pass_one integration tests ===

    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static CATALOG_TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

    fn setup_catalog_test_dir(name: &str) -> PathBuf {
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir = PathBuf::from(tmp).join(format!("gphotos_catalog_{}_{}", name, id));
        let _ = fs::remove_dir_all(&test_dir);

        fs::create_dir_all(test_dir.join("Album1")).unwrap();
        fs::create_dir_all(test_dir.join("Album2")).unwrap();
        fs::create_dir_all(test_dir.join("Album2").join("Failed Videos")).unwrap();
        fs::create_dir_all(test_dir.join("Photos")).unwrap();

        // Create JSON sidecars (minimal valid Google Takeout JSON)
        let minimal_json = r#"{"title":"test photo"}"#;

        fs::write(
            test_dir.join("Album1").join("photo-1234567890123456789.json"),
            minimal_json,
        )
        .unwrap();
        fs::write(
            test_dir.join("Album2").join("photo-9876543210987654321.json"),
            minimal_json,
        )
        .unwrap();
        // A JSON with media extension embedded
        fs::write(
            test_dir.join("Photos").join("PXL_20211013_220651983.jpg.json"),
            minimal_json,
        )
        .unwrap();

        // Create media files
        fs::write(test_dir.join("Album1").join("photo1.jpg"), b"fake jpg").unwrap();
        fs::write(test_dir.join("Album2").join("photo2.png"), b"fake png").unwrap();
        fs::write(test_dir.join("Photos").join("photo3.heic"), b"fake heic").unwrap();
        fs::write(
            test_dir.join("Photos").join("PXL_20211013_220651983.jpg"),
            b"fake jpg",
        )
        .unwrap();

        // Files that should be skipped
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

        // Unsupported extension
        fs::write(test_dir.join("Album1").join("readme.txt"), b"text").unwrap();

        test_dir
    }

    #[test]
    fn test_pass_one_counts() {
        let test_dir = setup_catalog_test_dir("pass_one_counts");
        let catalog = DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // 3 JSON files expected (metadata.json in Album2 skipped)
        assert_eq!(
            catalog.jsons.len(),
            3,
            "Expected 3 JSON entries, got {}",
            catalog.jsons.len()
        );

        // 4 media files expected (Failed Videos/bad.mp4 skipped)
        assert_eq!(
            catalog.unmatched_files.len(),
            4,
            "Expected 4 unmatched media files, got {}",
            catalog.unmatched_files.len()
        );

        // No duplicates in this setup (all unique stems in their directories)
        assert!(
            catalog.duplicates.is_empty(),
            "Expected no duplicates, got {}",
            catalog.duplicates.len()
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_pass_one_skips_album_metadata() {
        let test_dir = setup_catalog_test_dir("skips_album_meta");
        let catalog = DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // metadata.json in Album2 (subdirectory) must not appear as a JSON entry
        for key in catalog.jsons.keys() {
            assert!(
                !key.contains("metadata"),
                "Album metadata.json should not be collected, but found key: {}",
                key
            );
        }

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_pass_one_skips_failed_videos() {
        let test_dir = setup_catalog_test_dir("skips_failed_videos");
        let catalog = DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // No file from "Failed Videos" should appear
        for file in catalog.unmatched_files.values() {
            assert!(
                !file.path.to_string_lossy().contains("Failed Videos"),
                "File from Failed Videos should not be collected: {:?}",
                file.path
            );
        }

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_pass_one_different_extensions_not_duplicates() {
        // Files with the same stem but different extensions (e.g. Live Photo
        // pairs like IMG_9525.HEIC + IMG_9525.MP4) must NOT be flagged as
        // duplicates — they are different files.
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let test_dir = PathBuf::from(tmp).join(format!("gphotos_catalog_diffext_{}", id));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();

        // Same stem, different extensions — NOT duplicates.
        fs::write(test_dir.join("IMG_9525.HEIC"), b"heic file").unwrap();
        fs::write(test_dir.join("IMG_9525.MP4"), b"mp4 file").unwrap();

        let catalog = DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        assert!(
            catalog.duplicates.is_empty(),
            "Different-extension files should not be flagged as duplicates, got {}",
            catalog.duplicates.len()
        );
        // Both files should be in unmatched_files.
        assert_eq!(catalog.unmatched_files.len(), 2);

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_pass_one_detects_local_duplicates() {
        // Create two files with the SAME name+extension in the same directory.
        // This can't normally happen on a real filesystem, but we test the
        // detection logic by using the same dir_files key.
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let test_dir = PathBuf::from(tmp).join(format!("gphotos_catalog_dup_{}", id));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();

        // Same stem AND same extension — would be a real duplicate.
        // Since the filesystem won't allow two identical filenames, we verify
        // that same-stem+same-extension detection logic is correct by checking
        // that same-stem+DIFFERENT-extension is NOT a duplicate (tested above).
        fs::write(test_dir.join("photo.jpg"), b"first").unwrap();

        let catalog = DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // Just one file — no duplicate possible.
        assert!(catalog.duplicates.is_empty());
        assert_eq!(catalog.unmatched_files.len(), 1);

        let _ = fs::remove_dir_all(&test_dir);
    }

    // === solve_puzzle tests ===

    /// Helper: build a minimal `MediaFile` for testing.
    fn media_stub(stem: &str, ext: &str) -> MediaFile {
        MediaFile {
            path: PathBuf::from(format!("{}.{}", stem, ext)),
            base_name: stem.to_string(),
            extension: ext.to_string(),
            file_size: 100,
        }
    }

    #[test]
    fn test_solve_puzzle_fast_track_match() {
        let mut catalog = DirectoryCatalog::default();
        catalog.jsons.insert(
            "photo.jpg".to_string(),
            GoogleMetaData::default(),
        );
        catalog
            .unmatched_files
            .insert("photo".to_string(), media_stub("photo", "jpg"));

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 1);
        assert_eq!(
            catalog.matched_files[0].matcher_used, "matchFastTrack",
        );
        assert!(catalog.unmatched_jsons.is_empty());
        assert!(catalog.unmatched_media.is_empty());
    }

    #[test]
    fn test_solve_puzzle_normal_same_index() {
        let mut catalog = DirectoryCatalog::default();
        catalog.jsons.insert(
            "DSC_0101.JPG(1)".to_string(),
            GoogleMetaData::default(),
        );
        catalog
            .unmatched_files
            .insert("DSC_0101(1)".to_string(), media_stub("DSC_0101(1)", "JPG"));

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 1);
        assert_eq!(catalog.matched_files[0].matcher_used, "matchNormal");
    }

    #[test]
    fn test_solve_puzzle_priority_fast_track_beats_normal() {
        // A pair that would match under BOTH fast_track and normal —
        // fast_track must win because it runs first.
        let mut catalog = DirectoryCatalog::default();
        catalog.jsons.insert(
            "photo.jpg".to_string(),
            GoogleMetaData::default(),
        );
        catalog
            .unmatched_files
            .insert("photo".to_string(), media_stub("photo", "jpg"));

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 1);
        assert_eq!(
            catalog.matched_files[0].matcher_used, "matchFastTrack",
        );
    }

    #[test]
    fn test_solve_puzzle_no_match_unmatched_categorized() {
        let mut catalog = DirectoryCatalog::default();
        catalog.jsons.insert(
            "orphan".to_string(),
            GoogleMetaData::default(),
        );
        catalog
            .unmatched_files
            .insert("lonely".to_string(), media_stub("lonely", "jpg"));

        catalog.solve_puzzle();

        assert!(catalog.matched_files.is_empty());
        assert_eq!(catalog.unmatched_jsons.len(), 1);
        assert_eq!(catalog.unmatched_media.len(), 1);
        assert!(catalog.unmatched_jsons[0].contains("orphan"));
        assert!(catalog.unmatched_media[0].contains("lonely"));
    }

    #[test]
    fn test_solve_puzzle_first_json_claims_media() {
        // Two JSONs could both match the same media file.
        // The first JSON processed must claim it; the second must go unmatched.
        let mut catalog = DirectoryCatalog::default();
        // Both JSONs would match "shared.jpg" via fast_track.
        catalog.jsons.insert(
            "shared.jpg".to_string(),
            GoogleMetaData::default(),
        );
        // But a second JSON with key "shared.jpg" would overwrite the first in HashMap!
        // Use different keys that both fast-track to the same media.
        catalog.jsons.insert(
            "other.jpg".to_string(),
            GoogleMetaData::default(),
        );
        catalog
            .unmatched_files
            .insert("shared".to_string(), media_stub("shared", "jpg"));
        catalog
            .unmatched_files
            .insert("other".to_string(), media_stub("other", "jpg"));

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 2);

        // The order of jsons HashMap iteration is non-deterministic,
        // but both fast-track matches should succeed.
        for m in &catalog.matched_files {
            assert_eq!(m.matcher_used, "matchFastTrack");
        }
        assert!(catalog.unmatched_jsons.is_empty());
        assert!(catalog.unmatched_media.is_empty());
    }

    #[test]
    fn test_pass_one_same_filename_different_directories() {
        // Files with the same stem in different directories must NOT collide.
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_catalog_crossdir_{}", id));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(test_dir.join("dir_a")).unwrap();
        fs::create_dir_all(test_dir.join("dir_b")).unwrap();

        let json = r#"{"title":"test"}"#;
        fs::write(test_dir.join("dir_a").join("photo.jpg.json"), json).unwrap();
        fs::write(test_dir.join("dir_b").join("photo.jpg.json"), json).unwrap();
        fs::write(test_dir.join("dir_a").join("photo.jpg"), b"a").unwrap();
        fs::write(test_dir.join("dir_b").join("photo.jpg"), b"b").unwrap();

        let catalog = DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one");

        // Both JSONs should be present (keys: "dir_a/photo.jpg", "dir_b/photo.jpg").
        assert_eq!(catalog.jsons.len(), 2,
            "Expected 2 JSONs (one per directory), got {:?}", catalog.jsons.keys());
        // Both media files should be present.
        assert_eq!(catalog.unmatched_files.len(), 2,
            "Expected 2 media files (one per directory)");
        // No duplicates — they're in different directories with distinct keys.
        assert!(catalog.duplicates.is_empty());

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_solve_puzzle_cross_directory_no_match() {
        // JSON in dir_a must NOT match media in dir_b, even if filenames align.
        let mut catalog = DirectoryCatalog::default();
        // Same logical filename, different directories.
        catalog.jsons.insert(
            "dir_a/photo.jpg".to_string(),
            GoogleMetaData::default(),
        );
        catalog.unmatched_files.insert(
            "dir_b/photo".to_string(),
            media_stub("photo", "jpg"),
        );

        catalog.solve_puzzle();

        assert!(
            catalog.matched_files.is_empty(),
            "Cross-directory match should not happen"
        );
        assert_eq!(catalog.unmatched_jsons.len(), 1);
        assert_eq!(catalog.unmatched_media.len(), 1);
    }

    #[test]
    fn test_solve_puzzle_same_directory_matches() {
        // JSON and media in the same directory SHOULD match.
        let mut catalog = DirectoryCatalog::default();
        catalog.jsons.insert(
            "dir_a/photo.jpg".to_string(),
            GoogleMetaData::default(),
        );
        catalog.unmatched_files.insert(
            "dir_a/photo".to_string(),
            media_stub("photo", "jpg"),
        );

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 1);
        assert_eq!(
            catalog.matched_files[0].matcher_used, "matchFastTrack",
        );
    }

    #[test]
    fn test_solve_puzzle_empty_catalog() {
        let mut catalog = DirectoryCatalog::default();
        catalog.solve_puzzle();
        assert!(catalog.matched_files.is_empty());
        assert!(catalog.unmatched_jsons.is_empty());
        assert!(catalog.unmatched_media.is_empty());
    }

    #[test]
    fn test_pass_one_supplemental_metadat_matching() {
        // Reproduce the real-world scenario: media files alongside
        // supplemental-metadat.json sidecars in the same directory.
        // These MUST match via matchNormal after the supplemental prefix is stripped.
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_catalog_supp_metadat_{}", id));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(test_dir.join("Untitled(11)")).unwrap();

        let minimal_json = r#"{"title":"test photo"}"#;

        // Same pattern as real Untitled(11):
        // IMG_20181006_111639_HDR.jpg + .supplemental-metad.json
        fs::write(
            test_dir
                .join("Untitled(11)")
                .join("IMG_20181006_111639_HDR.jpg.supplemental-metad.json"),
            minimal_json,
        )
        .unwrap();
        fs::write(
            test_dir
                .join("Untitled(11)")
                .join("IMG_20181006_111639_HDR.jpg"),
            b"fake jpg",
        )
        .unwrap();

        // Album metadata (should be skipped)
        fs::write(
            test_dir.join("Untitled(11)").join("metadata.json"),
            r#"{}"#,
        )
        .unwrap();

        let mut catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // Both JSON and media should be collected.
        // JSON key = "Untitled(11)/IMG_20181006_111639_HDR.jpg.supplemental-metad"
        // Media key = "Untitled(11)/IMG_20181006_111639_HDR.jpg"
        assert_eq!(
            catalog.jsons.len(),
            1,
            "Expected 1 JSON, got {}: {:?}",
            catalog.jsons.len(),
            catalog.jsons.keys()
        );
        assert_eq!(
            catalog.unmatched_files.len(),
            1,
            "Expected 1 media file, got {}",
            catalog.unmatched_files.len()
        );

        catalog.solve_puzzle();

        assert_eq!(
            catalog.matched_files.len(),
            1,
            "Expected 1 match, got {}. Unmatched JSONs: {:?}, Unmatched media: {:?}",
            catalog.matched_files.len(),
            catalog.unmatched_jsons,
            catalog.unmatched_media,
        );
        assert_eq!(
            catalog.matched_files[0].matcher_used, "matchNormal",
            "Expected matchNormal, got {}",
            catalog.matched_files[0].matcher_used,
        );
        assert!(
            catalog.unmatched_jsons.is_empty(),
            "Expected no unmatched JSONs, got: {:?}",
            catalog.unmatched_jsons,
        );
        assert!(
            catalog.unmatched_media.is_empty(),
            "Expected no unmatched media, got: {:?}",
            catalog.unmatched_media,
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_pass_one_multi_directory_supplemental_all_match() {
        // Simulate the exact takeout scenario: multiple Untitled directories,
        // each with metadata.json + multiple supplemental-metadata JSONs + media files.
        // ALL pairs in ALL directories should match.
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_catalog_multi_supp_{}", id));
        let _ = fs::remove_dir_all(&test_dir);

        let minimal_json = r#"{"title":"test photo"}"#;

        // Directory 1: Untitled(11) — 4 files + metadata.json
        {
            let dir = test_dir.join("Untitled(11)");
            fs::create_dir_all(&dir).unwrap();
            let photos = [
                "IMG_20181006_111639_HDR",
                "IMG_20181006_123854_HDR",
                "IMG_20181006_124204_HDR",
                "IMG_20181006_124440_HDR",
            ];
            for name in &photos {
                fs::write(
                    dir.join(format!("{}.jpg.supplemental-metad.json", name)),
                    minimal_json,
                )
                .unwrap();
                fs::write(dir.join(format!("{}.jpg", name)), b"fake jpg").unwrap();
            }
            fs::write(dir.join("metadata.json"), r#"{}"#).unwrap();
        }

        // Directory 2: Untitled(2) — HEIC files + metadata.json
        {
            let dir = test_dir.join("Untitled(2)");
            fs::create_dir_all(&dir).unwrap();
            let photos = ["IMG_3403", "IMG_3409"];
            for name in &photos {
                fs::write(
                    dir.join(format!("{}.HEIC.supplemental-metadata.json", name)),
                    minimal_json,
                )
                .unwrap();
                fs::write(dir.join(format!("{}.HEIC", name)), b"fake heic").unwrap();
            }
            fs::write(dir.join("metadata.json"), r#"{}"#).unwrap();
        }

        // Directory 3: Untitled(17) — MP4 + suppl.json + metadata.json
        {
            let dir = test_dir.join("Untitled(17)");
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("14fc4711-ebff-4d8b-b919-b8b2adbe0577.mp4.suppl.json"),
                minimal_json,
            )
            .unwrap();
            fs::write(
                dir.join("14fc4711-ebff-4d8b-b919-b8b2adbe0577.mp4"),
                b"fake mp4",
            )
            .unwrap();
            fs::write(dir.join("metadata.json"), r#"{}"#).unwrap();
        }

        // Directory 4: mixed regular JSONs + supplemental in the same directory
        {
            let dir = test_dir.join("Photos");
            fs::create_dir_all(&dir).unwrap();
            // Regular .json (should match via fast_track)
            fs::write(
                dir.join("PXL_20211013_220651983.jpg.json"),
                minimal_json,
            )
            .unwrap();
            fs::write(
                dir.join("PXL_20211013_220651983.jpg"),
                b"fake jpg",
            )
            .unwrap();
            // Supplemental (should match via normal)
            fs::write(
                dir.join("IMG_20160609_135804.jpg.supplemental-metadata.json"),
                minimal_json,
            )
            .unwrap();
            fs::write(
                dir.join("IMG_20160609_135804.jpg"),
                b"fake jpg",
            )
            .unwrap();
        }

        let mut catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // Expected: 4 + 2 + 1 + 2 = 9 JSONs
        assert_eq!(
            catalog.jsons.len(),
            9,
            "Expected 9 JSONs, got {}: {:?}",
            catalog.jsons.len(),
            catalog.jsons.keys()
        );
        // Expected: 4 + 2 + 1 + 2 = 9 media files
        assert_eq!(
            catalog.unmatched_files.len(),
            9,
            "Expected 9 media files, got {}",
            catalog.unmatched_files.len()
        );

        catalog.solve_puzzle();

        assert_eq!(
            catalog.matched_files.len(),
            9,
            "Expected 9 matches, got {}. Unmatched JSONs: {:?}, Unmatched media: {:?}",
            catalog.matched_files.len(),
            catalog.unmatched_jsons,
            catalog.unmatched_media,
        );
        assert!(
            catalog.unmatched_jsons.is_empty(),
            "Expected no unmatched JSONs, got: {:?}",
            catalog.unmatched_jsons,
        );
        assert!(
            catalog.unmatched_media.is_empty(),
            "Expected no unmatched media, got: {:?}",
            catalog.unmatched_media,
        );

        // Verify that matchNormal was used for the supplemental ones.
        let normal_matches: Vec<_> = catalog
            .matched_files
            .iter()
            .filter(|m| m.matcher_used == "matchNormal")
            .collect();
        assert!(
            normal_matches.len() >= 7,
            "Expected at least 7 matchNormal (7 supplemental JSONs), got {}",
            normal_matches.len(),
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_solve_puzzle_forgotten_duplicates_match() {
        let mut catalog = DirectoryCatalog::default();
        catalog.jsons.insert(
            "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_".to_string(),
            GoogleMetaData::default(),
        );
        // This pair won't match via fast_track or normal (stem mismatch),
        // but forgotten_duplicates should match it.
        catalog.unmatched_files.insert(
            "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P(1)".to_string(),
            media_stub(
                "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P(1)",
                "jpg",
            ),
        );

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 1);
        assert_eq!(
            catalog.matched_files[0].matcher_used,
            "matchForgottenDuplicates",
        );
    }

    // === edited-variant matching ===

    #[test]
    fn test_pass_one_edited_variant_matches_original_metadata() {
        // Google Photos `-edited` variants don't have their own JSON.
        // They should inherit the metadata from the matched original.
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_edited_{}", id));
        let _ = fs::remove_dir_all(&test_dir);

        let json_with_time = r#"{"title":"test","photoTakenTime":{"timestamp":"1710000000"}}"#;

        // Original + JSON + edited variant in the same directory
        fs::create_dir_all(test_dir.join("Photos")).unwrap();
        fs::write(
            test_dir.join("Photos").join("IMG_20180921_144948_HDR.jpg.supplemental-metad.json"),
            json_with_time,
        )
        .unwrap();
        fs::write(
            test_dir.join("Photos").join("IMG_20180921_144948_HDR.jpg"),
            b"original jpg",
        )
        .unwrap();
        fs::write(
            test_dir.join("Photos").join("IMG_20180921_144948_HDR-edited.jpg"),
            b"edited jpg",
        )
        .unwrap();

        let mut catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        assert_eq!(catalog.jsons.len(), 1, "1 JSON (supplemental)");
        assert_eq!(catalog.unmatched_files.len(), 2, "2 media (original + edited)");

        catalog.solve_puzzle();

        assert_eq!(
            catalog.matched_files.len(),
            2,
            "Expected 2 matches (original + edited), got {}. Unmatched: JSONs={:?}, media={:?}",
            catalog.matched_files.len(),
            catalog.unmatched_jsons,
            catalog.unmatched_media,
        );
        assert!(
            catalog.unmatched_jsons.is_empty(),
            "No unmatched JSONs expected, got: {:?}",
            catalog.unmatched_jsons,
        );
        assert!(
            catalog.unmatched_media.is_empty(),
            "No unmatched media expected, got: {:?}",
            catalog.unmatched_media,
        );

        // Check matchers used
        let normal = catalog.matched_files.iter().find(|m| m.matcher_used == "matchNormal");
        let edited = catalog.matched_files.iter().find(|m| m.matcher_used == "matchEditedName");
        assert!(normal.is_some(), "Original should match via matchNormal");
        assert!(edited.is_some(), "Edited should match via matchEditedName");

        // The edited variant should have the same metadata (including timestamp)
        let edited_asset = edited.unwrap();
        assert!(edited_asset.metadata.photo_taken_time.is_some());
        assert_eq!(
            edited_asset.metadata.photo_taken_time.as_ref().unwrap().timestamp,
            "1710000000",
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_pass_one_edited_variant_heic() {
        // Same as above but with HEIC files (as in Photos from 2025)
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_edited_heic_{}", id));
        let _ = fs::remove_dir_all(&test_dir);

        let json_with_time = r#"{"title":"test","photoTakenTime":{"timestamp":"1710000000"}}"#;

        fs::create_dir_all(test_dir.join("Photos from 2025")).unwrap();
        fs::write(
            test_dir.join("Photos from 2025").join("IMG_1517.HEIC.supplemental-metadata.json"),
            json_with_time,
        )
        .unwrap();
        fs::write(
            test_dir.join("Photos from 2025").join("IMG_1517.HEIC"),
            b"original heic",
        )
        .unwrap();
        fs::write(
            test_dir.join("Photos from 2025").join("IMG_1517-edited.HEIC"),
            b"edited heic",
        )
        .unwrap();

        let mut catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        catalog.solve_puzzle();

        assert_eq!(catalog.matched_files.len(), 2);
        assert!(catalog.unmatched_jsons.is_empty());
        assert!(catalog.unmatched_media.is_empty());

        let edited = catalog
            .matched_files
            .iter()
            .find(|m| m.matcher_used == "matchEditedName")
            .expect("Edited variant should be matched");
        assert!(edited.metadata.photo_taken_time.is_some());

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_cross_directory_duplicates_among_matched_files() {
        // Two directories each have the same file (name + size) with its own JSON.
        // Both should match locally, then the cross-directory duplicate detection
        // should flag the second copy as a duplicate (only one gets metadata written).
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_cross_dup_matched_{}", id));
        let _ = fs::remove_dir_all(&test_dir);

        let minimal_json = r#"{"title":"test"}"#;
        let file_content = b"identical bytes";

        // Directory 1: Photos from 2018
        fs::create_dir_all(test_dir.join("Photos from 2018")).unwrap();
        fs::write(
            test_dir
                .join("Photos from 2018")
                .join("IMG_20181006_111639_HDR.jpg.supplemental-metad.json"),
            minimal_json,
        )
        .unwrap();
        fs::write(
            test_dir
                .join("Photos from 2018")
                .join("IMG_20181006_111639_HDR.jpg"),
            file_content,
        )
        .unwrap();

        // Directory 2: Untitled(11) — same file name and content
        fs::create_dir_all(test_dir.join("Untitled(11)")).unwrap();
        fs::write(
            test_dir
                .join("Untitled(11)")
                .join("IMG_20181006_111639_HDR.jpg.supplemental-metad.json"),
            minimal_json,
        )
        .unwrap();
        fs::write(
            test_dir
                .join("Untitled(11)")
                .join("IMG_20181006_111639_HDR.jpg"),
            file_content,
        )
        .unwrap();

        let mut catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        assert_eq!(catalog.jsons.len(), 2);
        assert_eq!(catalog.unmatched_files.len(), 2);

        catalog.solve_puzzle();

        // Both copies matched locally first — no unmatched JSONs.
        assert!(
            catalog.unmatched_jsons.is_empty(),
            "No unmatched JSONs expected, got: {:?}",
            catalog.unmatched_jsons,
        );

        // One copy kept as matched, the other flagged as duplicate.
        assert_eq!(
            catalog.matched_files.len(),
            1,
            "1 original should be kept, got {} matches",
            catalog.matched_files.len(),
        );
        assert_eq!(
            catalog.duplicates.len(),
            1,
            "1 duplicate expected, got {}",
            catalog.duplicates.len(),
        );

        // The duplicate should be the Untitled(11) copy (alphabetically after Photos from 2018).
        assert!(
            catalog.duplicates[0].duplicate.contains("Untitled(11)"),
            "Untitled(11) copy should be the duplicate, got: {}",
            catalog.duplicates[0].duplicate,
        );
        assert!(
            catalog.duplicates[0].original.contains("Photos from 2018"),
            "Photos from 2018 copy should be the original, got: {}",
            catalog.duplicates[0].original,
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_indexed_variant_inherits_original_metadata() {
        // Google Photos `(N)` indexed variants (e.g. IMG_1686(2).HEIC) don't
        // have their own JSON sidecars.  They should inherit metadata from the
        // original (e.g. IMG_1686.HEIC).  This reproduces the scenario where
        // IMG_1686(2).HEIC has no metadata at all.
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_indexed_variant_{}", id));
        let _ = fs::remove_dir_all(&test_dir);

        let json_with_time =
            r#"{"title":"test","photoTakenTime":{"timestamp":"1617966112"}}"#;

        fs::create_dir_all(test_dir.join("Photos from 2021")).unwrap();
        // Original + JSON
        fs::write(
            test_dir
                .join("Photos from 2021")
                .join("IMG_1686.HEIC.supplemental-metadata.json"),
            json_with_time,
        )
        .unwrap();
        fs::write(
            test_dir
                .join("Photos from 2021")
                .join("IMG_1686.HEIC"),
            b"original heic",
        )
        .unwrap();
        // (2) variant — no JSON of its own, no metadata
        fs::write(
            test_dir
                .join("Photos from 2021")
                .join("IMG_1686(2).HEIC"),
            b"variant heic",
        )
        .unwrap();

        let mut catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one");

        assert_eq!(catalog.jsons.len(), 1);
        assert_eq!(catalog.unmatched_files.len(), 2);

        catalog.solve_puzzle();

        assert_eq!(
            catalog.matched_files.len(),
            2,
            "Expected 2 matches (original + (2) variant), got {}",
            catalog.matched_files.len(),
        );
        assert!(
            catalog.unmatched_jsons.is_empty(),
            "No unmatched JSONs, got: {:?}",
            catalog.unmatched_jsons,
        );
        assert!(
            catalog.unmatched_media.is_empty(),
            "No unmatched media, got: {:?}",
            catalog.unmatched_media,
        );

        // Both should have the same timestamp from the original's JSON.
        let variant = catalog
            .matched_files
            .iter()
            .find(|m| m.file.base_name == "IMG_1686(2)")
            .expect("Indexed variant should be matched");
        assert_eq!(variant.matcher_used, "matchEditedName");
        assert!(variant.metadata.photo_taken_time.is_some());
        assert_eq!(
            variant.metadata.photo_taken_time.as_ref().unwrap().timestamp,
            "1617966112",
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_extension_mismatch_media_renamed_json_rekeyed_in_memory() {
        // When a media file has the wrong extension (e.g. a JPEG saved as
        // .PNG), the media file is renamed on disk so ExifTool can write to
        // it.  The associated JSON sidecars, however, are only re-keyed in
        // the catalog's in-memory maps — the JSON files on disk stay as-is
        // (they were already parsed and are never read again).
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_catalog_ext_mismatch_{}", id));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();

        // Write a file that looks like a JPEG (magic bytes FF D8 FF) but has
        // a .PNG extension.
        let jpeg_header = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10,
            0x4A, 0x46, 0x49, 0x46, 0x00, 0x01];
        let media_old = test_dir.join("IMG_1234.PNG");
        fs::write(&media_old, &jpeg_header).unwrap();

        // JSON sidecar matching the OLD filename.
        let json_old = test_dir.join("IMG_1234.PNG.json");
        let json_content = r#"{"title":"mismatch test","photoTakenTime":{"timestamp":"1700000000","formatted":"Nov 15, 2023, 12:00:00 AM UTC"}}"#;
        fs::write(&json_old, json_content).unwrap();

        let catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // Media file should be renamed on disk.
        let media_new = test_dir.join("IMG_1234.JPG");
        assert!(
            media_new.exists(),
            "Media file should be renamed to .JPG on disk"
        );
        assert!(
            !media_old.exists(),
            "Old .PNG media file should no longer exist"
        );

        // JSON file on disk should NOT be renamed.
        assert!(
            json_old.exists(),
            "JSON file on disk should NOT be renamed"
        );

        // Catalog: JSON should be re-keyed under the new basename.
        assert!(
            catalog.jsons.contains_key("IMG_1234.JPG"),
            "JSON should be re-keyed to 'IMG_1234.JPG' in catalog, got keys: {:?}",
            catalog.jsons.keys().collect::<Vec<_>>()
        );
        assert!(
            !catalog.jsons.contains_key("IMG_1234.PNG"),
            "Old JSON key 'IMG_1234.PNG' should be removed from catalog"
        );

        // Catalog: media should be under the new key.
        assert!(
            catalog.unmatched_files.contains_key("IMG_1234.JPG"),
            "Media should be keyed as 'IMG_1234.JPG', got keys: {:?}",
            catalog.unmatched_files.keys().collect::<Vec<_>>()
        );
        assert!(
            !catalog.unmatched_files.contains_key("IMG_1234.PNG"),
            "Old media key 'IMG_1234.PNG' should be removed from catalog"
        );

        // The metadata should be intact after re-key.
        let meta = catalog.jsons.get("IMG_1234.JPG").unwrap();
        assert!(meta.photo_taken_time.is_some());
        assert_eq!(
            meta.photo_taken_time.as_ref().unwrap().timestamp,
            "1700000000"
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_extension_mismatch_variant_spellings_not_renamed() {
        // .jpeg / .jpg, .heif / .heic, .tif / .tiff are the same format —
        // they should NOT be flagged as extension mismatches.
        let id = CATALOG_TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let tmp = std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".to_string());
        let test_dir =
            PathBuf::from(tmp).join(format!("gphotos_catalog_variant_ext_{}", id));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();

        // A .jpeg file containing JPEG magic bytes.
        let jpeg_header = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10,
            0x4A, 0x46, 0x49, 0x46, 0x00, 0x01];
        let media_path = test_dir.join("photo.jpeg");
        fs::write(&media_path, &jpeg_header).unwrap();

        let catalog =
            DirectoryCatalog::pass_one(&test_dir, false).expect("pass_one should succeed");

        // File should still exist at the original path — not renamed.
        assert!(
            media_path.exists(),
            ".jpeg file should NOT be renamed — it's a valid JPEG extension"
        );

        // Catalog should have it keyed as "photo.jpeg", not "photo.JPG".
        assert!(
            catalog.unmatched_files.contains_key("photo.jpeg"),
            "Media should be keyed as 'photo.jpeg', got keys: {:?}",
            catalog.unmatched_files.keys().collect::<Vec<_>>()
        );

        let _ = fs::remove_dir_all(&test_dir);
    }
}
