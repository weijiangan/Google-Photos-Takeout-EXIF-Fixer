use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum MediaType {
    Image,
    Video,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct MediaFile {
    pub path: PathBuf,
    pub base_name: String,
    pub extension: String,
    pub file_size: u64,
}

pub struct SupportedMedia;

impl SupportedMedia {
    pub fn is_media(ext: &str) -> bool {
        !matches!(Self::type_from_ext(ext), MediaType::Unknown)
    }

    pub fn type_from_ext(ext: &str) -> MediaType {
        match ext.to_lowercase().as_str() {
            "jpg" | "jpeg" | "png" | "webp" | "heic" | "heif" | "gif" | "tiff" | "bmp" => {
                MediaType::Image
            }
            "mp4" | "mov" | "mpg" | "m4v" => MediaType::Video,
            _ => MediaType::Unknown,
        }
    }

    /// Map variant extensions to their canonical lowercase form so that
    /// `.jpeg` / `.jpg`, `.heif` / `.heic`, and `.tif` / `.tiff` are not
    /// flagged as mismatches for the same underlying format.
    pub fn canonical_ext(ext: &str) -> String {
        let lower = ext.to_lowercase();
        match lower.as_str() {
            "jpeg" => "jpg".to_string(),
            "heif" => "heic".to_string(),
            "tif" => "tiff".to_string(),
            _ => lower,
        }
    }

    /// Detect the actual file type from magic bytes (reads first 12 bytes).
    /// Returns the correct extension (uppercase, matching iPhone/camera conventions),
    /// or `None` if detection fails.
    pub fn detect_actual_extension(path: &Path) -> Option<String> {
        let mut f = fs::File::open(path).ok()?;
        let mut buf = [0u8; 12];
        f.read_exact(&mut buf).ok()?;

        // JPEG: FF D8 FF
        if buf[0] == 0xFF && buf[1] == 0xD8 && buf[2] == 0xFF {
            return Some("JPG".to_string());
        }
        // PNG: 89 50 4E 47
        if buf[0] == 0x89 && buf[1] == 0x50 && buf[2] == 0x4E && buf[3] == 0x47 {
            return Some("PNG".to_string());
        }
        // HEIC/HEIF/MP4/MOV: ftyp box at offset 4
        if &buf[4..8] == b"ftyp" {
            let brand = &buf[8..12];
            match brand {
                b"heic" | b"heix" | b"heif" | b"hevm" | b"mif1" => return Some("HEIC".to_string()),
                b"mp41" | b"mp42" | b"isom" | b"avc1" | b"iso2" => {
                    return Some("MP4".to_string())
                }
                b"qt  " => return Some("MOV".to_string()),
                _ => {}
            }
        }
        // GIF: 47 49 46 38
        if &buf[0..4] == b"GIF8" {
            return Some("GIF".to_string());
        }
        // TIFF: little-endian (49 49 2A 00) or big-endian (4D 4D 00 2A)
        if &buf[0..4] == b"II*\x00" || &buf[0..4] == b"MM\x00*" {
            return Some("TIFF".to_string());
        }
        // BMP: 42 4D
        if &buf[0..2] == b"BM" {
            return Some("BMP".to_string());
        }
        // WebP: RIFF....WEBP
        if &buf[0..4] == b"RIFF" && buf.len() >= 12 && &buf[8..12] == b"WEBP" {
            return Some("WEBP".to_string());
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_ext_jpeg_maps_to_jpg() {
        assert_eq!(SupportedMedia::canonical_ext("jpeg"), "jpg");
        assert_eq!(SupportedMedia::canonical_ext("JPEG"), "jpg");
        assert_eq!(SupportedMedia::canonical_ext("JPG"), "jpg");
        assert_eq!(SupportedMedia::canonical_ext("jpg"), "jpg");
    }

    #[test]
    fn test_canonical_ext_heif_maps_to_heic() {
        assert_eq!(SupportedMedia::canonical_ext("heif"), "heic");
        assert_eq!(SupportedMedia::canonical_ext("HEIF"), "heic");
        assert_eq!(SupportedMedia::canonical_ext("HEIC"), "heic");
    }

    #[test]
    fn test_canonical_ext_tif_maps_to_tiff() {
        assert_eq!(SupportedMedia::canonical_ext("tif"), "tiff");
        assert_eq!(SupportedMedia::canonical_ext("TIF"), "tiff");
        assert_eq!(SupportedMedia::canonical_ext("TIFF"), "tiff");
    }

    #[test]
    fn test_canonical_ext_passthrough() {
        assert_eq!(SupportedMedia::canonical_ext("png"), "png");
        assert_eq!(SupportedMedia::canonical_ext("PNG"), "png");
        assert_eq!(SupportedMedia::canonical_ext("mp4"), "mp4");
        assert_eq!(SupportedMedia::canonical_ext("mov"), "mov");
    }
}
