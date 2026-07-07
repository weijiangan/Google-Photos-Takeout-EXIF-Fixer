use std::path::Path;

use crate::media::types::SupportedMedia;

/// Extract the `(N)` index from a filename and return the name without the index.
///
/// Finds the last `(digits)` pattern and strips it from the name.
/// Returns `(stripped_name, index_or_none)`.
pub fn get_file_index(name: &str) -> (String, Option<u32>) {
    let p1 = name.rfind('(');
    if let Some(p1) = p1 {
        let p2 = name.rfind(')');
        if let Some(p2) = p2 {
            if p2 > p1 {
                let idx_str = &name[p1 + 1..p2];
                if let Ok(idx) = idx_str.parse::<u32>() {
                    let stripped = format!("{}{}", &name[..p1], &name[p2 + 1..]);
                    return (stripped, Some(idx));
                }
            }
        }
    }
    (name.to_string(), None)
}

/// Match a JSON sidecar to a media file using the fast-track rule.
///
/// Strips the last extension from the JSON name and compares directly
/// with the media filename (case-sensitive).
///
/// Example: `photo.jpg.json` matches `photo.jpg`
pub fn match_fast_track(json_name: &str, media_name: &str) -> bool {
    // Strip the last extension from the JSON name
    let stripped = Path::new(json_name)
        .file_name()
        .and_then(|fname| fname.to_str())
        .map(|name| {
            if let Some(_ext) = Path::new(name).extension() {
                // Find the last '.' in the filename and trim suffix
                if let Some(pos) = name.rfind('.') {
                    &name[..pos]
                } else {
                    name
                }
            } else {
                name
            }
        })
        .unwrap_or(json_name);

    // Compare directly with media filename (case-sensitive)
    stripped == media_name
}

/// Match a JSON sidecar to a media file using the normal matching rules.
///
/// Steps:
/// 1. Extract and strip `(N)` index from both names
/// 2. If both have indexes and they differ → false
/// 3. Strip `supplemental-metadata` prefix from JSON name if present
/// 4. Strip `.json` extension from JSON name
/// 5. Check exact match
/// 6. Handle UTF-16 truncation: if filename > 46 UTF-16 code units, truncate and compare
/// 7. Handle single UTF-16 character difference
pub fn match_normal(json_name: &str, media_name: &str) -> bool {
    // Step 1: Extract indexes from both names
    let (media_name, media_index) = get_file_index(media_name);
    let (json_name, json_index) = get_file_index(json_name);

    // Step 2: If both have indexes and they differ → false
    if media_index != json_index {
        return false;
    }

    // Step 3: Strip `supplemental-metadata` prefix from JSON name if present
    // Find the last '.' in json_name to locate the middle extension
    let json_name_trimmed = {
        let mut result = json_name.to_string();
        if let Some(p2) = json_name.rfind('.') {
            if p2 > 1 {
                let before_last_ext = &json_name[..p2];
                if let Some(p1) = before_last_ext.rfind('.') {
                    if p1 > 1 {
                        let middle = &json_name[p1 + 1..p2];
                        if is_supplemental_metadata_prefix(middle) {
                            // Strip the middle extension: json_name[:p1] + json_name[p2:]
                            let mut new_result = String::with_capacity(p1 + (json_name.len() - p2));
                            new_result.push_str(&json_name[..p1]);
                            new_result.push_str(&json_name[p2..]);
                            result = new_result;
                        }
                    }
                }
            }
        }
        result
    };

    // Step 4: Strip the last extension from json_name_trimmed
    let (json_stripped, _ext) = strip_last_extension(&json_name_trimmed);

    // Step 5: Check exact match
    if json_stripped == media_name {
        return true;
    }

    // Step 6: Handle UTF-16 truncation
    // Check if filename exceeds 46 UTF-16 code units
    let media_utf16_len: usize = media_name.chars().map(|c| c.len_utf16()).sum();
    if media_utf16_len > 46 {
        let media_rune_count = media_name.chars().count();
        if media_rune_count > 46 {
            // Truncate to 46 runes and compare
            let truncated: String = media_name.chars().take(46).collect();
            if truncated == json_stripped {
                return true;
            }
        } else {
            // Step 7: Handle single character difference
            // Strip media extension, then strip last rune, compare
            let (media_base, _media_ext) = strip_last_extension(&media_name);
            if let Some(last_char) = media_base.chars().last() {
                let last_char_bytes = last_char.len_utf8();
                if media_base.len() > last_char_bytes {
                    let stripped_media = &media_base[..media_base.len() - last_char_bytes];
                    if stripped_media == json_stripped {
                        return true;
                    }
                }
            }
        }
    }

    false
}

