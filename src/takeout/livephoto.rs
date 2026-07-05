use crate::media::types::MediaFile;
use crate::takeout::catalog::MatchedAsset;

/// Scan matched still-image assets for a corresponding video file (MOV or MP4)
/// among the remaining unmatched media, and pair them as Live Photos.
///
/// Works for any still-image format (HEIC, HEIF, JPG, JPEG, PNG, etc.).
/// - The video must share the same base filename and reside in the same directory
///   as the still image.
/// - The video inherits the still's metadata as a new `MatchedAsset` (matcher:
///   `"livephoto"`).
/// - The still's `livephoto_partner` field is set to point to the video.
/// - Paired videos are removed from `remaining_media`.
pub fn find_livephoto_pairs(
    matched: &mut Vec<MatchedAsset>,
    remaining_media: &mut Vec<(String, MediaFile)>,
) {
    // Still-image extensions: anything that isn't a video and isn't a GIF.
    fn is_still(ext: &str) -> bool {
        !matches!(ext, "mov" | "mp4" | "gif")
    }

    // We iterate by index because we push new entries into `matched` inside the loop.
    for i in 0..matched.len() {
        let mf = &matched[i].file;
        if !is_still(&mf.extension.to_lowercase()) {
            continue;
        }

        // Look for a video file (MOV or MP4) in the same directory with the same base name.
        // Google Takeout exports Live Photo videos as either MOV or MP4.
        let dir = mf.path.parent();
        let base = &mf.base_name;

        if let Some(idx) = remaining_media.iter().position(|(_, video)| {
            let ext = video.extension.to_lowercase();
            (ext == "mov" || ext == "mp4")
                && video.base_name == *base
                && video.path.parent() == dir
        }) {
            let (_, video_file) = remaining_media.remove(idx);

            // Video inherits the still's metadata as its own matched asset.
            matched.push(MatchedAsset {
                file: video_file.clone(),
                metadata: matched[i].metadata.clone(),
                matcher_used: "livephoto".to_string(),
                livephoto_partner: None,
            });

            // Point the still-image entry at its live-photo partner.
            matched[i].livephoto_partner = Some(video_file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::google_meta::GoogleMetaData;
    use std::path::PathBuf;

    fn media(path: &str) -> MediaFile {
        let p = PathBuf::from(path);
        MediaFile {
            path: p.clone(),
            base_name: p
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string(),
            extension: p
                .extension()
                .unwrap()
                .to_str()
                .unwrap()
                .to_string(),
            file_size: 100,
        }
    }

    #[test]
    fn test_heic_mov_pairing() {
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.HEIC"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![
            ("Album1/photo".to_string(), media("Album1/photo.MOV")),
            ("Album1/other".to_string(), media("Album1/other.jpg")),
        ];

        find_livephoto_pairs(&mut matched, &mut remaining);

        // HEIC should now have a livephoto_partner.
        assert!(matched[0].livephoto_partner.is_some());
        assert_eq!(
            matched[0]
                .livephoto_partner
                .as_ref()
                .unwrap()
                .extension
                .to_lowercase(),
            "mov"
        );

        // MOV should have been added as a matched asset.
        assert_eq!(matched.len(), 2);
        assert_eq!(matched[1].matcher_used, "livephoto");
        assert_eq!(matched[1].file.extension.to_lowercase(), "mov");

        // MOV should be removed from remaining.
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].1.extension.to_lowercase() != "mov");
    }

    #[test]
    fn test_no_mov_present() {
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.HEIC"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![(
            "Album1/other".to_string(),
            media("Album1/other.jpg"),
        )];

        find_livephoto_pairs(&mut matched, &mut remaining);

        // No MOV → livephoto_partner stays None.
        assert!(matched[0].livephoto_partner.is_none());
        assert_eq!(matched.len(), 1);
    }

    #[test]
    fn test_mov_different_directory_not_paired() {
        // MOV in a different directory must not be paired.
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.HEIC"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![(
            "Album2/photo".to_string(),
            media("Album2/photo.MOV"),
        )];

        find_livephoto_pairs(&mut matched, &mut remaining);

        assert!(matched[0].livephoto_partner.is_none());
        assert_eq!(remaining.len(), 1); // MOV not consumed
    }

    #[test]
    fn test_heif_mov_pairing() {
        // HEIF should also work (not just HEIC).
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.HEIF"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![(
            "Album1/photo".to_string(),
            media("Album1/photo.MOV"),
        )];

        find_livephoto_pairs(&mut matched, &mut remaining);

        assert!(matched[0].livephoto_partner.is_some());
        assert_eq!(matched.len(), 2);
    }

    #[test]
    fn test_heic_mp4_pairing() {
        // Google Takeout often exports Live Photo videos as MP4 instead of MOV.
        // HEIC + MP4 pairs must also be recognised.
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.HEIC"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![(
            "Album1/photo".to_string(),
            media("Album1/photo.MP4"),
        )];

        find_livephoto_pairs(&mut matched, &mut remaining);

        assert!(matched[0].livephoto_partner.is_some());
        assert_eq!(
            matched[0]
                .livephoto_partner
                .as_ref()
                .unwrap()
                .extension
                .to_lowercase(),
            "mp4"
        );
        assert_eq!(matched.len(), 2);
        assert_eq!(matched[1].matcher_used, "livephoto");
        assert_eq!(matched[1].file.extension.to_lowercase(), "mp4");
        assert!(remaining.is_empty());
    }

    #[test]
    fn test_heif_mp4_pairing() {
        // HEIF + MP4 should also work.
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.HEIF"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![(
            "Album1/photo".to_string(),
            media("Album1/photo.MP4"),
        )];

        find_livephoto_pairs(&mut matched, &mut remaining);

        assert!(matched[0].livephoto_partner.is_some());
        assert_eq!(matched.len(), 2);
    }

    #[test]
    fn test_jpg_mp4_pairing() {
        // JPG + MP4 — some Google Takeout exports use JPG for the still image
        // in a live photo pair.
        let mut matched = vec![MatchedAsset {
            file: media("Album1/photo.JPG"),
            metadata: GoogleMetaData::default(),
            matcher_used: "matchFastTrack".to_string(),
            livephoto_partner: None,
        }];

        let mut remaining = vec![(
            "Album1/photo".to_string(),
            media("Album1/photo.MP4"),
        )];

        find_livephoto_pairs(&mut matched, &mut remaining);

        assert!(matched[0].livephoto_partner.is_some());
        assert_eq!(
            matched[0]
                .livephoto_partner
                .as_ref()
                .unwrap()
                .extension
                .to_lowercase(),
            "mp4"
        );
        assert_eq!(matched.len(), 2);
        assert_eq!(matched[1].matcher_used, "livephoto");
    }
}
