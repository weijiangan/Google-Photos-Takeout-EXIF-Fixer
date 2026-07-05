use std::collections::HashMap;
use std::path::Path;

use crate::media::types::MediaFile;
use crate::takeout::catalog::{DirectoryCatalog, DuplicateInfo};

/// Detect cross-directory duplicates among unmatched media files.
///
/// Two files are duplicates when they share the same base filename (stem) **and** the
/// same file size but live in different directories.  The first occurrence (sorted by
/// path) is treated as the original; all later matches are duplicates.
pub fn detect_duplicates(catalog: &DirectoryCatalog) -> Vec<DuplicateInfo> {
    let mut duplicates = Vec::new();

    // Group media files by their unqualified stem (just the filename, no directory).
    let mut by_stem: HashMap<&str, Vec<&MediaFile>> = HashMap::new();
    for (key, mf) in &catalog.unmatched_files {
        let stem = Path::new(key)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(key);
        by_stem.entry(stem).or_default().push(mf);
    }

    for (_stem, files) in &by_stem {
        if files.len() < 2 {
            continue; // only one file with this stem — cannot be a duplicate
        }

        // Within the same stem group, further partition by file size.
        let mut by_size: HashMap<u64, Vec<&MediaFile>> = HashMap::new();
        for f in files {
            by_size.entry(f.file_size).or_default().push(*f);
        }

        for (_size, same_size) in &by_size {
            if same_size.len() < 2 {
                continue; // only one file of this size
            }

            // Sort by path so "first occurrence" is deterministic.
            let mut sorted = same_size.clone();
            sorted.sort_by_key(|f| &f.path);

            let original = &sorted[0];
            for dup in &sorted[1..] {
                duplicates.push(DuplicateInfo {
                    original: original.path.to_string_lossy().into_owned(),
                    duplicate: dup.path.to_string_lossy().into_owned(),
                    reason: format!(
                        "same basename ({}) and size ({}) in different directories",
                        original.base_name,
                        original.file_size,
                    ),
                });
            }
        }
    }

    duplicates
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::media::types::MediaFile;

    fn media(path: &str, size: u64) -> MediaFile {
        let p = Path::new(path);
        MediaFile {
            path: PathBuf::from(path),
            base_name: p.file_stem().unwrap().to_str().unwrap().to_string(),
            extension: p.extension().unwrap().to_str().unwrap().to_string(),
            file_size: size,
        }
    }

    fn catalog_with(entries: Vec<(String, MediaFile)>) -> DirectoryCatalog {
        let mut c = DirectoryCatalog::default();
        for (key, mf) in entries {
            c.unmatched_files.insert(key, mf);
        }
        c
    }

    #[test]
    fn test_same_name_and_size_in_different_dirs() {
        let catalog = catalog_with(vec![
            ("Album1/photo".to_string(), media("Album1/photo.jpg", 1000)),
            ("Album2/photo".to_string(), media("Album2/photo.jpg", 1000)),
        ]);

        let dups = detect_duplicates(&catalog);
        assert_eq!(dups.len(), 1);
        assert!(dups[0].reason.contains("same basename"));
        assert!(dups[0].reason.contains("size"));
    }

    #[test]
    fn test_same_name_different_size_not_duplicate() {
        let catalog = catalog_with(vec![
            ("Album1/photo".to_string(), media("Album1/photo.jpg", 1000)),
            ("Album2/photo".to_string(), media("Album2/photo.jpg", 2000)),
        ]);

        let dups = detect_duplicates(&catalog);
        assert!(dups.is_empty());
    }

    #[test]
    fn test_same_name_same_directory_not_duplicate() {
        // Same directory — these are already handled as local duplicates in pass_one.
        // The cross-directory detector should find nothing.
        let catalog = catalog_with(vec![
            ("photo".to_string(), media("photo.jpg", 1000)),
            ("photo_copy".to_string(), media("photo_copy.jpg", 1000)),
        ]);

        let dups = detect_duplicates(&catalog);
        assert!(dups.is_empty());
    }

    #[test]
    fn test_first_occurrence_kept() {
        let catalog = catalog_with(vec![
            ("Album1/photo".to_string(), media("Album1/photo.jpg", 1000)),
            ("Album2/photo".to_string(), media("Album2/photo.jpg", 1000)),
            ("Album3/photo".to_string(), media("Album3/photo.jpg", 1000)),
        ]);

        let dups = detect_duplicates(&catalog);
        assert_eq!(dups.len(), 2, "two duplicates should be detected");

        // First by path sort (Album1 < Album2 < Album3) should be the original.
        assert!(dups[0].original.contains("Album1"));
        assert!(dups[0].duplicate.contains("Album2"));
        assert!(dups[1].original.contains("Album1"));
        assert!(dups[1].duplicate.contains("Album3"));
    }
}