/// Match a JSON sidecar to a media file using the edited-name rule.
///
/// Steps:
/// 1. Reject if media filename has `(N)` index
/// 2. Strip JSON extension (including `supplemental-metadata`, `suppl`, etc.)
/// 3. Strip media extension from both names
/// 4. Check if media filename starts with JSON base name
///
/// Example: `photo.jpg.json` matches `photo (edited).jpg`
/// but NOT `photo (3).jpg` (has index)
pub fn match_edited_name(json_name: &str, media_name: &str) -> bool {
    // Guard: empty JSON name should not match non-empty media
    // (empty string is a prefix of everything, which would give false positives)
    if json_name.is_empty() && !media_name.is_empty() {
        return false;
    }

    // Step 1: Reject if media filename has (N) index
    let (_, media_index) = get_file_index(media_name);
    if media_index.is_some() {
        return false;
    }

    // Step 2: Strip JSON extension from json_name
    let (json_base, _) = strip_last_extension(json_name);

    // Check for supplemental-metadata prefix in the stripped name
    let base = if let Some(p2) = json_base.rfind('.') {
        if p2 > 1 {
            let middle = &json_base[p2 + 1..];
            if is_supplemental_metadata_prefix(middle) {
                // Strip the supplemental prefix segment
                // p2 is found in json_base (json_name minus last extension),
                // so it indexes correctly into the original json_name
                json_name[..p2].to_string()
            } else {
                json_base
            }
        } else {
            json_base
        }
    } else {
        json_base
    };

    // Step 3: Strip media extension from both names (mirrors Go's conditional:
    // only strip when base has a recognized media extension)
    let ext = base.rfind('.').map(|pos| &base[pos + 1..]).unwrap_or("");
    let (base_final, media_final) = if !ext.is_empty() && SupportedMedia::is_media(ext) {
        let (b, _) = strip_last_extension(&base);
        let (m, _) = strip_last_extension(media_name);
        (b, m)
    } else {
        (base, media_name.to_string())
    };

    // Step 4: Check if media filename starts with JSON base name
    media_final.starts_with(&base_final)
}

/// Match a JSON sidecar to a media file using the forgotten-duplicates rule.
///
/// Steps:
/// 1. Strip extensions from both names
/// 2. Check if media filename starts with JSON name
/// 3. Difference must be < 10 UTF-16 code units
///
/// Example: `photo.jpg.json` matches `photo (copy).jpg`
/// but NOT `completely_different.jpg`
pub fn match_forgotten_duplicates(json_name: &str, media_name: &str) -> bool {
    // Guard: empty JSON name should not match non-empty media
    // (empty string is a prefix of everything)
    if json_name.is_empty() && !media_name.is_empty() {
        return false;
    }

    // Step 1: Strip the last extension from both names
    // (mirrors Go's single path.Ext() strip; see deviation note in TASKS)
    let (json_stripped, _) = strip_last_extension(json_name);
    let (media_stripped, _) = strip_last_extension(media_name);

    // Step 2: Check if media filename starts with JSON name
    if media_stripped.starts_with(&json_stripped) {
        // Step 3: Difference must be < 10 UTF-16 code units
        let a: usize = json_stripped.chars().map(|c| c.len_utf16()).sum();
        let b: usize = media_stripped.chars().map(|c| c.len_utf16()).sum();
        if b - a < 10 {
            return true;
        }
    }
    false
}

