use std::path::PathBuf;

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
}
