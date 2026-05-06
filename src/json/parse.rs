use crate::errors::{AppError, Result};

use super::google_meta::GoogleMetaData;

impl GoogleMetaData {
    pub fn from_json(data: &[u8]) -> Result<Self> {
        let mut value: serde_json::Value =
            serde_json::from_slice(data).map_err(|e| AppError::Parse(e.to_string()))?;

        // Album JSON wraps metadata inside an "albumData" key
        if let Some(inner) = value.get_mut("albumData") {
            value = inner.take();
        }

        serde_json::from_value(value).map_err(|e| AppError::Parse(e.to_string()))
    }

    pub fn is_asset(&self) -> bool {
        self.photo_taken_time
            .as_ref()
            .map_or(false, |t| !t.timestamp.is_empty())
    }

    pub fn is_album(&self) -> bool {
        !self.is_asset() && !self.title.is_empty()
    }
}