/// Check if a string is a supplemental-metadata prefix variant.
/// Mirrors Go's strings.HasPrefix("supplemental-metadata", s) —
/// returns true when `s` is a prefix of "supplemental-metadata".
fn is_supplemental_metadata_prefix(s: &str) -> bool {
    "supplemental-metadata".starts_with(s)
}

/// Strip the last extension from a filename and return (base, extension).
fn strip_last_extension(name: &str) -> (String, String) {
    if let Some(pos) = name.rfind('.') {
        let base = name[..pos].to_string();
        let ext = name[pos + 1..].to_string();
        (base, ext)
    } else {
        (name.to_string(), String::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fast_track_direct_match() {
        assert!(match_fast_track("photo.jpg.json", "photo.jpg"));
    }

    #[test]
    fn test_fast_track_no_match() {
        assert!(!match_fast_track("photo.jpg.json", "other.jpg"));
    }

    #[test]
    fn test_fast_track_with_index() {
        assert!(match_fast_track("photo (3).jpg.json", "photo (3).jpg"));
    }

    #[test]
    fn test_fast_track_pxl_match() {
        assert!(match_fast_track(
            "PXL_20211013_220651983.jpg.json",
            "PXL_20211013_220651983.jpg"
        ));
    }

    #[test]
    fn test_fast_track_pxl_no_match() {
        assert!(!match_fast_track(
            "PXL_20211013_220651983.jpg.json",
            "PXL_20211013_220651958.jpg"
        ));
    }

    #[test]
    fn test_fast_track_jpg_uppercase() {
        assert!(match_fast_track("DSC_0100.JPG.json", "DSC_0100.JPG"));
    }

    #[test]
    fn test_fast_track_mp_jpg() {
        assert!(match_fast_track(
            "PXL_20231118_035751175.MP.jpg.json",
            "PXL_20231118_035751175.MP.jpg"
        ));
    }

    #[test]
    fn test_fast_track_tilde() {
        assert!(match_fast_track(
            "PXL_20210102_221126856.MP~2.jpg.json",
            "PXL_20210102_221126856.MP~2.jpg"
        ));
    }

    // ===== match_normal tests =====

    #[test]
    fn test_normal_direct_match() {
        assert!(match_normal("photo.jpg.json", "photo.jpg"));
    }

    #[test]
    fn test_normal_no_match() {
        assert!(!match_normal("photo.jpg.json", "other.jpg"));
    }

    #[test]
    fn test_normal_same_index() {
        // DSC_0101.JPG(1).json with DSC_0101(1).JPG
        assert!(match_normal("DSC_0101.JPG(1).json", "DSC_0101(1).JPG"));
    }

    #[test]
    fn test_normal_different_index() {
        // DSC_0102.JPG(2).json with DSC_0102(1).JPG
        assert!(!match_normal("DSC_0102.JPG(2).json", "DSC_0102(1).JPG"));
    }

    #[test]
    fn test_normal_json_has_index_media_no_index() {
        // DSC_0103.JPG(1).json with DSC_0103.JPG — no match (index mismatch)
        assert!(!match_normal("DSC_0103.JPG(1).json", "DSC_0103.JPG"));
    }

    #[test]
    fn test_normal_media_has_index_json_no_index() {
        // DSC_0104.JPG.json with DSC_0104(1).JPG — no match
        assert!(!match_normal("DSC_0104.JPG.json", "DSC_0104(1).JPG"));
    }

    #[test]
    fn test_normal_heic_index() {
        // IMG_2710.HEIC(1).json with IMG_2710(1).HEIC
        assert!(match_normal("IMG_2710.HEIC(1).json", "IMG_2710(1).HEIC"));
    }

    #[test]
    fn test_normal_utf16_truncation() {
        // Long emoji filename — truncated to 46 UTF-16 code units
        let json_name = "😀😃😄😁😆😅😂🤣🥲☺️😊😇🙂🙃😉😌😍🥰😘😗😙😚😋.json";
        let media_name = "😀😃😄😁😆😅😂🤣🥲☺️😊😇🙂🙃😉😌😍🥰😘😗😙😚😋😛.jpg";
        assert!(match_normal(json_name, media_name));
    }

    #[test]
    fn test_normal_long_filename_suffix_difference() {
        // Backyard_ceremony_wedding_photography_xxxxxxx_(494).json
        // Backyard_ceremony_wedding_photography_xxxxxxx_m(494).jpg
        assert!(match_normal(
            "Backyard_ceremony_wedding_photography_xxxxxxx_(494).json",
            "Backyard_ceremony_wedding_photography_xxxxxxx_m(494).jpg"
        ));
    }

    #[test]
    fn test_normal_long_filename_different_index() {
        // Backyard_ceremony_wedding_photography_xxxxxxx_(494).json
        // Backyard_ceremony_wedding_photography_xxxxxxx_m(185).jpg
        assert!(!match_normal(
            "Backyard_ceremony_wedding_photography_xxxxxxx_(494).json",
            "Backyard_ceremony_wedding_photography_xxxxxxx_m(185).jpg"
        ));
    }

    #[test]
    fn test_normal_uuid_suffix() {
        // original_1d4caa6f-16c6-4c3d-901b-9387de10e528_.json
        // original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P.jpg
        assert!(match_normal(
            "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_.json",
            "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P.jpg"
        ));
    }

    #[test]
    fn test_normal_long_exposure_truncation() {
        // PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGIN.json
        // PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGINA.jpg
        assert!(match_normal(
            "PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGIN.json",
            "PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGINA.jpg"
        ));
    }

    #[test]
    fn test_normal_uuid_space() {
        // 05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jp.json
        // 05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jpg
        assert!(match_normal(
            "05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jp.json",
            "05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_metadata_full() {
        // 20161105_170829.jpg.supplemental-metadata.json
        // 20161105_170829.jpg
        assert!(match_normal(
            "20161105_170829.jpg.supplemental-metadata.json",
            "20161105_170829.jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_metadata_supple() {
        // Screenshot_20231027_123303_Facebook.jpg.supple.json
        // Screenshot_20231027_123303_Facebook.jpg
        assert!(match_normal(
            "Screenshot_20231027_123303_Facebook.jpg.supple.json",
            "Screenshot_20231027_123303_Facebook.jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_metadata_with_index() {
        // Screenshot_20231027_123303_Facebook.jpg.supple(1).json
        // Screenshot_20231027_123303_Facebook(1).jpg
        assert!(match_normal(
            "Screenshot_20231027_123303_Facebook.jpg.supple(1).json",
            "Screenshot_20231027_123303_Facebook(1).jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_metadat() {
        // MVIMG_20191230_232926.jpg.supplemental-metadat.json
        // MVIMG_20191230_232926.jpg
        assert!(match_normal(
            "MVIMG_20191230_232926.jpg.supplemental-metadat.json",
            "MVIMG_20191230_232926.jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_me() {
        // Screenshot_20200301-161151.png.supplemental-me.json
        // Screenshot_20200301-161151.png
        assert!(match_normal(
            "Screenshot_20200301-161151.png.supplemental-me.json",
            "Screenshot_20200301-161151.png"
        ));
    }

    #[test]
    fn test_normal_supplemental_metad() {
        // MVIMG_20200207_134534~2.jpg.supplemental-metad.json
        // MVIMG_20200207_134534~2.jpg
        assert!(match_normal(
            "MVIMG_20200207_134534~2.jpg.supplemental-metad.json",
            "MVIMG_20200207_134534~2.jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_with_index_brackets() {
        // Scan35.jpg.supplemental-metadata(1).json
        // Scan35(1).jpg
        assert!(match_normal(
            "Scan35.jpg.supplemental-metadata(1).json",
            "Scan35(1).jpg"
        ));
    }

    #[test]
    fn test_normal_supplemental_video_index() {
        // CLIP0001.AVI.supplemental-metadata(10).json
        // CLIP0001(10).AVI
        assert!(match_normal(
            "CLIP0001.AVI.supplemental-metadata(10).json",
            "CLIP0001(10).AVI"
        ));
    }

    #[test]
    fn test_normal_snapchat_truncation() {
        // Screenshot_2024-08-31-00-53-48-647_com.snapcha.json
        // Screenshot_2024-08-31-00-53-48-647_com.snapchat.jpg
        assert!(match_normal(
            "Screenshot_2024-08-31-00-53-48-647_com.snapcha.json",
            "Screenshot_2024-08-31-00-53-48-647_com.snapchat.jpg"
        ));
    }

    #[test]
    fn test_normal_instagram_short_ext() {
        // 13039_327707840323_537645323_9470255_27214_n.j(1).json
        // 13039_327707840323_537645323_9470255_27214_n(1).jpg
        assert!(match_normal(
            "13039_327707840323_537645323_9470255_27214_n.j(1).json",
            "13039_327707840323_537645323_9470255_27214_n(1).jpg"
        ));
    }

    #[test]
    fn test_normal_no_match_different_names() {
        assert!(!match_normal(
            "PXL_20211013_220651983.jpg.json",
            "PXL_20211013_220651958.jpg"
        ));
    }

    #[test]
    fn test_normal_empty_json() {
        assert!(!match_normal("", "photo.jpg"));
    }

    #[test]
    fn test_normal_empty_media() {
        assert!(!match_normal("photo.jpg.json", ""));
    }

    #[test]
    fn test_normal_both_empty() {
        assert!(match_normal("", ""));
    }

    #[test]
    fn test_normal_supple_short_prefix() {
        assert!(match_normal(
            "test.jpg.supple.json",
            "test.jpg"
        ));
    }

    // ===== match_edited_name tests =====

    #[test]
    fn test_edited_basic_edited_suffix() {
        // photo.jpg.json matches photo (edited).jpg
        assert!(match_edited_name("photo.jpg.json", "photo (edited).jpg"));
    }

    #[test]
    fn test_edited_reject_index() {
        // photo.jpg.json does NOT match photo (3).jpg (has index)
        assert!(!match_edited_name("photo.jpg.json", "photo (3).jpg"));
    }

    #[test]
    fn test_edited_different_name() {
        // photo.jpg.json does NOT match other.jpg
        assert!(!match_edited_name("photo.jpg.json", "other.jpg"));
    }

    #[test]
    fn test_edited_portrait_match() {
        // PXL_20220405_090123740.PORTRAIT.jpg.json ↔ PXL_20220405_090123740.PORTRAIT-modifié.jpg
        assert!(match_edited_name(
            "PXL_20220405_090123740.PORTRAIT.jpg.json",
            "PXL_20220405_090123740.PORTRAIT-modifié.jpg"
        ));
    }

    #[test]
    fn test_edited_portrait_no_match() {
        // Different numbers in name → no match
        assert!(!match_edited_name(
            "PXL_20220405_090123740.PORTRAIT.jpg.json",
            "PXL_20220405_090123741.PORTRAIT-modifié.jpg"
        ));
    }

    #[test]
    fn test_edited_supplemental_full() {
        // IMAG0061.JPG.supplemental-metadata.json ↔ IMAG0061-edited.JPG
        assert!(match_edited_name(
            "IMAG0061.JPG.supplemental-metadata.json",
            "IMAG0061-edited.JPG"
        ));
    }

    #[test]
    fn test_edited_supplemental_metadat() {
        // IMG-20230325-WA0122~2.jpg.supplemental-metadat.json ↔ IMG-20230325-WA0122~2-edited.jpg
        assert!(match_edited_name(
            "IMG-20230325-WA0122~2.jpg.supplemental-metadat.json",
            "IMG-20230325-WA0122~2-edited.jpg"
        ));
    }

    #[test]
    fn test_edited_supplemental_no_ext() {
        // 2234089303984509579.supplemental-metadata.json ↔ 2234089303984509579-edited.jpg
        // After stripping supplemental, base has no media extension → compare without stripping
        assert!(match_edited_name(
            "2234089303984509579.supplemental-metadata.json",
            "2234089303984509579-edited.jpg"
        ));
    }

    #[test]
    fn test_edited_supple() {
        // Screenshot_20231027_123303_Facebook.jpg.supple.json ↔ Screenshot_20231027_123303_Facebook-edited.jpg
        assert!(match_edited_name(
            "Screenshot_20231027_123303_Facebook.jpg.supple.json",
            "Screenshot_20231027_123303_Facebook-edited.jpg"
        ));
    }

    #[test]
    fn test_edited_media_has_index_rejected() {
        // Even if names would otherwise match, index in media name → false
        assert!(!match_edited_name(
            "DSC_0104.JPG.json",
            "DSC_0104(1).JPG"
        ));
    }

    #[test]
    fn test_edited_empty_json() {
        assert!(!match_edited_name("", "photo.jpg"));
    }

    #[test]
    fn test_edited_empty_media() {
        assert!(!match_edited_name("photo.jpg.json", ""));
    }

    #[test]
    fn test_edited_both_empty() {
        assert!(match_edited_name("", ""));
    }

    // ===== match_forgotten_duplicates tests =====

    #[test]
    fn test_forgotten_basic_edited_suffix_goes_to_edited_name() {
        // photo.jpg.json does NOT match photo (copy).jpg via forgotten duplicates —
        // this pair is handled by match_edited_name in the Go pipeline
        assert!(!match_forgotten_duplicates("photo.jpg.json", "photo (copy).jpg"));
        // Verify it IS handled by match_edited_name
        assert!(match_edited_name("photo.jpg.json", "photo (copy).jpg"));
    }

    #[test]
    fn test_forgotten_different_name() {
        // photo.jpg.json does NOT match completely_different.jpg
        assert!(!match_forgotten_duplicates(
            "photo.jpg.json",
            "completely_different.jpg"
        ));
    }

    #[test]
    fn test_forgotten_suffix_too_long() {
        // Suffix difference >= 10 UTF-16 code units → false
        // "photo" vs "photo (a very long suffix that exceeds limit)" → diff > 10
        assert!(!match_forgotten_duplicates(
            "photo.jpg.json",
            "photo (a very long suffix that exceeds limit).jpg"
        ));
    }

    #[test]
    fn test_forgotten_uuid_suffix() {
        // original_1d4caa6f-16c6-4c3d-901b-9387de10e528_.json
        // original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P(1).jpg
        // Suffix "_P(1)" = 5 UTF-16 units < 10 → match
        assert!(match_forgotten_duplicates(
            "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_.json",
            "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P(1).jpg"
        ));
    }

    #[test]
    fn test_forgotten_no_prefix_match() {
        // Media doesn't start with JSON base → false
        assert!(!match_forgotten_duplicates(
            "photo.jpg.json",
            "other_photo (copy).jpg"
        ));
    }

    #[test]
    fn test_forgotten_empty_json() {
        assert!(!match_forgotten_duplicates("", "photo.jpg"));
    }

    #[test]
    fn test_forgotten_empty_media() {
        assert!(!match_forgotten_duplicates("photo.jpg.json", ""));
    }

    #[test]
    fn test_forgotten_both_empty() {
        // Both empty: "" starts with "", diff = 0 < 10 → true
        assert!(match_forgotten_duplicates("", ""));
    }
}
