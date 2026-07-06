use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A pair of files comprising a Live Photo: the still image and its paired video.
#[derive(Serialize, Deserialize, Debug)]
pub struct LivePhotoPair {
    pub still: String,
    pub video: String,
}

/// JSON export/import format for Live Photo pairs.
#[derive(Serialize, Deserialize, Debug)]
pub struct LivePhotoExport {
    pub live_photos: Vec<LivePhotoPair>,
}

/// Read a Live Photo JSON file produced by `gphotos-takeout-tool --live-photo-json`.
pub fn read_live_photo_json(path: &Path) -> Result<LivePhotoExport> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let export: LivePhotoExport =
        serde_json::from_str(&content).context("Failed to parse live-photo JSON")?;
    Ok(export)
}
