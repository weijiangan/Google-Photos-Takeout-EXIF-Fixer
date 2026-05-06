/// Extract the `(N)` index suffix from a filename.
///
/// Examples:
/// - `"photo (3).jpg"` → `Some(3)`
/// - `"photo.jpg"` → `None`
pub fn get_file_index(name: &str) -> Option<u32> {
    // Find last " ("
    let paren_start = name.rfind(" (")?;

    let after_paren = &name[paren_start + 2..]; // skip " ("

    // Find closing paren
    let close_paren = after_paren.find(')')?;

    let num_str = &after_paren[..close_paren];
    let num: u32 = num_str.parse().ok()?;

    // Verify nothing unexpected after the closing paren (only extension or end-of-string)
    let after_close = &after_paren[close_paren + 1..];
    if !after_close.is_empty() && !after_close.starts_with('.') {
        return None;
    }

    Some(num)
}

/// Strip the `.json` extension and any intermediate supplemental-metadata suffix.
///
/// Examples:
/// - `"photo.jpg.json"` → `"photo.jpg"`
/// - `"photo.jpg.supplemental-metadata(1).json"` → `"photo.jpg"`
pub fn strip_json_extension(name: &str) -> String {
    let mut result = name.to_string();

    // Strip trailing .json
    if let Some(stripped) = result.strip_suffix(".json") {
        result = stripped.to_string();
    }

    // Strip supplemental-metadata or supplemental-metadata(N) suffix
    if let Some(dot_pos) = result.rfind(".supplemental-metadata") {
        let suffix = &result[dot_pos..];
        // Check it matches: .supplemental-metadata optionally followed by (N)
        let after_prefix = &suffix[".supplemental-metadata".len()..];
        if after_prefix.is_empty() {
            result = result[..dot_pos].to_string();
        } else if after_prefix.starts_with('(') && after_prefix.ends_with(')') {
            // Verify it's (N) — all digits between parens
            let inner = &after_prefix[1..after_prefix.len() - 1];
            if inner.chars().all(|c| c.is_ascii_digit()) {
                result = result[..dot_pos].to_string();
            }
        }
    }

    result
}

/// Strip supplemental prefix from the filename.
///
/// Google trims "supplemental-metadata" from the back, so any leading substring
/// from `s` to `supplemental-metadata` (followed by a space) is a valid prefix.
///
/// Examples:
/// - `"supplemental-metadata photo.jpg"` → `"photo.jpg"`
/// - `"supplemental-m photo.jpg"` → `"photo.jpg"`
/// - `"s photo.jpg"` → `"photo.jpg"`
pub fn strip_supplemental_prefix(name: &str) -> String {
    let full = "supplemental-metadata";

    // Trim from the back: try full prefix, then progressively shorter
    for end in (1..=full.len()).rev() {
        let prefix = &full[..end];
        if let Some(stripped) = name.strip_prefix(prefix) {
            if let Some(rest) = stripped.strip_prefix(' ') {
                return rest.to_string();
            }
        }
    }

    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_file_index() {
        assert_eq!(get_file_index("photo (3).jpg"), Some(3));
        assert_eq!(get_file_index("photo.jpg"), None);
        assert_eq!(get_file_index("photo (0).jpg"), Some(0));
        assert_eq!(get_file_index("photo (42).mp4"), Some(42));
        assert_eq!(get_file_index("photo(3).jpg"), None); // no space before paren
        assert_eq!(get_file_index("IMG_1234 (1).jpg"), Some(1));
    }

    #[test]
    fn test_strip_json_extension() {
        assert_eq!(strip_json_extension("photo.jpg.json"), "photo.jpg");
        assert_eq!(
            strip_json_extension("photo.jpg.supplemental-metadata(1).json"),
            "photo.jpg"
        );
        assert_eq!(
            strip_json_extension("photo.jpg.supplemental-metadata.json"),
            "photo.jpg"
        );
        assert_eq!(strip_json_extension("photo.jpg"), "photo.jpg"); // no .json
    }

    #[test]
    fn test_strip_supplemental_prefix() {
        assert_eq!(
            strip_supplemental_prefix("supplemental-metadata photo.jpg"),
            "photo.jpg"
        );
        assert_eq!(
            strip_supplemental_prefix("supplemental-metad photo.jpg"),
            "photo.jpg"
        );
        assert_eq!(
            strip_supplemental_prefix("supplemental-me photo.jpg"),
            "photo.jpg"
        );
        assert_eq!(strip_supplemental_prefix("suppl photo.jpg"), "photo.jpg");
        assert_eq!(strip_supplemental_prefix("supple photo.jpg"), "photo.jpg");
        assert_eq!(strip_supplemental_prefix("photo.jpg"), "photo.jpg"); // no prefix
    }
}
