use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogTimeObject {
    pub timestamp: String,
}

impl GoogTimeObject {
    pub fn to_datetime(&self) -> Option<DateTime<Utc>> {
        if self.timestamp.is_empty() || self.timestamp == "0" {
            return None;
        }
        let secs: i64 = self.timestamp.parse().ok()?;
        Utc.timestamp_opt(secs, 0).single()
    }
}
